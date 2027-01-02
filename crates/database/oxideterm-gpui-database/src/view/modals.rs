// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{SqliteWorkbenchView, dialog_card, dialog_overlay, popover_surface, select_trigger};
use crate::session::{
    DdlDialogKind, DdlDialogState, DropdownTarget, ImportModalState, PendingParamPrompt,
    PendingRiskConfirm, RestoreProgressState, SqliteTabSession,
};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    ScrollableElement, StatusPillOptions, StatusTone,
    button::{
        ButtonOptions, ButtonRadius, ButtonSize, ButtonTone, ButtonVariant, button, button_with,
    },
    checkbox,
    form_field::form_field,
    icons::LucideIcon,
    status_pill, surface,
    typography::tabular_nums_features,
};
use oxideterm_i18n::I18n;
use oxideterm_sqlite::{ImportFormat, SqlRiskLevel};
use oxideterm_theme::ThemeTokens;

pub(super) fn control_radius(tokens: &ThemeTokens) -> f32 {
    if tokens.is_modern_shell() {
        tokens.radii.modern_scaled(8.0, 12.0)
    } else {
        tokens.radii.sm
    }
}

fn flag_chip(
    id: (&'static str, u64),
    label: &str,
    active: bool,
    tokens: &ThemeTokens,
    mono_font: &SharedString,
    on_click: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let theme = tokens.ui;
    let border = surface::control_border_color(tokens);
    let hover_bg = surface::control_soft_hover_color(tokens);
    div()
        .id(id)
        .h(px(22.0))
        .px(px(6.0))
        .rounded(px(tokens.radii.xs))
        .border_1()
        .border_color(if active {
            surface::color_with_alpha(theme.accent, 0x77)
        } else {
            border
        })
        .bg(if active {
            surface::color_with_alpha(theme.accent, if theme.is_light() { 0x18 } else { 0x28 })
        } else {
            surface::control_soft_fill_color(tokens)
        })
        .hover(move |s| s.bg(hover_bg))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .font_family(mono_font.clone())
        .text_size(px(10.0))
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(if active {
            rgb(theme.accent)
        } else {
            rgb(theme.text_muted)
        })
        .on_mouse_down(MouseButton::Left, on_click)
        .child(label.to_owned())
}

impl SqliteWorkbenchView {
    pub(super) fn render_ddl_dialog(
        &self,
        ddl: &DdlDialogState,
        busy: bool,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font: &SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let tab_id = self.tab_id;
        let entity = self.entity.clone();
        let border = surface::control_border_color(tokens);
        let hairline = surface::hairline_divider_color(tokens, false);
        let hover_bg = surface::control_soft_hover_color(tokens);
        let ctrl_radius = control_radius(tokens);

        let is_destructive = matches!(
            ddl.kind,
            DdlDialogKind::DropTable { .. }
                | DdlDialogKind::DropColumn { .. }
                | DdlDialogKind::DropIndex { .. }
                | DdlDialogKind::DropView { .. }
                | DdlDialogKind::DropTrigger { .. }
        );
        let is_wide = matches!(
            ddl.kind,
            DdlDialogKind::CreateTable
                | DdlDialogKind::AlterTable { .. }
                | DdlDialogKind::CreateView
                | DdlDialogKind::CreateTrigger { .. }
        );
        let title_key = ddl.kind.title_key();

        let preview = ddl.preview_sql(cx);
        let can_execute = !busy && preview.is_ok();

        let close_header_entity = entity.clone();
        let close_footer_entity = entity.clone();
        let close_backdrop_entity = entity.clone();
        let exec_entity = entity.clone();

        let mut form = div()
            .id(("sqlite-ddl-scroll", tab_id.0))
            .flex_1()
            .min_h_0()
            .max_h(px(400.0))
            .overflow_y_scrollbar()
            .px_4()
            .py_3()
            .flex()
            .flex_col()
            .gap(px(12.0));

        match &ddl.kind {
            DdlDialogKind::CreateTable | DdlDialogKind::AlterTable { .. } => {
                let rowid_entity = entity.clone();
                let add_col_entity = entity.clone();
                let add_fk_entity = entity.clone();
                let add_check_entity = entity.clone();

                form = form.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_end()
                        .gap(px(12.0))
                        .child(div().flex_1().min_w(px(200.0)).child(form_field(
                            tokens,
                            i18n.t("sqlite.ddl.table_name"),
                            ddl.primary_name_field.clone(),
                        )))
                        .child(
                            div().pb(px(5.0)).child(
                                checkbox::checkbox(
                                    tokens,
                                    ("sqlite-ddl-rowid", tab_id.0),
                                    i18n.t("sqlite.ddl.without_rowid"),
                                    ddl.without_rowid,
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        rowid_entity.update(cx, |s, cx| {
                                            s.ddl_toggle_without_rowid(tab_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                            ),
                        ),
                );

                let mut cols_section = div()
                    .pt(px(10.0))
                    .border_t_1()
                    .border_color(hairline)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(tokens.metrics.ui_text_xs))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme.text_heading))
                                            .child(i18n.t("sqlite.structure.columns")),
                                    )
                                    .child(status_pill(
                                        tokens,
                                        ddl.columns.len().to_string(),
                                        StatusPillOptions::new(StatusTone::Neutral).compact(),
                                    )),
                            )
                            .child(
                                button(
                                    tokens,
                                    format!("+ {}", i18n.t("sqlite.ddl.add_column")),
                                    ButtonTone::Secondary,
                                )
                                .h(px(22.0))
                                .px(px(8.0))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        add_col_entity
                                            .update(cx, |s, cx| s.ddl_add_column(tab_id, cx));
                                        cx.stop_propagation();
                                    }),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .px(px(8.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(tokens.metrics.ui_text_2xs))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme.text_muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(140.0))
                                    .child(i18n.t("sqlite.ddl.column_name")),
                            )
                            .child(
                                div()
                                    .w(px(126.0))
                                    .flex_none()
                                    .child(i18n.t("sqlite.ddl.type")),
                            )
                            .child(div().w(px(146.0)).flex_none().child("PK · NN · UQ · AI")),
                    );

                for (idx, col) in ddl.columns.iter().enumerate() {
                    let pk_e = entity.clone();
                    let nn_e = entity.clone();
                    let uq_e = entity.clone();
                    let ai_e = entity.clone();
                    let type_dd_e = entity.clone();
                    let rm_e = entity.clone();
                    let can_remove = ddl.columns.len() > 1;
                    cols_section = cols_section.child(
                        div()
                            .p(px(8.0))
                            .rounded(px(ctrl_radius))
                            .border_1()
                            .border_color(hairline)
                            .bg(surface::control_soft_fill_color(tokens))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(div().flex_1().min_w(px(140.0)).child(col.name_field.clone()))
                                    .child(
                                        div()
                                            .w(px(126.0))
                                            .flex_none()
                                            .flex()
                                            .items_center()
                                            .gap(px(3.0))
                                            .child(div().flex_1().min_w_0().child(col.type_field.clone()))
                                            .child(
                                                div()
                                                    .id(("sqlite-ddl-type-dd", (tab_id.0 << 8) | idx as u64))
                                                    .size(px(22.0))
                                                    .flex_none()
                                                    .rounded(px(tokens.radii.xs))
                                                    .border_1()
                                                    .border_color(border)
                                                    .hover(move |s| s.bg(hover_bg))
                                                    .cursor_pointer()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                                            type_dd_e.update(cx, |s, cx| {
                                                                s.open_dropdown(
                                                                    tab_id,
                                                                    event.position,
                                                                    128.0,
                                                                    DropdownTarget::DdlColumnType {
                                                                        col_index: idx,
                                                                    },
                                                                    cx,
                                                                );
                                                            });
                                                            cx.stop_propagation();
                                                        }),
                                                    )
                                                    .child(
                                                        svg()
                                                            .path(LucideIcon::ChevronDown.path())
                                                            .size(px(11.0))
                                                            .text_color(rgb(theme.text_muted)),
                                                    ),
                                            ),
                                    )
                                    .child(flag_chip(
                                        ("sqlite-ddl-pk", (tab_id.0 << 8) | idx as u64),
                                        "PK",
                                        col.primary_key,
                                        tokens,
                                        mono_font,
                                        cx.listener(move |_, _, _, cx| {
                                            pk_e.update(cx, |s, cx| {
                                                s.ddl_toggle_column_flag(tab_id, idx, "pk", cx);
                                            });
                                            cx.stop_propagation();
                                        }),
                                    ))
                                    .child(flag_chip(
                                        ("sqlite-ddl-nn", (tab_id.0 << 8) | idx as u64),
                                        "NN",
                                        col.not_null,
                                        tokens,
                                        mono_font,
                                        cx.listener(move |_, _, _, cx| {
                                            nn_e.update(cx, |s, cx| {
                                                s.ddl_toggle_column_flag(
                                                    tab_id, idx, "not_null", cx,
                                                );
                                            });
                                            cx.stop_propagation();
                                        }),
                                    ))
                                    .child(flag_chip(
                                        ("sqlite-ddl-uq", (tab_id.0 << 8) | idx as u64),
                                        "UQ",
                                        col.unique,
                                        tokens,
                                        mono_font,
                                        cx.listener(move |_, _, _, cx| {
                                            uq_e.update(cx, |s, cx| {
                                                s.ddl_toggle_column_flag(tab_id, idx, "unique", cx);
                                            });
                                            cx.stop_propagation();
                                        }),
                                    ))
                                    .child(flag_chip(
                                        ("sqlite-ddl-ai", (tab_id.0 << 8) | idx as u64),
                                        "AI",
                                        col.auto_increment,
                                        tokens,
                                        mono_font,
                                        cx.listener(move |_, _, _, cx| {
                                            ai_e.update(cx, |s, cx| {
                                                s.ddl_toggle_column_flag(
                                                    tab_id,
                                                    idx,
                                                    "auto_increment",
                                                    cx,
                                                );
                                            });
                                            cx.stop_propagation();
                                        }),
                                    ))
                                    .child(
                                        div()
                                            .id(("sqlite-ddl-rm-col", (tab_id.0 << 8) | idx as u64))
                                            .size(px(22.0))
                                            .flex_none()
                                            .rounded(px(tokens.radii.xs))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .when(can_remove, |el| {
                                                el.cursor_pointer()
                                                    .hover(move |s| s.bg(hover_bg))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |_, _, _, cx| {
                                                            rm_e.update(cx, |s, cx| {
                                                                s.ddl_remove_column(
                                                                    tab_id, idx, cx,
                                                                );
                                                            });
                                                            cx.stop_propagation();
                                                        }),
                                                    )
                                            })
                                            .when(!can_remove, |el| el.opacity(0.3))
                                            .child(
                                                svg()
                                                    .path(LucideIcon::Trash2.path())
                                                    .size(px(12.0))
                                                    .text_color(rgb(theme.text_muted)),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(150.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .font_family(mono_font.clone())
                                                    .text_size(px(9.5))
                                                    .text_color(rgb(theme.text_muted))
                                                    .child("DEFAULT"),
                                            )
                                            .child(div().flex_1().min_w_0().child(col.default_field.clone())),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(150.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .flex_none()
                                                    .font_family(mono_font.clone())
                                                    .text_size(px(9.5))
                                                    .text_color(rgb(theme.text_muted))
                                                    .child("CHECK"),
                                            )
                                            .child(div().flex_1().min_w_0().child(col.check_field.clone())),
                                    ),
                            ),
                    );
                }
                form = form.child(cols_section);

                // Foreign keys section
                let mut fk_section = div()
                    .pt(px(10.0))
                    .border_t_1()
                    .border_color(hairline)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(tokens.metrics.ui_text_xs))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme.text_heading))
                                            .child(i18n.t("sqlite.structure.foreign_keys")),
                                    )
                                    .when(!ddl.foreign_keys.is_empty(), |row| {
                                        row.child(status_pill(
                                            tokens,
                                            ddl.foreign_keys.len().to_string(),
                                            StatusPillOptions::new(StatusTone::Neutral).compact(),
                                        ))
                                    }),
                            )
                            .child(
                                button(
                                    tokens,
                                    format!("+ {}", i18n.t("sqlite.ddl.add_fk")),
                                    ButtonTone::Secondary,
                                )
                                .h(px(22.0))
                                .px(px(8.0))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        add_fk_entity.update(cx, |s, cx| s.ddl_add_fk(tab_id, cx));
                                        cx.stop_propagation();
                                    }),
                                ),
                            ),
                    );
                for (idx, fk) in ddl.foreign_keys.iter().enumerate() {
                    let col_e = entity.clone();
                    let tbl_e = entity.clone();
                    let rcol_e = entity.clone();
                    let del_e = entity.clone();
                    let upd_e = entity.clone();
                    let rm_e = entity.clone();
                    fk_section = fk_section.child(
                        div()
                            .p(px(8.0))
                            .rounded(px(ctrl_radius))
                            .border_1()
                            .border_color(hairline)
                            .bg(surface::control_soft_fill_color(tokens))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(select_trigger(
                                        tokens,
                                        ("sqlite-ddl-fk-col", (tab_id.0 << 8) | idx as u64),
                                        if fk.column.is_empty() {
                                            "col".to_owned()
                                        } else {
                                            fk.column.clone()
                                        },
                                        fk.column.is_empty(),
                                        true,
                                        Some(mono_font),
                                        cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                            col_e.update(cx, |s, cx| {
                                                s.open_dropdown(
                                                    tab_id,
                                                    event.position,
                                                    140.0,
                                                    DropdownTarget::DdlFkColumn { fk_index: idx },
                                                    cx,
                                                );
                                            });
                                            cx.stop_propagation();
                                        }),
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(rgb(theme.text_muted))
                                            .child("→"),
                                    )
                                    .child(select_trigger(
                                        tokens,
                                        ("sqlite-ddl-fk-tbl", (tab_id.0 << 8) | idx as u64),
                                        if fk.ref_table.is_empty() {
                                            "ref_table".to_owned()
                                        } else {
                                            fk.ref_table.clone()
                                        },
                                        fk.ref_table.is_empty(),
                                        true,
                                        Some(mono_font),
                                        cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                            tbl_e.update(cx, |s, cx| {
                                                s.open_dropdown(
                                                    tab_id,
                                                    event.position,
                                                    160.0,
                                                    DropdownTarget::DdlFkRefTable { fk_index: idx },
                                                    cx,
                                                );
                                            });
                                            cx.stop_propagation();
                                        }),
                                    ))
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(rgb(theme.text_muted))
                                            .child("."),
                                    )
                                    .child(select_trigger(
                                        tokens,
                                        ("sqlite-ddl-fk-rcol", (tab_id.0 << 8) | idx as u64),
                                        if fk.ref_column.is_empty() {
                                            "(PK)".to_owned()
                                        } else {
                                            fk.ref_column.clone()
                                        },
                                        fk.ref_column.is_empty(),
                                        true,
                                        Some(mono_font),
                                        cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                            rcol_e.update(cx, |s, cx| {
                                                s.open_dropdown(
                                                    tab_id,
                                                    event.position,
                                                    140.0,
                                                    DropdownTarget::DdlFkRefColumn {
                                                        fk_index: idx,
                                                    },
                                                    cx,
                                                );
                                            });
                                            cx.stop_propagation();
                                        }),
                                    ))
                                    .child(
                                        div()
                                            .id(("sqlite-ddl-rm-fk", (tab_id.0 << 8) | idx as u64))
                                            .ml_auto()
                                            .size(px(22.0))
                                            .rounded(px(tokens.radii.xs))
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(hover_bg))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |_, _, _, cx| {
                                                    rm_e.update(cx, |s, cx| {
                                                        s.ddl_remove_fk(tab_id, idx, cx);
                                                    });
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
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .child(
                                                div()
                                                    .font_family(mono_font.clone())
                                                    .text_size(px(9.5))
                                                    .text_color(rgb(theme.text_muted))
                                                    .child("ON DELETE"),
                                            )
                                            .child(select_trigger(
                                                tokens,
                                                ("sqlite-ddl-fk-del", (tab_id.0 << 8) | idx as u64),
                                                fk.on_delete.as_deref().unwrap_or("—").to_owned(),
                                                fk.on_delete.is_none(),
                                                true,
                                                Some(mono_font),
                                                cx.listener(
                                                    move |_, event: &MouseDownEvent, _, cx| {
                                                        del_e.update(cx, |s, cx| {
                                                            s.open_dropdown(
                                                                tab_id,
                                                                event.position,
                                                                140.0,
                                                                DropdownTarget::DdlFkOnDelete {
                                                                    fk_index: idx,
                                                                },
                                                                cx,
                                                            );
                                                        });
                                                        cx.stop_propagation();
                                                    },
                                                ),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .child(
                                                div()
                                                    .font_family(mono_font.clone())
                                                    .text_size(px(9.5))
                                                    .text_color(rgb(theme.text_muted))
                                                    .child("ON UPDATE"),
                                            )
                                            .child(select_trigger(
                                                tokens,
                                                ("sqlite-ddl-fk-upd", (tab_id.0 << 8) | idx as u64),
                                                fk.on_update.as_deref().unwrap_or("—").to_owned(),
                                                fk.on_update.is_none(),
                                                true,
                                                Some(mono_font),
                                                cx.listener(
                                                    move |_, event: &MouseDownEvent, _, cx| {
                                                        upd_e.update(cx, |s, cx| {
                                                            s.open_dropdown(
                                                                tab_id,
                                                                event.position,
                                                                140.0,
                                                                DropdownTarget::DdlFkOnUpdate {
                                                                    fk_index: idx,
                                                                },
                                                                cx,
                                                            );
                                                        });
                                                        cx.stop_propagation();
                                                    },
                                                ),
                                            )),
                                    ),
                            ),
                    );
                }
                form = form.child(fk_section);

                // Table CHECK constraints section
                let mut check_section = div()
                    .pt(px(10.0))
                    .border_t_1()
                    .border_color(hairline)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(tokens.metrics.ui_text_xs))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme.text_heading))
                                            .child(i18n.t("sqlite.ddl.check")),
                                    )
                                    .when(!ddl.table_checks.is_empty(), |row| {
                                        row.child(status_pill(
                                            tokens,
                                            ddl.table_checks.len().to_string(),
                                            StatusPillOptions::new(StatusTone::Neutral).compact(),
                                        ))
                                    }),
                            )
                            .child(
                                button(
                                    tokens,
                                    format!("+ {}", i18n.t("sqlite.ddl.add_check")),
                                    ButtonTone::Secondary,
                                )
                                .h(px(22.0))
                                .px(px(8.0))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        add_check_entity
                                            .update(cx, |s, cx| s.ddl_add_check(tab_id, cx));
                                        cx.stop_propagation();
                                    }),
                                ),
                            ),
                    );
                for (idx, field) in ddl.table_checks.iter().enumerate() {
                    let rm_e = entity.clone();
                    check_section = check_section.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(div().flex_1().min_w_0().child(field.clone()))
                            .child(
                                div()
                                    .id(("sqlite-ddl-rm-chk", (tab_id.0 << 8) | idx as u64))
                                    .size(px(22.0))
                                    .rounded(px(tokens.radii.xs))
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(hover_bg))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            rm_e.update(cx, |s, cx| {
                                                s.ddl_remove_check(tab_id, idx, cx);
                                            });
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
                }
                form = form.child(check_section);
            }
            DdlDialogKind::AddColumn { table } => {
                if let Some(col) = ddl.columns.first() {
                    let nn_e = entity.clone();
                    let type_dd_e = entity;
                    form = form
                        .child(
                            div()
                                .font_family(mono_font.clone())
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child(table.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_end()
                                .gap(px(10.0))
                                .child(div().flex_1().min_w(px(150.0)).child(form_field(
                                    tokens,
                                    i18n.t("sqlite.ddl.column_name"),
                                    col.name_field.clone(),
                                )))
                                .child(div().w(px(140.0)).flex_none().child(form_field(
                                    tokens,
                                    i18n.t("sqlite.ddl.type"),
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(3.0))
                                        .child(div().flex_1().min_w_0().child(col.type_field.clone()))
                                        .child(
                                            div()
                                                .id(("sqlite-ddl-add-type-dd", tab_id.0))
                                                .size(px(24.0))
                                                .flex_none()
                                                .rounded(px(tokens.radii.xs))
                                                .border_1()
                                                .border_color(border)
                                                .hover(move |s| s.bg(hover_bg))
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(
                                                        move |_, event: &MouseDownEvent, _, cx| {
                                                            type_dd_e.update(cx, |s, cx| {
                                                                s.open_dropdown(
                                                                    tab_id,
                                                                    event.position,
                                                                    128.0,
                                                                    DropdownTarget::DdlColumnType {
                                                                        col_index: 0,
                                                                    },
                                                                    cx,
                                                                );
                                                            });
                                                            cx.stop_propagation();
                                                        },
                                                    ),
                                                )
                                                .child(
                                                    svg()
                                                        .path(LucideIcon::ChevronDown.path())
                                                        .size(px(11.0))
                                                        .text_color(rgb(theme.text_muted)),
                                                ),
                                        ),
                                )))
                                .child(
                                    div().pb(px(5.0)).child(
                                        checkbox::checkbox(
                                            tokens,
                                            ("sqlite-ddl-add-nn", tab_id.0),
                                            "NOT NULL".to_owned(),
                                            col.not_null,
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |_, _, _, cx| {
                                                nn_e.update(cx, |s, cx| {
                                                    s.ddl_toggle_column_flag(
                                                        tab_id, 0, "not_null", cx,
                                                    );
                                                });
                                                cx.stop_propagation();
                                            }),
                                        ),
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_start()
                                .gap(px(10.0))
                                .child(div().flex_1().min_w(px(150.0)).child(form_field(
                                    tokens,
                                    "DEFAULT",
                                    col.default_field.clone(),
                                )))
                                .child(div().flex_1().min_w(px(150.0)).child(form_field(
                                    tokens,
                                    "CHECK",
                                    col.check_field.clone(),
                                ))),
                        );
                }
            }
            DdlDialogKind::RenameTable { old_name } => {
                form = form
                    .child(
                        div()
                            .font_family(mono_font.clone())
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child(format!("{old_name} →")),
                    )
                    .child(ddl.primary_name_field.clone());
            }
            DdlDialogKind::RenameColumn { table, old_name } => {
                form = form
                    .child(
                        div()
                            .font_family(mono_font.clone())
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child(format!("{table}.{old_name} →")),
                    )
                    .child(ddl.primary_name_field.clone());
            }
            DdlDialogKind::DropColumn { table, column } => {
                form = form.child(
                    div()
                        .p(px(10.0))
                        .rounded(px(ctrl_radius))
                        .border_1()
                        .border_color(surface::color_with_alpha(theme.error, 0x44))
                        .bg(surface::color_with_alpha(theme.error, 0x14))
                        .font_family(mono_font.clone())
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.error))
                        .child(format!("{table}.{column}")),
                );
            }
            DdlDialogKind::DropTable { name }
            | DdlDialogKind::DropIndex { name }
            | DdlDialogKind::DropView { name }
            | DdlDialogKind::DropTrigger { name } => {
                form = form.child(
                    div()
                        .p(px(10.0))
                        .rounded(px(ctrl_radius))
                        .border_1()
                        .border_color(surface::color_with_alpha(theme.error, 0x44))
                        .bg(surface::color_with_alpha(theme.error, 0x14))
                        .font_family(mono_font.clone())
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.error))
                        .child(name.clone()),
                );
            }
            DdlDialogKind::CreateIndex { table } => {
                let uq_entity = entity.clone();
                let mut col_chips = div().flex().flex_wrap().gap(px(6.0));
                if let Some(structure) = &ddl.current_structure {
                    for (idx, col) in structure.columns.iter().enumerate() {
                        let pos = ddl.selected_columns.iter().position(|c| c == &col.name);
                        let col_name = col.name.clone();
                        let toggle_e = entity.clone();
                        let chip_label = match pos {
                            Some(p) => format!("{}. {}", p + 1, col.name),
                            None => col.name.clone(),
                        };
                        col_chips = col_chips.child(flag_chip(
                            ("sqlite-ddl-ix-col", (tab_id.0 << 8) | idx as u64),
                            &chip_label,
                            pos.is_some(),
                            tokens,
                            mono_font,
                            cx.listener(move |_, _, _, cx| {
                                toggle_e.update(cx, |s, cx| {
                                    s.ddl_toggle_index_column(tab_id, col_name.clone(), cx);
                                });
                                cx.stop_propagation();
                            }),
                        ));
                    }
                }
                form = form
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_end()
                            .gap(px(12.0))
                            .child(div().flex_1().min_w(px(180.0)).child(form_field(
                                tokens,
                                i18n.t("sqlite.ddl.index_name"),
                                ddl.primary_name_field.clone(),
                            )))
                            .child(
                                div().pb(px(5.0)).child(
                                    checkbox::checkbox(
                                        tokens,
                                        ("sqlite-ddl-ix-uq", tab_id.0),
                                        i18n.t("sqlite.ddl.unique_index"),
                                        ddl.unique_index,
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            uq_entity.update(cx, |s, cx| {
                                                s.ddl_toggle_unique_index(tab_id, cx);
                                            });
                                            cx.stop_propagation();
                                        }),
                                    ),
                                ),
                            ),
                    )
                    .child(form_field(
                        tokens,
                        format!("{} ({table})", i18n.t("sqlite.structure.columns")),
                        col_chips,
                    ))
                    .child(form_field(tokens, "WHERE", ddl.secondary_field.clone()));
            }
            DdlDialogKind::CreateView => {
                let rep_entity = entity;
                form = form
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_end()
                            .gap(px(12.0))
                            .child(div().flex_1().min_w(px(180.0)).child(form_field(
                                tokens,
                                i18n.t("sqlite.ddl.view_name"),
                                ddl.primary_name_field.clone(),
                            )))
                            .child(
                                div().pb(px(5.0)).child(
                                    checkbox::checkbox(
                                        tokens,
                                        ("sqlite-ddl-view-rep", tab_id.0),
                                        i18n.t("sqlite.ddl.replace_view"),
                                        ddl.replace_view,
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            rep_entity.update(cx, |s, cx| {
                                                s.ddl_toggle_replace_view(tab_id, cx);
                                            });
                                            cx.stop_propagation();
                                        }),
                                    ),
                                ),
                            ),
                    )
                    .child(form_field(
                        tokens,
                        i18n.t("sqlite.ddl.select_sql"),
                        div()
                            .w_full()
                            .h(px(140.0))
                            .rounded(px(ctrl_radius))
                            .border_1()
                            .border_color(border)
                            .overflow_hidden()
                            .child(ddl.select_sql_field.clone()),
                    ));
            }
            DdlDialogKind::CreateTrigger { table } => {
                let rep_entity = entity.clone();
                let timing_entity = entity.clone();
                let event_entity = entity.clone();
                let tbl_entity = entity;
                form = form
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_end()
                            .gap(px(12.0))
                            .child(div().flex_1().min_w(px(180.0)).child(form_field(
                                tokens,
                                i18n.t("sqlite.ddl.trigger_name"),
                                ddl.primary_name_field.clone(),
                            )))
                            .child(
                                div().pb(px(5.0)).child(
                                    checkbox::checkbox(
                                        tokens,
                                        ("sqlite-ddl-trg-rep", tab_id.0),
                                        i18n.t("sqlite.ddl.replace_trigger"),
                                        ddl.replace_view,
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            rep_entity.update(cx, |s, cx| {
                                                s.ddl_toggle_replace_view(tab_id, cx);
                                            });
                                            cx.stop_propagation();
                                        }),
                                    ),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_end()
                            .gap(px(10.0))
                            .child(div().flex_1().min_w(px(120.0)).child(form_field(
                                tokens,
                                i18n.t("sqlite.ddl.trigger_timing"),
                                select_trigger(
                                    tokens,
                                    ("sqlite-ddl-trg-timing", tab_id.0),
                                    ddl.trigger_timing.clone(),
                                    false,
                                    false,
                                    Some(mono_font),
                                    cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                        timing_entity.update(cx, |s, cx| {
                                            s.open_dropdown(
                                                tab_id,
                                                event.position,
                                                140.0,
                                                DropdownTarget::DdlTriggerTiming,
                                                cx,
                                            );
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                            )))
                            .child(div().flex_1().min_w(px(120.0)).child(form_field(
                                tokens,
                                i18n.t("sqlite.ddl.trigger_event"),
                                select_trigger(
                                    tokens,
                                    ("sqlite-ddl-trg-event", tab_id.0),
                                    ddl.trigger_event.clone(),
                                    false,
                                    false,
                                    Some(mono_font),
                                    cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                        event_entity.update(cx, |s, cx| {
                                            s.open_dropdown(
                                                tab_id,
                                                event.position,
                                                140.0,
                                                DropdownTarget::DdlTriggerEvent,
                                                cx,
                                            );
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                            )))
                            .child(div().flex_1().min_w(px(150.0)).child(form_field(
                                tokens,
                                i18n.t("sqlite.mock.table"),
                                select_trigger(
                                    tokens,
                                    ("sqlite-ddl-trg-table", tab_id.0),
                                    if table.is_empty() {
                                        "—".to_owned()
                                    } else {
                                        table.clone()
                                    },
                                    table.is_empty(),
                                    false,
                                    Some(mono_font),
                                    cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                        tbl_entity.update(cx, |s, cx| {
                                            s.open_dropdown(
                                                tab_id,
                                                event.position,
                                                180.0,
                                                DropdownTarget::DdlTriggerTable,
                                                cx,
                                            );
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                            ))),
                    )
                    .child(form_field(
                        tokens,
                        i18n.t("sqlite.ddl.trigger_body"),
                        div()
                            .w_full()
                            .h(px(140.0))
                            .rounded(px(ctrl_radius))
                            .border_1()
                            .border_color(border)
                            .overflow_hidden()
                            .child(ddl.select_sql_field.clone()),
                    ));
            }
        }

        // Live SQL preview section
        let (preview_text, preview_is_err) = match &preview {
            Ok(sql) => (sql.clone(), false),
            Err(err) => (i18n.t(&err.to_string()), true),
        };
        let preview_box = div()
            .mx_4()
            .mb_3()
            .rounded(px(ctrl_radius))
            .border_1()
            .border_color(if preview_is_err {
                surface::color_with_alpha(theme.warning, 0x55)
            } else {
                hairline
            })
            .bg(rgb(theme.bg_sunken))
            .overflow_hidden()
            .child(
                div()
                    .px_3()
                    .py(px(5.0))
                    .border_b_1()
                    .border_color(hairline)
                    .text_size(px(tokens.metrics.ui_text_2xs))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme.text_muted))
                    .child(i18n.t("sqlite.edits.preview_sql")),
            )
            .child(
                div()
                    .id(("sqlite-ddl-preview-scroll", tab_id.0))
                    .max_h(px(110.0))
                    .overflow_y_scrollbar()
                    .px_3()
                    .py(px(8.0))
                    .font_family(mono_font.clone())
                    .text_size(px(tokens.metrics.ui_text_2xs))
                    .text_color(if preview_is_err {
                        rgb(theme.warning)
                    } else {
                        rgb(theme.text)
                    })
                    .child(preview_text),
            );

        let card = dialog_card(tokens, if is_wide { 680.0 } else { 460.0 })
            .child(
                div()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(hairline)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                svg()
                                    .path(if is_destructive {
                                        LucideIcon::AlertTriangle.path()
                                    } else {
                                        LucideIcon::Table.path()
                                    })
                                    .size(px(15.0))
                                    .text_color(if is_destructive {
                                        rgb(theme.error)
                                    } else {
                                        rgb(theme.accent)
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(tokens.metrics.ui_text_sm))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme.text_heading))
                                    .child(i18n.t(title_key)),
                            ),
                    )
                    .child(
                        div()
                            .id(("sqlite-ddl-close", tab_id.0))
                            .size(px(24.0))
                            .rounded(px(tokens.radii.xs))
                            .cursor_pointer()
                            .hover(move |s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .justify_center()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    close_header_entity
                                        .update(cx, |s, cx| s.close_ddl_dialog(tab_id, cx));
                                    cx.stop_propagation();
                                }),
                            )
                            .child(
                                svg()
                                    .path(LucideIcon::X.path())
                                    .size(px(13.0))
                                    .text_color(rgb(theme.text_muted)),
                            ),
                    ),
            )
            .child(form)
            .child(preview_box)
            .when_some(ddl.error.clone(), |modal, err| {
                modal.child(
                    div()
                        .mx_4()
                        .mb_3()
                        .px_3()
                        .py(px(6.0))
                        .rounded(px(ctrl_radius))
                        .border_1()
                        .border_color(surface::color_with_alpha(theme.error, 0x44))
                        .bg(surface::color_with_alpha(theme.error, 0x16))
                        .font_family(mono_font.clone())
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.error))
                        .child(err),
                )
            })
            .child(
                div()
                    .px_4()
                    .py(px(10.0))
                    .border_t_1()
                    .border_color(hairline)
                    .bg(surface::control_soft_fill_color(tokens))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        button(tokens, i18n.t("common.cancel"), ButtonTone::Secondary)
                            .h(px(28.0))
                            .px(px(12.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    close_footer_entity
                                        .update(cx, |s, cx| s.close_ddl_dialog(tab_id, cx));
                                    cx.stop_propagation();
                                }),
                            ),
                    )
                    .child(
                        button_with(
                            tokens,
                            i18n.t("sqlite.ddl.execute"),
                            ButtonOptions {
                                variant: if is_destructive {
                                    ButtonVariant::Destructive
                                } else {
                                    ButtonVariant::Default
                                },
                                size: ButtonSize::Sm,
                                radius: ButtonRadius::Md,
                                disabled: !can_execute,
                            },
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                if can_execute {
                                    exec_entity
                                        .update(cx, |s, cx| s.execute_ddl_dialog(tab_id, cx));
                                }
                                cx.stop_propagation();
                            }),
                        ),
                    ),
            );

        dialog_overlay(
            tokens,
            ("sqlite-ddl-backdrop", tab_id.0),
            card,
            move |_, cx| {
                close_backdrop_entity.update(cx, |s, cx| s.close_ddl_dialog(tab_id, cx));
            },
        )
    }

    pub(super) fn render_import_modal(
        &self,
        modal: &ImportModalState,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font: &SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let tab_id = self.tab_id;
        let entity = self.entity.clone();
        let hairline = surface::hairline_divider_color(tokens, false);
        let hover_bg = surface::control_soft_hover_color(tokens);
        let ctrl_radius = control_radius(tokens);

        let file_name = modal
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("import");
        let file_name_display = if oxideterm_gpui_ui::privacy_mode_enabled() {
            oxideterm_gpui_ui::mask_filename(file_name)
        } else {
            file_name.to_owned()
        };
        let fmt_label = match modal.preview.format {
            ImportFormat::Csv => "CSV",
            ImportFormat::Json => "JSON",
            ImportFormat::Xlsx => "XLSX",
        };
        let create_entity = entity.clone();
        let close_header_entity = entity.clone();
        let close_footer_entity = entity.clone();
        let close_backdrop_entity = entity.clone();
        let run_entity = entity.clone();
        let running = modal.running;

        // Compact sample preview table (first 5 rows, up to 8 columns)
        let col_count = modal.preview.headers.len().min(8);
        let mut preview_table = div()
            .w_full()
            .rounded(px(ctrl_radius))
            .border_1()
            .border_color(hairline)
            .bg(rgb(theme.bg_sunken))
            .overflow_hidden()
            .flex()
            .flex_col();
        let mut header_row = div()
            .w_full()
            .px_2()
            .py(px(5.0))
            .border_b_1()
            .border_color(hairline)
            .bg(surface::control_soft_fill_color(tokens))
            .flex()
            .items_center()
            .gap(px(6.0));
        for h in modal.preview.headers.iter().take(col_count) {
            header_row = header_row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(mono_font.clone())
                    .text_size(px(10.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme.text_heading))
                    .child(h.clone()),
            );
        }
        preview_table = preview_table.child(header_row);
        for (r_idx, row) in modal.preview.sample_rows.iter().take(5).enumerate() {
            let mut line = div()
                .w_full()
                .px_2()
                .py(px(4.0))
                .when(r_idx > 0, |el| el.border_t_1().border_color(hairline))
                .flex()
                .items_center()
                .gap(px(6.0));
            for cell in row.iter().take(col_count) {
                line = line.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(mono_font.clone())
                        .text_size(px(10.5))
                        .text_color(rgb(theme.text))
                        .child(cell.clone()),
                );
            }
            preview_table = preview_table.child(line);
        }

        let card = dialog_card(tokens, 620.0)
            .child(
                div()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(hairline)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                svg()
                                    .path(LucideIcon::Upload.path())
                                    .size(px(15.0))
                                    .text_color(rgb(theme.accent)),
                            )
                            .child(
                                div()
                                    .text_size(px(tokens.metrics.ui_text_sm))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme.text_heading))
                                    .child(i18n.t("sqlite.import.title")),
                            )
                            .child(status_pill(
                                tokens,
                                fmt_label,
                                StatusPillOptions::new(StatusTone::Accent).compact(),
                            )),
                    )
                    .child(
                        div()
                            .id(("sqlite-import-close", tab_id.0))
                            .size(px(24.0))
                            .rounded(px(tokens.radii.xs))
                            .when(!running, |el| {
                                el.cursor_pointer()
                                    .hover(move |s| s.bg(hover_bg))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            close_header_entity.update(cx, |s, cx| {
                                                s.close_import_modal(tab_id, cx);
                                            });
                                            cx.stop_propagation();
                                        }),
                                    )
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                svg()
                                    .path(LucideIcon::X.path())
                                    .size(px(13.0))
                                    .text_color(rgb(theme.text_muted)),
                            ),
                    ),
            )
            .child(
                div()
                    .px_4()
                    .py_3()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .font_family(mono_font.clone())
                            .font_features(tabular_nums_features())
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child(file_name_display)
                            .child(format!(
                                "{} cols · {} rows",
                                modal.preview.headers.len(),
                                modal.preview.total_rows
                            )),
                    )
                    .child({
                        let pick_tbl_e = entity.clone();
                        let tbl_border = surface::control_border_color(tokens);
                        div()
                            .flex()
                            .flex_wrap()
                            .items_end()
                            .gap(px(12.0))
                            .child(
                                div().flex_1().min_w(px(200.0)).child(form_field(
                                    tokens,
                                    i18n.t("sqlite.import.table"),
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .child(modal.table_field.clone()),
                                        )
                                        .child(
                                            div()
                                                .id(("sqlite-import-table-dd", tab_id.0))
                                                .size(px(26.0))
                                                .flex_none()
                                                .rounded(px(tokens.radii.sm))
                                                .border_1()
                                                .border_color(tbl_border)
                                                .bg(surface::control_soft_fill_color(tokens))
                                                .when(!running, |el| {
                                                    el.cursor_pointer()
                                                    .hover(move |s| s.bg(hover_bg))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(
                                                            move |_,
                                                                  event: &MouseDownEvent,
                                                                  _,
                                                                  cx| {
                                                                pick_tbl_e.update(cx, |s, cx| {
                                                                    s.open_dropdown(
                                                                        tab_id,
                                                                        event.position,
                                                                        180.0,
                                                                        DropdownTarget::ImportTable,
                                                                        cx,
                                                                    );
                                                                });
                                                                cx.stop_propagation();
                                                            },
                                                        ),
                                                    )
                                                })
                                                .when(running, |el| el.opacity(0.45))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(
                                                    svg()
                                                        .path(LucideIcon::ChevronDown.path())
                                                        .size(px(12.0))
                                                        .text_color(rgb(theme.text_muted)),
                                                ),
                                        ),
                                )),
                            )
                            .when(
                                entity
                                    .read(cx)
                                    .session(tab_id)
                                    .is_some_and(|s| s.is_sqlite()),
                                |row| {
                                    row.child(
                                        div().pb(px(5.0)).child(
                                            oxideterm_gpui_ui::checkbox::checkbox_with(
                                                tokens,
                                                ("sqlite-import-create", tab_id.0),
                                                i18n.t("sqlite.import.create_table"),
                                                modal.create_table,
                                                oxideterm_gpui_ui::checkbox::CheckboxOptions {
                                                    focused: false,
                                                    disabled: running,
                                                },
                                            )
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |_, _, _, cx| {
                                                    if !running {
                                                        create_entity.update(cx, |s, cx| {
                                                            s.toggle_import_create_table(
                                                                tab_id, cx,
                                                            );
                                                        });
                                                    }
                                                    cx.stop_propagation();
                                                }),
                                            ),
                                        ),
                                    )
                                },
                            )
                    })
                    .child(form_field(
                        tokens,
                        i18n.t("sqlite.import.preview"),
                        preview_table,
                    ))
                    .when_some(modal.progress, |col, p| {
                        let ratio = if p.total == 0 {
                            0.0
                        } else {
                            (p.processed as f32 / p.total as f32).clamp(0.0, 1.0)
                        };
                        col.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .font_family(mono_font.clone())
                                        .font_features(tabular_nums_features())
                                        .text_size(px(tokens.metrics.ui_text_2xs))
                                        .text_color(rgb(theme.text_muted))
                                        .child(
                                            i18n.t("sqlite.import.progress")
                                                .replace("{{done}}", &p.processed.to_string())
                                                .replace("{{total}}", &p.total.to_string()),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(6.0))
                                        .rounded_full()
                                        .bg(surface::control_soft_fill_color(tokens))
                                        .overflow_hidden()
                                        .child(
                                            div().h_full().w(relative(ratio)).bg(rgb(theme.accent)),
                                        ),
                                ),
                        )
                    })
                    .when_some(modal.error.clone(), |col, err| {
                        col.child(
                            div()
                                .px_3()
                                .py(px(6.0))
                                .rounded(px(ctrl_radius))
                                .border_1()
                                .border_color(surface::color_with_alpha(theme.error, 0x44))
                                .bg(surface::color_with_alpha(theme.error, 0x16))
                                .font_family(mono_font.clone())
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.error))
                                .child(err),
                        )
                    }),
            )
            .child(
                div()
                    .px_4()
                    .py(px(10.0))
                    .border_t_1()
                    .border_color(hairline)
                    .bg(surface::control_soft_fill_color(tokens))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        button_with(
                            tokens,
                            i18n.t("common.cancel"),
                            ButtonOptions {
                                variant: ButtonVariant::Secondary,
                                size: ButtonSize::Sm,
                                radius: ButtonRadius::Md,
                                disabled: running,
                            },
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                if !running {
                                    close_footer_entity
                                        .update(cx, |s, cx| s.close_import_modal(tab_id, cx));
                                }
                                cx.stop_propagation();
                            }),
                        ),
                    )
                    .child(
                        button_with(
                            tokens,
                            i18n.t("sqlite.import.run"),
                            ButtonOptions {
                                variant: ButtonVariant::Default,
                                size: ButtonSize::Sm,
                                radius: ButtonRadius::Md,
                                disabled: running,
                            },
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                if !running {
                                    run_entity.update(cx, |s, cx| s.execute_import(tab_id, cx));
                                }
                                cx.stop_propagation();
                            }),
                        ),
                    ),
            );

        dialog_overlay(
            tokens,
            ("sqlite-import-backdrop", tab_id.0),
            card,
            move |_, cx| {
                if !running {
                    close_backdrop_entity.update(cx, |s, cx| s.close_import_modal(tab_id, cx));
                }
            },
        )
    }

    pub(super) fn render_restore_progress(
        &self,
        restore: &RestoreProgressState,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font: &SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let tab_id = self.tab_id;
        let hairline = surface::hairline_divider_color(tokens, false);
        let close_e = self.entity.clone();
        let backdrop_e = self.entity.clone();
        let running = restore.running;
        let ratio = if restore.total == 0 {
            if running { 0.25 } else { 1.0 }
        } else {
            (restore.done as f32 / restore.total as f32).clamp(0.0, 1.0)
        };
        let file_name = restore
            .path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("restore.sql");
        let file_name_display = if oxideterm_gpui_ui::privacy_mode_enabled() {
            oxideterm_gpui_ui::mask_filename(file_name)
        } else {
            file_name.to_owned()
        };

        let card = dialog_card(tokens, 420.0)
            .child(
                div()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(hairline)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        svg()
                            .path(LucideIcon::FileCode.path())
                            .size(px(15.0))
                            .text_color(rgb(theme.accent)),
                    )
                    .child(
                        div()
                            .text_size(px(tokens.metrics.ui_text_sm))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.text_heading))
                            .child(i18n.t("sqlite.restore.title")),
                    ),
            )
            .child(
                div()
                    .px_4()
                    .py_3()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .font_family(mono_font.clone())
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .truncate()
                            .child(file_name_display),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(6.0))
                            .rounded_full()
                            .bg(surface::control_soft_fill_color(tokens))
                            .overflow_hidden()
                            .child(div().h_full().w(relative(ratio)).bg(
                                if restore.error.is_some() {
                                    rgb(theme.error)
                                } else if !running {
                                    rgb(theme.success)
                                } else {
                                    rgb(theme.accent)
                                },
                            )),
                    )
                    .child(
                        div()
                            .font_family(mono_font.clone())
                            .font_features(tabular_nums_features())
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(if restore.error.is_some() {
                                rgb(theme.error)
                            } else if !running {
                                rgb(theme.success)
                            } else {
                                rgb(theme.text)
                            })
                            .child(if let Some(err) = &restore.error {
                                err.clone()
                            } else if !running {
                                i18n.t("sqlite.restore.done")
                                    .replace("{{done}}", &restore.done.to_string())
                            } else {
                                i18n.t("sqlite.restore.progress")
                                    .replace("{{done}}", &restore.done.to_string())
                                    .replace("{{total}}", &restore.total.to_string())
                            }),
                    ),
            )
            .when(!running, |modal| {
                modal.child(
                    div()
                        .px_4()
                        .py(px(10.0))
                        .border_t_1()
                        .border_color(hairline)
                        .bg(surface::control_soft_fill_color(tokens))
                        .flex()
                        .justify_end()
                        .child(
                            button(tokens, i18n.t("window_controls.close"), ButtonTone::Primary)
                                .h(px(28.0))
                                .px(px(12.0))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        close_e.update(cx, |s, cx| {
                                            s.dismiss_restore_progress(tab_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                        ),
                )
            });

        dialog_overlay(
            tokens,
            ("sqlite-restore-backdrop", tab_id.0),
            card,
            move |_, cx| {
                if !running {
                    backdrop_e.update(cx, |s, cx| s.dismiss_restore_progress(tab_id, cx));
                }
            },
        )
    }

    pub(super) fn render_param_prompt(
        &self,
        prompt: &PendingParamPrompt,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font: &SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let tab_id = self.tab_id;
        let hairline = surface::hairline_divider_color(tokens, false);
        let ctrl_radius = control_radius(tokens);
        let cancel_e = self.entity.clone();
        let backdrop_e = self.entity.clone();
        let submit_e = self.entity.clone();

        let mut list = div()
            .id(("sqlite-params-scroll", tab_id.0))
            .max_h(px(300.0))
            .overflow_y_scrollbar()
            .px_4()
            .py_3()
            .flex()
            .flex_col()
            .gap(px(8.0));
        for (spec, field) in prompt.sql.params().iter().zip(&prompt.params) {
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .w(px(110.0))
                            .flex_none()
                            .truncate()
                            .font_family(mono_font.clone())
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme.accent))
                            .child(spec.token.clone()),
                    )
                    .child(div().flex_1().min_w_0().child(field.clone())),
            );
        }

        let card = dialog_card(tokens, 440.0)
            .child(
                div()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(hairline)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        svg()
                            .path(LucideIcon::Terminal.path())
                            .size(px(14.0))
                            .text_color(rgb(theme.accent)),
                    )
                    .child(
                        div()
                            .text_size(px(tokens.metrics.ui_text_sm))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.text_heading))
                            .child(i18n.t("sqlite.params.title")),
                    ),
            )
            .child(list)
            .when_some(prompt.error.clone(), |modal, err| {
                modal.child(
                    div()
                        .mx_4()
                        .mb_3()
                        .px_3()
                        .py(px(6.0))
                        .rounded(px(ctrl_radius))
                        .border_1()
                        .border_color(surface::color_with_alpha(theme.error, 0x44))
                        .bg(surface::color_with_alpha(theme.error, 0x16))
                        .font_family(mono_font.clone())
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.error))
                        .child(err),
                )
            })
            .child(
                div()
                    .px_4()
                    .py(px(10.0))
                    .border_t_1()
                    .border_color(hairline)
                    .bg(surface::control_soft_fill_color(tokens))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        button(tokens, i18n.t("common.cancel"), ButtonTone::Secondary)
                            .h(px(28.0))
                            .px(px(12.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    cancel_e.update(cx, |s, cx| s.cancel_param_prompt(tab_id, cx));
                                    cx.stop_propagation();
                                }),
                            ),
                    )
                    .child(
                        button(tokens, i18n.t("sqlite.query.run"), ButtonTone::Primary)
                            .h(px(28.0))
                            .px(px(12.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    submit_e.update(cx, |s, cx| s.submit_param_prompt(tab_id, cx));
                                    cx.stop_propagation();
                                }),
                            ),
                    ),
            );

        dialog_overlay(
            tokens,
            ("sqlite-param-backdrop", tab_id.0),
            card,
            move |_, cx| {
                backdrop_e.update(cx, |s, cx| s.cancel_param_prompt(tab_id, cx));
            },
        )
    }

    pub(super) fn render_risk_confirm(
        &self,
        risk: &PendingRiskConfirm,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font: &SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let tab_id = self.tab_id;
        let hairline = surface::hairline_divider_color(tokens, false);
        let ctrl_radius = control_radius(tokens);
        let cancel_e = self.entity.clone();
        let backdrop_e = self.entity.clone();
        let confirm_e = self.entity.clone();

        let has_destructive = risk
            .findings
            .iter()
            .any(|f| f.level == SqlRiskLevel::Destructive);

        let mut list = div()
            .id(("sqlite-risk-scroll", tab_id.0))
            .max_h(px(260.0))
            .overflow_y_scrollbar()
            .px_4()
            .py_3()
            .flex()
            .flex_col()
            .gap(px(8.0));
        for finding in &risk.findings {
            let tone = match finding.level {
                SqlRiskLevel::Destructive => StatusTone::Error,
                SqlRiskLevel::Caution => StatusTone::Warning,
                SqlRiskLevel::Safe => StatusTone::Neutral,
            };
            list = list.child(
                div()
                    .p(px(8.0))
                    .rounded(px(ctrl_radius))
                    .border_1()
                    .border_color(hairline)
                    .bg(rgb(theme.bg_sunken))
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(status_pill(
                        tokens,
                        i18n.t(finding.reason_key),
                        StatusPillOptions::new(tone).compact(),
                    ))
                    .child(
                        div()
                            .font_family(mono_font.clone())
                            .text_size(px(tokens.metrics.ui_text_2xs))
                            .text_color(rgb(theme.text))
                            .child(finding.statement_preview.clone()),
                    ),
            );
        }

        let card = dialog_card(tokens, 480.0)
            .child(
                div()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(hairline)
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        svg()
                            .path(LucideIcon::AlertTriangle.path())
                            .size(px(16.0))
                            .text_color(if has_destructive {
                                rgb(theme.error)
                            } else {
                                rgb(theme.warning)
                            }),
                    )
                    .child(
                        div()
                            .text_size(px(tokens.metrics.ui_text_sm))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.text_heading))
                            .child(i18n.t("sqlite.risk.title")),
                    ),
            )
            .child(list)
            .child(
                div()
                    .px_4()
                    .py(px(10.0))
                    .border_t_1()
                    .border_color(hairline)
                    .bg(surface::control_soft_fill_color(tokens))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        button(tokens, i18n.t("common.cancel"), ButtonTone::Secondary)
                            .h(px(28.0))
                            .px(px(12.0))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    cancel_e
                                        .update(cx, |s, cx| s.cancel_risk_execution(tab_id, cx));
                                    cx.stop_propagation();
                                }),
                            ),
                    )
                    .child(
                        button_with(
                            tokens,
                            i18n.t("sqlite.risk.confirm"),
                            ButtonOptions {
                                variant: if has_destructive {
                                    ButtonVariant::Destructive
                                } else {
                                    ButtonVariant::Default
                                },
                                size: ButtonSize::Sm,
                                radius: ButtonRadius::Md,
                                disabled: false,
                            },
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                confirm_e.update(cx, |s, cx| s.confirm_risk_execution(tab_id, cx));
                                cx.stop_propagation();
                            }),
                        ),
                    ),
            );

        dialog_overlay(
            tokens,
            ("sqlite-risk-backdrop", tab_id.0),
            card,
            move |_, cx| {
                backdrop_e.update(cx, |s, cx| s.cancel_risk_execution(tab_id, cx));
            },
        )
    }

    pub(super) fn render_snippets_popover(
        &self,
        session: &SqliteTabSession,
        active_query_inner: Option<u64>,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font: &SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let tab_id = self.tab_id;
        let hairline = surface::hairline_divider_color(tokens, false);
        let hover_bg = surface::control_soft_hover_color(tokens);
        let close_e = self.entity.clone();
        let save_e = self.entity.clone();
        let snippets = self.entity.read(cx).snippets().to_vec();

        let mut list = div()
            .id(("sqlite-snippets-scroll", tab_id.0))
            .max_h(px(240.0))
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap(px(4.0));

        if snippets.is_empty() {
            list = list.child(
                div()
                    .py_4()
                    .text_center()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(i18n.t("sqlite.snippets.empty")),
            );
        } else {
            for (idx, snippet) in snippets.iter().enumerate() {
                let load_e = self.entity.clone();
                let del_e = self.entity.clone();
                let load_id = snippet.id.clone();
                let del_id = snippet.id.clone();
                let preview = snippet.sql.replace('\n', " ");
                list = list.child(
                    div()
                        .id(("sqlite-snippet-item", (tab_id.0 << 8) | idx as u64))
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(tokens.radii.sm))
                        .border_1()
                        .border_color(hairline)
                        .hover(move |s| s.bg(hover_bg))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .when_some(active_query_inner, |row, inner_id| {
                            row.cursor_pointer().on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    load_e.update(cx, |s, cx| {
                                        s.load_snippet_into_query(tab_id, inner_id, &load_id, cx);
                                    });
                                    cx.stop_propagation();
                                }),
                            )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(tokens.metrics.ui_text_xs))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(theme.text_heading))
                                        .child(snippet.title.clone()),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .font_family(mono_font.clone())
                                        .text_size(px(tokens.metrics.ui_text_2xs))
                                        .text_color(rgb(theme.text_muted))
                                        .child(preview),
                                ),
                        )
                        .child(
                            div()
                                .id(("sqlite-snippet-del", (tab_id.0 << 8) | idx as u64))
                                .size(px(22.0))
                                .flex_none()
                                .rounded(px(tokens.radii.xs))
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover_bg))
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        del_e.update(cx, |s, cx| {
                                            s.delete_snippet(tab_id, &del_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                                .child(
                                    svg()
                                        .path(LucideIcon::Trash2.path())
                                        .size(px(12.0))
                                        .text_color(rgb(theme.text_muted)),
                                ),
                        ),
                );
            }
        }

        let anchor = active_query_inner.and_then(|_| self.snippets_anchor.get());
        let card = popover_surface(tokens)
            .when(anchor.is_none(), |card| {
                card.absolute().top(px(44.0)).right(px(12.0))
            })
            .w(px(420.0))
            .max_w(px(420.0))
            .p(px(12.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .pb(px(6.0))
                    .border_b_1()
                    .border_color(hairline)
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
                                    .path(LucideIcon::BookOpen.path())
                                    .size(px(13.0))
                                    .text_color(rgb(theme.accent)),
                            )
                            .child(
                                div()
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme.text_heading))
                                    .child(i18n.t("sqlite.snippets.title")),
                            ),
                    )
                    .child(
                        div()
                            .id(("sqlite-snippets-close", tab_id.0))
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
                                    close_e
                                        .update(cx, |s, cx| s.toggle_snippets_drawer(tab_id, cx));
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
            .when_some(active_query_inner, |panel, inner_id| {
                panel.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(session.snippet_title_field.clone()),
                        )
                        .child(
                            button(tokens, i18n.t("sqlite.snippets.save"), ButtonTone::Primary)
                                .h(px(26.0))
                                .px(px(10.0))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        save_e.update(cx, |s, cx| {
                                            s.save_query_snippet(tab_id, inner_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                        ),
                )
            })
            .child(list);

        if let Some(anchor) = anchor {
            deferred(
                anchored()
                    .anchor(Corner::TopLeft)
                    .position(point(anchor.left(), anchor.bottom() + px(6.0)))
                    .position_mode(AnchoredPositionMode::Window)
                    .snap_to_window_with_margin(px(8.0))
                    .child(self.animated_popover(
                        tokens,
                        ("sqlite-snippets-popover", tab_id.0),
                        card,
                        crate::state::Popover::Snippets,
                        -4.0,
                        point(0.0, 0.0),
                    )),
            )
            .with_priority(oxideterm_gpui_ui::modal::TAURI_POPOVER_LAYER_PRIORITY)
            .into_any_element()
        } else {
            self.animated_popover(
                tokens,
                ("sqlite-snippets-popover", tab_id.0),
                card,
                crate::state::Popover::Snippets,
                -6.0,
                point(0.9, 0.0),
            )
        }
    }
}
