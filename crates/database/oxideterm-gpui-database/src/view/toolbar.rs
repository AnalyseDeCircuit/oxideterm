// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{SqliteWorkbenchView, popover_surface};
use crate::session::SqliteTabSession;
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::ScrollableElement;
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
        let seam = oxideterm_gpui_ui::chrome_seam_color(tokens, false);
        let hover_bg = surface::control_soft_hover_color(tokens);
        let tokens_copy = *tokens;
        let tab_id = self.tab_id;
        let entity = self.entity.clone();

        let toggle_tree_entity = entity.clone();
        let ro_entity = entity.clone();
        let refresh_entity = entity.clone();
        let pragma_entity = entity.clone();
        let inspector_entity = entity.clone();

        let privacy = oxideterm_gpui_ui::privacy_mode_enabled();
        let is_remote = session.is_sqlite() && session.remote_source_label.is_some();
        let db_name_display = if privacy && oxideterm_gpui_ui::privacy_mask_local_files() {
            oxideterm_gpui_ui::mask_filename(&session.display_name)
        } else {
            session.display_name.clone()
        };
        let path_display = if let Some(c) = session.capabilities() {
            match &c.engine_version {
                Some(v) => format!("{} {v}", c.engine_name),
                None => c.engine_name.clone(),
            }
        } else if is_remote {
            i18n.t("sqlite.work.snapshot")
        } else {
            let raw = session.path.display().to_string();
            if privacy {
                oxideterm_gpui_ui::mask_path(&raw)
            } else {
                raw
            }
        };
        let remote_label_display = session.remote_source_label.as_ref().map(|label| {
            if privacy {
                oxideterm_gpui_ui::mask_text_endpoints(label)
            } else {
                label.clone()
            }
        });
        let size_display = session
            .pragma
            .as_ref()
            .map(|p| format_file_size(p.file_size_bytes));
        let is_ro = session.mode() == SqliteOpenMode::ReadOnly;

        let divider = || div().w(px(1.0)).h(px(14.0)).flex_none().bg(seam);

        let refresh_tip = i18n.t("fileManager.refresh");
        let search_tip = i18n.t("sqlite.tools.global_search");
        let import_tip = i18n.t("sqlite.import.title");
        let restore_tip = i18n.t("sqlite.restore.title");
        let pragma_tip = i18n.t("sqlite.pragma.title");
        let inspector_tip = i18n.t("sqlite.inspector.title");
        let search_entity = entity.clone();
        let tools_entity = entity.clone();
        let import_entity = entity.clone();
        let restore_entity = entity.clone();

        div()
            .h(px(38.0))
            .w_full()
            .flex_none()
            .border_b_1()
            .border_color(seam)
            .bg(self.chrome_bg(tokens, has_background))
            .child(
                div()
                    .id(("sqlite-main-toolbar", tab_id.0))
                    .size_full()
                    .overflow_x_scrollbar()
                    .child(
                        div()
                            .h_full()
                            .min_w_full()
                            .px(px(10.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .min_w(px(160.0))
                                    .flex_1()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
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
                                                    toggle_tree_entity.update(cx, |s, cx| {
                                                        s.toggle_tree(tab_id, cx)
                                                    });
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
                                            .flex_none()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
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
                                                    .child(db_name_display),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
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
                                    .when_some(remote_label_display, |row, remote_label| {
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
                                    .when(
                                        session.busy.is_some()
                                            && session
                                                .capabilities()
                                                .is_none_or(|c| c.cancel_query),
                                        |row| {
                                            let stop = entity.clone();
                                            row.child(
                                                button(
                                                    tokens,
                                                    i18n.t("sqlite.work.stop"),
                                                    ButtonTone::Secondary,
                                                )
                                                .h(px(24.0))
                                                .px(px(8.0))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |_, _, _, cx| {
                                                        stop.update(cx, |s, cx| s.stop(tab_id, cx));
                                                        cx.stop_propagation();
                                                    }),
                                                ),
                                            )
                                        },
                                    )
                                    .when(session.busy.is_none() && session.transaction, |row| {
                                        let commit_entity = entity.clone();
                                        let rollback_entity = entity.clone();
                                        row.child(
                                            div()
                                                .h(px(26.0))
                                                .pl(px(8.0))
                                                .pr(px(4.0))
                                                .rounded(px(tokens.radii.sm))
                                                .border_1()
                                                .border_color(rgba((theme.warning << 8) | 0x44))
                                                .bg(rgba((theme.warning << 8) | 0x16))
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .size(px(6.0))
                                                        .rounded_full()
                                                        .flex_none()
                                                        .bg(rgb(theme.warning)),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(tokens.metrics.ui_text_xs))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(rgb(theme.warning))
                                                        .child(i18n.t("sqlite.work.in_tx")),
                                                )
                                                .child(
                                                    div()
                                                        .id(("sqlite-tx-commit", tab_id.0))
                                                        .h(px(20.0))
                                                        .px(px(6.0))
                                                        .rounded(px(tokens.radii.xs))
                                                        .cursor_pointer()
                                                        .bg(rgba((theme.success << 8) | 0x22))
                                                        .hover(|s| {
                                                            s.bg(rgba((theme.success << 8) | 0x38))
                                                        })
                                                        .flex()
                                                        .items_center()
                                                        .text_size(px(tokens.metrics.ui_text_2xs))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(rgb(theme.success))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |_, _, _, cx| {
                                                                commit_entity.update(
                                                                    cx,
                                                                    |s, cx| {
                                                                        s.finish_transaction(
                                                                            tab_id, true, cx,
                                                                        );
                                                                    },
                                                                );
                                                                cx.stop_propagation();
                                                            }),
                                                        )
                                                        .child(i18n.t("sqlite.edits.commit")),
                                                )
                                                .child(
                                                    div()
                                                        .id(("sqlite-tx-rollback", tab_id.0))
                                                        .h(px(20.0))
                                                        .px(px(6.0))
                                                        .rounded(px(tokens.radii.xs))
                                                        .cursor_pointer()
                                                        .hover(move |s| s.bg(hover_bg))
                                                        .flex()
                                                        .items_center()
                                                        .text_size(px(tokens.metrics.ui_text_2xs))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(rgb(theme.text))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |_, _, _, cx| {
                                                                rollback_entity.update(
                                                                    cx,
                                                                    |s, cx| {
                                                                        s.finish_transaction(
                                                                            tab_id, false, cx,
                                                                        );
                                                                    },
                                                                );
                                                                cx.stop_propagation();
                                                            }),
                                                        )
                                                        .child(i18n.t("sqlite.work.rollback")),
                                                ),
                                        )
                                    })
                                    .when(is_remote, |row| {
                                        let copy = entity.clone();
                                        row.child(
                                            button(
                                                tokens,
                                                i18n.t("sqlite.work.copy"),
                                                ButtonTone::Secondary,
                                            )
                                            .h(px(24.0))
                                            .px(px(8.0))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |_, _, _, cx| {
                                                    copy.update(cx, |s, cx| {
                                                        s.save_copy(tab_id, cx)
                                                    });
                                                    cx.stop_propagation();
                                                }),
                                            ),
                                        )
                                    })
                                    .when(session.is_sqlite() && !is_remote, |row| {
                                        row.child(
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
                                                        ro_entity.update(cx, |s, cx| {
                                                            s.toggle_read_only(tab_id, cx)
                                                        });
                                                        cx.stop_propagation();
                                                    }),
                                                )
                                                .child(
                                                    svg()
                                                        .path(if is_ro {
                                                            LucideIcon::Lock.path()
                                                        } else {
                                                            LucideIcon::LockOpen.path()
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
                                    })
                                    .child(divider())
                                    .when(session.is_sqlite(), |row| {
                                        row.child(
                                            div()
                                                .id(("sqlite-toolbar-search", tab_id.0))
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
                                                        search_tip.clone(),
                                                        None,
                                                        cx,
                                                    )
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |_, _, _, cx| {
                                                        search_entity.update(cx, |s, cx| {
                                                            s.open_global_search(tab_id, cx)
                                                        });
                                                        cx.stop_propagation();
                                                    }),
                                                )
                                                .child(
                                                    svg()
                                                        .path(LucideIcon::Search.path())
                                                        .size(px(13.5))
                                                        .text_color(rgb(theme.text_muted)),
                                                ),
                                        )
                                    })
                                    .child(
                                        div()
                                            .id(("sqlite-toolbar-tools", tab_id.0))
                                            .h(px(26.0))
                                            .px(px(8.0))
                                            .rounded(px(tokens.radii.sm))
                                            .bg(if session.tools_menu_open {
                                                hover_bg
                                            } else {
                                                rgba(0x00000000).into()
                                            })
                                            .hover(move |s| s.bg(hover_bg))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |_, _, _, cx| {
                                                    tools_entity.update(cx, |s, cx| {
                                                        s.toggle_tools_menu(tab_id, cx)
                                                    });
                                                    cx.stop_propagation();
                                                }),
                                            )
                                            .child(
                                                svg()
                                                    .path(LucideIcon::Wrench.path())
                                                    .size(px(12.5))
                                                    .text_color(if session.tools_menu_open {
                                                        rgb(theme.accent)
                                                    } else {
                                                        rgb(theme.text_muted)
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(tokens.metrics.ui_text_xs))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(if session.tools_menu_open {
                                                        rgb(theme.accent)
                                                    } else {
                                                        rgb(theme.text)
                                                    })
                                                    .child(i18n.t("sqlite.tools.title")),
                                            )
                                            .child(
                                                svg()
                                                    .path(LucideIcon::ChevronDown.path())
                                                    .size(px(11.0))
                                                    .text_color(rgb(theme.text_muted)),
                                            ),
                                    )
                                    .when(session.is_sqlite() && !is_remote && !is_ro, |row| {
                                        row.child(
                                            div()
                                                .id(("sqlite-toolbar-import", tab_id.0))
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
                                                        import_tip.clone(),
                                                        None,
                                                        cx,
                                                    )
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |_, _, _, cx| {
                                                        import_entity.update(cx, |s, cx| {
                                                            s.request_import_file(tab_id, None, cx);
                                                        });
                                                        cx.stop_propagation();
                                                    }),
                                                )
                                                .child(
                                                    svg()
                                                        .path(LucideIcon::FileUp.path())
                                                        .size(px(13.5))
                                                        .text_color(rgb(theme.text_muted)),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id(("sqlite-toolbar-restore", tab_id.0))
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
                                                        restore_tip.clone(),
                                                        None,
                                                        cx,
                                                    )
                                                })
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |_, _, _, cx| {
                                                        restore_entity.update(cx, |s, cx| {
                                                            s.request_restore_sql(tab_id, cx);
                                                        });
                                                        cx.stop_propagation();
                                                    }),
                                                )
                                                .child(
                                                    svg()
                                                        .path(LucideIcon::FileCode.path())
                                                        .size(px(13.5))
                                                        .text_color(rgb(theme.text_muted)),
                                                ),
                                        )
                                    })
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
                                                    refresh_entity.update(cx, |s, cx| {
                                                        s.refresh_all(tab_id, cx)
                                                    });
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
                                    .when(session.is_sqlite(), |row| {
                                        row.child(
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
                                                        pragma_entity.update(cx, |s, cx| {
                                                            s.toggle_pragma_popover(tab_id, cx)
                                                        });
                                                        cx.stop_propagation();
                                                    }),
                                                )
                                                .child(
                                                    svg()
                                                        .path(LucideIcon::Info.path())
                                                        .size(px(13.5))
                                                        .text_color(
                                                            if session.pragma_popover_open {
                                                                rgb(theme.accent)
                                                            } else {
                                                                rgb(theme.text_muted)
                                                            },
                                                        ),
                                                ),
                                        )
                                    })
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
                                                    inspector_entity.update(cx, |s, cx| {
                                                        s.toggle_inspector(tab_id, cx)
                                                    });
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
        let seam = surface::hairline_divider_color(tokens, false);
        let control_border = surface::control_border_color(tokens);
        let hover_bg = surface::control_soft_hover_color(tokens);
        let is_light = theme.is_light();
        let tab_id = self.tab_id;
        let entity = self.entity.clone();
        let integrity_entity = entity.clone();
        let vacuum_entity = entity.clone();
        let analyze_entity = entity.clone();
        let close_entity = entity.clone();

        let busy = session.busy.is_some();
        let can_write = !busy
            && session.mode() == SqliteOpenMode::ReadWrite
            && session.remote_source_label.is_none()
            && !session.transaction
            && !session.pending();

        let mut card = popover_surface(tokens)
            .absolute()
            .top(px(44.0))
            .right(px(42.0))
            .w(px(320.0))
            .p(px(12.0))
            .flex()
            .flex_col()
            .gap(px(10.0));

        card = card.child(
            div()
                .pb(px(8.0))
                .border_b_1()
                .border_color(seam)
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            svg()
                                .path(LucideIcon::Info.path())
                                .size(px(13.0))
                                .text_color(rgb(theme.text_muted)),
                        )
                        .child(
                            div()
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme.text_heading))
                                .child(i18n.t("sqlite.pragma.title")),
                        ),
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
                        .hover(move |s| s.bg(hover_bg))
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

        let mut grid = div().flex().flex_col().gap(px(6.0));
        if let Some(p) = &session.pragma {
            let rows: Vec<(String, AnyElement)> = vec![
                (
                    "SQLite".to_string(),
                    div()
                        .font_family(mono_font.clone())
                        .text_color(rgb(theme.text))
                        .child(p.sqlite_version.clone())
                        .into_any_element(),
                ),
                (
                    i18n.t("sqlite.overview.journal_mode"),
                    div()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded_full()
                        .border_1()
                        .border_color(control_border)
                        .font_family(mono_font.clone())
                        .text_size(px(tokens.metrics.ui_text_2xs))
                        .text_color(rgb(theme.text))
                        .child(p.journal_mode.to_ascii_uppercase())
                        .into_any_element(),
                ),
                (
                    i18n.t("sqlite.overview.foreign_keys"),
                    div()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded_full()
                        .bg(surface::color_with_alpha(
                            if p.foreign_keys {
                                theme.success
                            } else {
                                theme.text_muted
                            },
                            if is_light { 0x16 } else { 0x22 },
                        ))
                        .font_family(mono_font.clone())
                        .text_size(px(tokens.metrics.ui_text_2xs))
                        .text_color(rgb(if p.foreign_keys {
                            theme.success
                        } else {
                            theme.text_muted
                        }))
                        .child(if p.foreign_keys { "ON" } else { "OFF" })
                        .into_any_element(),
                ),
                (
                    i18n.t("sqlite.overview.page_size"),
                    div()
                        .font_family(mono_font.clone())
                        .text_color(rgb(theme.text))
                        .child(format!("{} B", p.page_size))
                        .into_any_element(),
                ),
                (
                    i18n.t("sqlite.overview.page_count"),
                    div()
                        .font_family(mono_font.clone())
                        .text_color(rgb(theme.text))
                        .child(p.page_count.to_string())
                        .into_any_element(),
                ),
                (
                    i18n.t("sqlite.overview.encoding"),
                    div()
                        .font_family(mono_font.clone())
                        .text_color(rgb(theme.text))
                        .child(p.encoding.clone())
                        .into_any_element(),
                ),
                (
                    i18n.t("sqlite.overview.busy_timeout"),
                    div()
                        .font_family(mono_font.clone())
                        .text_color(rgb(theme.text))
                        .child(format!("{} ms", p.busy_timeout_ms))
                        .into_any_element(),
                ),
                (
                    i18n.t("sqlite.overview.schema_version"),
                    div()
                        .font_family(mono_font.clone())
                        .text_color(rgb(theme.text))
                        .child(p.schema_version.to_string())
                        .into_any_element(),
                ),
            ];
            for (key, value) in rows {
                grid = grid.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(rgb(theme.text_muted))
                                .child(key),
                        )
                        .child(value),
                );
            }
        }
        card = card.child(grid);

        let action_btn = |id: (&'static str, u64),
                          icon: LucideIcon,
                          label: String,
                          enabled: bool,
                          on_click: Box<dyn Fn(&mut Window, &mut App)>| {
            div()
                .id(id)
                .flex_1()
                .min_w_0()
                .h(px(28.0))
                .px(px(8.0))
                .rounded(px(tokens.radii.sm))
                .border_1()
                .border_color(control_border)
                .bg(surface::control_soft_fill_color(tokens))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(5.0))
                .text_size(px(tokens.metrics.ui_text_2xs))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(theme.text))
                .when(enabled, move |el| {
                    el.cursor_pointer()
                        .hover(move |s| s.bg(hover_bg))
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            on_click(window, cx);
                            cx.stop_propagation();
                        })
                })
                .when(!enabled, |el| el.opacity(0.4))
                .child(
                    svg()
                        .path(icon.path())
                        .size(px(12.0))
                        .flex_none()
                        .text_color(rgb(theme.text_muted)),
                )
                .child(div().min_w_0().truncate().child(label))
        };

        card = card.child(
            div()
                .pt(px(10.0))
                .border_t_1()
                .border_color(seam)
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(action_btn(
                    ("sqlite-pragma-integrity", tab_id.0),
                    LucideIcon::ShieldCheck,
                    i18n.t("sqlite.overview.integrity_check"),
                    !busy,
                    Box::new(move |_, cx| {
                        integrity_entity.update(cx, |s, cx| s.run_integrity_check(tab_id, cx));
                    }),
                ))
                .child(action_btn(
                    ("sqlite-pragma-vacuum", tab_id.0),
                    LucideIcon::Sparkles,
                    "VACUUM".to_string(),
                    can_write,
                    Box::new(move |_, cx| {
                        vacuum_entity.update(cx, |s, cx| s.run_vacuum(tab_id, cx));
                    }),
                ))
                .child(action_btn(
                    ("sqlite-pragma-analyze", tab_id.0),
                    LucideIcon::Gauge,
                    "ANALYZE".to_string(),
                    can_write,
                    Box::new(move |_, cx| {
                        analyze_entity.update(cx, |s, cx| s.run_analyze(tab_id, cx));
                    }),
                )),
        );

        if let Some((msg, is_error)) = &session.pragma_feedback {
            let tone_color = if *is_error {
                theme.error
            } else {
                theme.success
            };
            card = card.child(
                div()
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(tokens.radii.sm))
                    .border_1()
                    .border_color(surface::color_with_alpha(
                        tone_color,
                        if is_light { 0x33 } else { 0x44 },
                    ))
                    .bg(surface::color_with_alpha(
                        tone_color,
                        if is_light { 0x12 } else { 0x1C },
                    ))
                    .font_family(mono_font.clone())
                    .text_size(px(tokens.metrics.ui_text_2xs))
                    .text_color(rgb(tone_color))
                    .child(msg.clone()),
            );
        }

        motion::popover_zoom_enter(
            tokens,
            ("sqlite-pragma-popover", tab_id.0),
            self.popover(card, crate::state::Popover::Pragma),
            -6.0,
            point(0.92, 0.0),
        )
    }
}
