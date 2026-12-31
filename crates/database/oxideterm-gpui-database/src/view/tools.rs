// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{
    SqliteWorkbenchView, dialog_card, dialog_overlay, modals::control_radius, popover_surface,
    select_trigger,
};
use crate::session::{
    CodegenModalState, CompareModalMode, CompareModalState, DropdownTarget, GlobalSearchModalState,
    GlobalSearchMode, MockModalState, SqliteTabSession,
};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    ScrollableElement, StatusPillOptions, StatusTone,
    button::{ButtonTone, button},
    checkbox,
    form_field::form_field,
    icons::LucideIcon,
    motion, segmented_control, status_pill, surface,
};

const SQLITE_SEARCH_MODE_SELECTOR_ID: &str = "sqlite-search-mode";
const SQLITE_COMPARE_MODE_SELECTOR_ID: &str = "sqlite-compare-mode";
use oxideterm_i18n::I18n;
use oxideterm_sqlite::{
    CodegenTarget, DiffKind, GlobalSearchMatchKind, MockPreset, RowDiffKind, SqliteOpenMode,
};
use oxideterm_theme::ThemeTokens;

fn compare_rows(state: &ListState, render: impl Fn(usize) -> AnyElement + 'static) -> AnyElement {
    if state.item_count() <= 6 {
        return div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .children((0..state.item_count()).map(render))
            .into_any_element();
    }
    let bar = oxideterm_gpui_ui::scroll::Scrollbar::for_list(state).id("sqlite-compare-scroll");
    div()
        .relative()
        .h(px(332.))
        .w_full()
        .flex_none()
        .child(
            list(state.clone(), move |i, _, _| {
                div().pb(px(6.)).child(render(i)).into_any_element()
            })
            .size_full(),
        )
        .child(bar)
        .into_any_element()
}

fn modal_header(
    title: String,
    icon: LucideIcon,
    close_id: (&'static str, u64),
    tokens: &ThemeTokens,
    on_close: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let theme = tokens.ui;
    let hover_bg = surface::control_soft_hover_color(tokens);
    let hairline = surface::hairline_divider_color(tokens, false);
    div()
        .h(px(44.0))
        .px_4()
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
                        .path(icon.path())
                        .size(px(15.0))
                        .text_color(rgb(theme.accent)),
                )
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_sm))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme.text_heading))
                        .child(title),
                ),
        )
        .child(
            div()
                .id(close_id)
                .size(px(24.0))
                .rounded(px(tokens.radii.sm))
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, on_close)
                .child(
                    svg()
                        .path(LucideIcon::X.path())
                        .size(px(14.0))
                        .text_color(rgb(theme.text_muted)),
                ),
        )
}

fn mock_preset_label(preset: MockPreset) -> &'static str {
    match preset {
        MockPreset::Auto => "Auto",
        MockPreset::AutoIncrement => "Auto Inc",
        MockPreset::FullName => "Full Name",
        MockPreset::Email => "Email",
        MockPreset::Phone => "Phone",
        MockPreset::Url => "URL",
        MockPreset::Uuid => "UUID",
        MockPreset::IpAddress => "IP",
        MockPreset::Timestamp => "Timestamp",
        MockPreset::Date => "Date",
        MockPreset::Bool => "Bool",
        MockPreset::Integer => "Integer",
        MockPreset::Float => "Float",
        MockPreset::Price => "Price",
        MockPreset::LuhnCard => "Card (Luhn)",
        MockPreset::ShortText => "Text",
        MockPreset::JsonObject => "JSON",
        MockPreset::Null => "NULL",
    }
}

fn search_kind_badge(kind: GlobalSearchMatchKind, tokens: &ThemeTokens) -> (&'static str, u32) {
    let ui = tokens.ui;
    match kind {
        GlobalSearchMatchKind::Table => ("TBL", ui.accent),
        GlobalSearchMatchKind::View => ("VIEW", ui.accent),
        GlobalSearchMatchKind::Column => ("COL", ui.text_muted),
        GlobalSearchMatchKind::Index => ("IDX", ui.warning),
        GlobalSearchMatchKind::Trigger => ("TRG", ui.warning),
        GlobalSearchMatchKind::RowValue => ("ROW", ui.success),
    }
}

impl SqliteWorkbenchView {
    pub(super) fn render_tools_menu_popover(
        &self,
        session: &SqliteTabSession,
        tokens: &ThemeTokens,
        i18n: &I18n,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let tab_id = self.tab_id;
        let entity = self.entity.clone();
        let hairline = surface::hairline_divider_color(tokens, false);
        let hover_bg = surface::control_soft_hover_color(tokens);
        let is_rw = session.mode() == SqliteOpenMode::ReadWrite;

        let item = |id: ElementId,
                    icon: LucideIcon,
                    label: String,
                    action: Box<
            dyn Fn(
                &mut crate::state::SqliteWorkbenchEntity,
                &mut Context<crate::state::SqliteWorkbenchEntity>,
            ),
        >| {
            let e = entity.clone();
            div()
                .id(id)
                .h(px(30.0))
                .px(px(10.0))
                .rounded(px(tokens.radii.sm))
                .hover(move |s| s.bg(hover_bg))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(px(8.0))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |_, _, _, cx| {
                        e.update(cx, |state, cx| action(state, cx));
                        cx.stop_propagation();
                    }),
                )
                .child(
                    svg()
                        .path(icon.path())
                        .size(px(13.5))
                        .flex_none()
                        .text_color(rgb(theme.text_muted)),
                )
                .child(
                    div()
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.text))
                        .child(label),
                )
        };

        let menu = popover_surface(tokens)
            .absolute()
            .top(px(40.0))
            .right(px(12.0))
            .w(px(236.0))
            .p(px(5.0))
            .flex()
            .flex_col()
            .gap(px(1.0))
            .when(
                session.capabilities().is_none_or(|c| c.er_diagram),
                |menu| {
                    menu.child(item(
                        ("sqlite-tool-er", tab_id.0).into(),
                        LucideIcon::GitFork,
                        i18n.t("sqlite.tools.er_diagram"),
                        Box::new(move |s, cx| s.open_er_tab(tab_id, cx)),
                    ))
                },
            )
            .child(item(
                ("sqlite-tool-overview", tab_id.0).into(),
                LucideIcon::Gauge,
                i18n.t("sqlite.tools.overview"),
                Box::new(move |s, cx| s.open_overview_tab(tab_id, cx)),
            ))
            .when(session.is_sqlite(), |menu| {
                menu.child(item(
                    ("sqlite-tool-search", tab_id.0).into(),
                    LucideIcon::Search,
                    i18n.t("sqlite.tools.global_search"),
                    Box::new(move |s, cx| s.open_global_search(tab_id, cx)),
                ))
                .child(div().h(px(1.0)).my(px(3.0)).bg(hairline))
                .child(item(
                    ("sqlite-tool-schema-diff", tab_id.0).into(),
                    LucideIcon::GitCompareArrows,
                    i18n.t("sqlite.tools.schema_diff"),
                    Box::new(move |s, cx| {
                        s.open_compare_modal(tab_id, CompareModalMode::SchemaDiff, cx)
                    }),
                ))
                .child(item(
                    ("sqlite-tool-data-cmp", tab_id.0).into(),
                    LucideIcon::TableProperties,
                    i18n.t("sqlite.tools.data_compare"),
                    Box::new(move |s, cx| {
                        s.open_compare_modal(tab_id, CompareModalMode::DataCompare, cx)
                    }),
                ))
                .child(item(
                    ("sqlite-tool-transfer", tab_id.0).into(),
                    LucideIcon::ArrowLeftRight,
                    i18n.t("sqlite.tools.transfer"),
                    Box::new(move |s, cx| {
                        s.open_compare_modal(tab_id, CompareModalMode::Transfer, cx)
                    }),
                ))
                .child(div().h(px(1.0)).my(px(3.0)).bg(hairline))
                .child(item(
                    ("sqlite-tool-mock", tab_id.0).into(),
                    LucideIcon::Sparkles,
                    i18n.t("sqlite.tools.mock_data"),
                    Box::new(move |s, cx| s.open_mock_modal(tab_id, None, cx)),
                ))
                .child(item(
                    ("sqlite-tool-codegen", tab_id.0).into(),
                    LucideIcon::Code2,
                    i18n.t("sqlite.tools.codegen"),
                    Box::new(move |s, cx| s.open_codegen_modal(tab_id, cx)),
                ))
                .when(is_rw, |col| {
                    col.child(item(
                        ("sqlite-tool-trigger", tab_id.0).into(),
                        LucideIcon::Zap,
                        i18n.t("sqlite.tools.create_trigger"),
                        Box::new(move |s, cx| s.open_create_trigger_dialog(tab_id, None, cx)),
                    ))
                })
            })
            .when_some(session.capabilities(), |menu, caps| {
                let mut list = div()
                    .id("db-tools")
                    .max_h(px(320.))
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .gap(px(1.));
                for (index, action) in caps.maintenance_actions.iter().enumerate() {
                    if action.requires_write && caps.read_only {
                        continue;
                    }
                    let id = action.id.clone();
                    list = list.child(item(
                        ("db-maintenance", index).into(),
                        LucideIcon::Wrench,
                        action.label.clone(),
                        Box::new(move |s, cx| {
                            s.run_maintenance_action(tab_id, id.clone(), serde_json::json!({}), cx)
                        }),
                    ));
                }
                menu.child(list)
            });

        motion::popover_zoom_enter(
            tokens,
            ("sqlite-tools-popover", tab_id.0),
            self.popover(menu, crate::state::Popover::Tools),
            -6.0,
            point(0.92, 0.0),
        )
    }

    pub(super) fn render_global_search_modal(
        &self,
        modal: &GlobalSearchModalState,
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
        let close_bg = entity.clone();
        let close_hdr = entity.clone();
        let obj_e = entity.clone();
        let data_e = entity.clone();
        let run_e = entity.clone();

        let active_search_idx = usize::from(modal.mode == GlobalSearchMode::Data);
        let prev_search_idx = self
            .user_motion
            .previous_index_for(SQLITE_SEARCH_MODE_SELECTOR_ID, active_search_idx)
            .unwrap_or(active_search_idx)
            .min(1);
        let search_transitioning = self
            .user_motion
            .is_active_for(SQLITE_SEARCH_MODE_SELECTOR_ID, active_search_idx);
        let search_indicator = segmented_control::selection_indicator(
            tokens,
            SQLITE_SEARCH_MODE_SELECTOR_ID,
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(relative(0.5))
                .rounded(px(tokens.radii.xs))
                .bg(rgb(theme.bg_card)),
            prev_search_idx as f32 * 0.5,
            active_search_idx as f32 * 0.5,
            search_transitioning,
        );
        let mode_btn = |id: &'static str,
                        label: String,
                        active: bool,
                        target: GlobalSearchMode,
                        idx: usize,
                        e: Entity<crate::state::SqliteWorkbenchEntity>| {
            div()
                .id((id, tab_id.0))
                .relative()
                .h(px(24.0))
                .px(px(10.0))
                .rounded(px(tokens.radii.xs))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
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
                    cx.listener(move |this, _, _, cx| {
                        this.user_motion.begin_with_previous_index(
                            SQLITE_SEARCH_MODE_SELECTOR_ID,
                            Some(active_search_idx),
                            idx,
                            None,
                        );
                        e.update(cx, |s, cx| s.set_global_search_mode(tab_id, target, cx));
                        cx.stop_propagation();
                    }),
                )
                .child(label)
        };

        let mut results = div()
            .id(("sqlite-search-results", tab_id.0))
            .flex_1()
            .min_h(px(240.0))
            .max_h(px(380.0))
            .overflow_y_scrollbar()
            .px_4()
            .py_2()
            .flex()
            .flex_col()
            .gap(px(4.0));

        if modal.searching {
            results = results.child(
                div()
                    .py_8()
                    .flex()
                    .justify_center()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(i18n.t("sqlite.search.searching")),
            );
        } else if let Some(err) = &modal.error {
            results = results.child(
                div()
                    .py_4()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.error))
                    .child(err.clone()),
            );
        } else if modal.hits.is_empty() {
            results = results.child(
                div()
                    .py_8()
                    .flex()
                    .justify_center()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(i18n.t("sqlite.search.empty")),
            );
        } else {
            for (idx, hit) in modal.hits.iter().enumerate() {
                let (tag, tag_hex) = search_kind_badge(hit.kind, tokens);
                let hit_clone = hit.clone();
                let open_e = entity.clone();
                let title = match (&hit.table_name, &hit.column_name) {
                    (Some(t), Some(c)) => format!("{t}.{c}"),
                    (Some(t), None) if t != &hit.object_name => {
                        format!("{} ({t})", hit.object_name)
                    }
                    _ => hit.object_name.clone(),
                };
                results = results.child(
                    div()
                        .id(("sqlite-search-hit", (tab_id.0 << 10) | idx as u64))
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(tokens.radii.sm))
                        .border_1()
                        .border_color(hairline)
                        .hover(move |s| s.bg(hover_bg))
                        .cursor_pointer()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                open_e.update(cx, |s, cx| {
                                    s.activate_global_search_hit(tab_id, hit_clone.clone(), cx);
                                });
                                cx.stop_propagation();
                            }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .flex_none()
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded(px(3.0))
                                        .bg(surface::color_with_alpha(tag_hex, 0x22))
                                        .font_family(mono_font.clone())
                                        .text_size(px(9.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(tag_hex))
                                        .child(tag),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .truncate()
                                        .font_family(mono_font.clone())
                                        .text_size(px(tokens.metrics.ui_text_xs))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(theme.text_heading))
                                        .child(title),
                                ),
                        )
                        .child(
                            div()
                                .truncate()
                                .font_family(mono_font.clone())
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .text_color(rgb(theme.text_muted))
                                .child(if oxideterm_gpui_ui::privacy_mode_enabled() {
                                    oxideterm_gpui_ui::redact_sensitive_text(
                                        &hit.snippet,
                                        true,
                                        true,
                                    )
                                } else {
                                    hit.snippet.clone()
                                }),
                        ),
                );
            }
        }

        let card = dialog_card(tokens, 620.0)
            .child(modal_header(
                i18n.t("sqlite.search.title"),
                LucideIcon::Search,
                ("sqlite-search-close", tab_id.0),
                tokens,
                cx.listener(move |_, _, _, cx| {
                    close_hdr.update(cx, |s, cx| s.close_global_search(tab_id, cx));
                    cx.stop_propagation();
                }),
            ))
            .child(
                div()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(hairline)
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(div().flex_1().min_w_0().child(modal.query_field.clone()))
                            .child(
                                button(tokens, i18n.t("sqlite.search.run"), ButtonTone::Primary)
                                    .h(px(28.0))
                                    .px(px(12.0))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            run_e.update(cx, |s, cx| {
                                                s.run_global_search(tab_id, cx);
                                            });
                                            cx.stop_propagation();
                                        }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .p(px(2.0))
                                    .rounded(px(tokens.radii.sm))
                                    .border_1()
                                    .border_color(border)
                                    .bg(surface::control_soft_fill_color(tokens))
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .relative()
                                            .grid()
                                            .grid_cols(2)
                                            .child(search_indicator)
                                            .child(mode_btn(
                                                "sqlite-search-obj",
                                                i18n.t("sqlite.search.mode_objects"),
                                                modal.mode == GlobalSearchMode::Objects,
                                                GlobalSearchMode::Objects,
                                                0,
                                                obj_e,
                                            ))
                                            .child(mode_btn(
                                                "sqlite-search-data",
                                                i18n.t("sqlite.search.mode_data"),
                                                modal.mode == GlobalSearchMode::Data,
                                                GlobalSearchMode::Data,
                                                1,
                                                data_e,
                                            )),
                                    ),
                            )
                            .when(!modal.hits.is_empty(), |row| {
                                row.child(
                                    div()
                                        .font_family(mono_font.clone())
                                        .text_size(px(tokens.metrics.ui_text_2xs))
                                        .text_color(rgb(theme.text_muted))
                                        .child(
                                            i18n.t("sqlite.search.hits_count").replace(
                                                "{{count}}",
                                                &modal.hits.len().to_string(),
                                            ),
                                        ),
                                )
                            }),
                    ),
            )
            .child(results);

        dialog_overlay(
            tokens,
            ("sqlite-search-modal", tab_id.0),
            card,
            move |_, cx| {
                close_bg.update(cx, |s, cx| s.close_global_search(tab_id, cx));
            },
        )
    }

    pub(super) fn render_compare_modal(
        &self,
        modal: &CompareModalState,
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
        let close_bg = entity.clone();
        let close_hdr = entity.clone();
        let pick_e = entity.clone();
        let table_e = entity.clone();
        let create_e = entity.clone();
        let run_e = entity.clone();
        let copy_e = entity.clone();
        let apply_e = entity.clone();

        let has_sql = modal.has_sql();

        let active_cmp_idx = match modal.mode {
            CompareModalMode::SchemaDiff => 0,
            CompareModalMode::DataCompare => 1,
            CompareModalMode::Transfer => 2,
        };
        let prev_cmp_idx = self
            .user_motion
            .previous_index_for(SQLITE_COMPARE_MODE_SELECTOR_ID, active_cmp_idx)
            .unwrap_or(active_cmp_idx)
            .min(2);
        let cmp_transitioning = self
            .user_motion
            .is_active_for(SQLITE_COMPARE_MODE_SELECTOR_ID, active_cmp_idx);
        let cmp_indicator = segmented_control::selection_indicator(
            tokens,
            SQLITE_COMPARE_MODE_SELECTOR_ID,
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(relative(1.0 / 3.0))
                .rounded(px(tokens.radii.xs))
                .bg(rgb(theme.bg_card)),
            prev_cmp_idx as f32 / 3.0,
            active_cmp_idx as f32 / 3.0,
            cmp_transitioning,
        );
        let mode_chip = |id: &'static str, mode: CompareModalMode, idx: usize, label: String| {
            let active = modal.mode == mode;
            let e = entity.clone();
            div()
                .id((id, tab_id.0))
                .relative()
                .h(px(24.0))
                .px(px(10.0))
                .rounded(px(tokens.radii.xs))
                .cursor_pointer()
                .flex()
                .items_center()
                .justify_center()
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
                    cx.listener(move |this, _, _, cx| {
                        this.user_motion.begin_with_previous_index(
                            SQLITE_COMPARE_MODE_SELECTOR_ID,
                            Some(active_cmp_idx),
                            idx,
                            None,
                        );
                        e.update(cx, |s, cx| s.set_compare_mode(tab_id, mode, cx));
                        cx.stop_propagation();
                    }),
                )
                .child(label)
        };

        let mut report_body = div()
            .id(("sqlite-compare-body", tab_id.0))
            .flex_1()
            .min_h(px(220.0))
            .max_h(px(360.0))
            .overflow_y_scrollbar()
            .px_4()
            .py_3()
            .flex()
            .flex_col()
            .gap(px(6.0));

        if modal.running {
            report_body = report_body.child(
                div()
                    .py_8()
                    .flex()
                    .justify_center()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(i18n.t("plugin.status.loading")),
            );
        } else if let Some(err) = &modal.error {
            report_body = report_body.child(
                div()
                    .p(px(10.0))
                    .rounded(px(control_radius(tokens)))
                    .border_1()
                    .border_color(surface::color_with_alpha(theme.error, 0x55))
                    .bg(surface::color_with_alpha(theme.error, 0x14))
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.error))
                    .child(err.clone()),
            );
        } else if let Some(report) = &modal.schema_report {
            if report.items.is_empty() {
                report_body = report_body.child(
                    div()
                        .py_8()
                        .flex()
                        .justify_center()
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.success))
                        .child(i18n.t("sqlite.compare.no_diff")),
                );
            } else {
                let report = report.clone();
                let font = mono_font.clone();
                let tokens = *tokens;
                let i18n = i18n.clone();
                report_body = report_body.child(compare_rows(&modal.report_list, move |index| {
                    let tokens = &tokens;
                    let mono_font = &font;
                    let item = &report.items[index];
                    let (label_key, tone_hex) = match item.kind {
                        DiffKind::Added => ("sqlite.compare.added", theme.success),
                        DiffKind::Removed => ("sqlite.compare.removed", theme.error),
                        DiffKind::Modified => ("sqlite.compare.modified", theme.warning),
                    };

                    div()
                        .p(px(8.0))
                        .rounded(px(tokens.radii.sm))
                        .border_1()
                        .border_color(hairline)
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded(px(3.0))
                                        .bg(surface::color_with_alpha(tone_hex, 0x22))
                                        .text_size(px(9.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(tone_hex))
                                        .child(i18n.t(label_key)),
                                )
                                .child(
                                    div()
                                        .font_family(mono_font.clone())
                                        .text_size(px(9.5))
                                        .text_color(rgb(theme.text_muted))
                                        .child(item.object_type),
                                )
                                .child(
                                    div()
                                        .font_family(mono_font.clone())
                                        .text_size(px(tokens.metrics.ui_text_xs))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(theme.text_heading))
                                        .child(item.name.clone()),
                                ),
                        )
                        .when_some(item.migration_sql.clone(), |box_el, sql| {
                            box_el.child(
                                div()
                                    .p(px(6.0))
                                    .rounded(px(tokens.radii.xs))
                                    .bg(surface::control_soft_fill_color(tokens))
                                    .font_family(mono_font.clone())
                                    .text_size(px(10.5))
                                    .text_color(rgb(theme.text))
                                    .child(sql),
                            )
                        })
                        .into_any_element()
                }));
            }
        } else if let Some(report) = &modal.data_report {
            let report = report.clone();
            let font = mono_font.clone();
            let tokens = *tokens;
            let i18n = i18n.clone();
            report_body = report_body.child(compare_rows(&modal.report_list, move |index| {
                let tokens = &tokens;
                let mono_font = &font;
                if index == 0 {
                    let mut report_body = div().flex().flex_col().gap(px(6.)).child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .pb(px(4.0))
                            .child(status_pill(
                                tokens,
                                format!(
                                    "{}: {}",
                                    i18n.t("sqlite.compare.identical"),
                                    report.identical_count
                                ),
                                StatusPillOptions::new(StatusTone::Neutral).compact(),
                            ))
                            .child(status_pill(
                                tokens,
                                format!(
                                    "{}: {}",
                                    i18n.t("sqlite.compare.only_source"),
                                    report.only_in_source
                                ),
                                StatusPillOptions::new(StatusTone::Success).compact(),
                            ))
                            .child(status_pill(
                                tokens,
                                format!(
                                    "{}: {}",
                                    i18n.t("sqlite.compare.only_target"),
                                    report.only_in_target
                                ),
                                StatusPillOptions::new(StatusTone::Error).compact(),
                            ))
                            .child(status_pill(
                                tokens,
                                format!(
                                    "{}: {}",
                                    i18n.t("sqlite.compare.modified"),
                                    report.modified
                                ),
                                StatusPillOptions::new(StatusTone::Warning).compact(),
                            )),
                    );
                    if report.entries.is_empty() {
                        report_body = report_body.child(
                            div()
                                .py_6()
                                .flex()
                                .justify_center()
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.success))
                                .child(i18n.t("sqlite.compare.no_diff")),
                        );
                    }
                    return report_body.into_any_element();
                }
                let entry = &report.entries[index - 1];
                let (tag_key, hex) = match entry.kind {
                    RowDiffKind::OnlyInSource => ("sqlite.compare.only_source", theme.success),
                    RowDiffKind::OnlyInTarget => ("sqlite.compare.only_target", theme.error),
                    RowDiffKind::Modified => ("sqlite.compare.modified", theme.warning),
                };

                div()
                    .p(px(8.0))
                    .rounded(px(tokens.radii.sm))
                    .border_1()
                    .border_color(hairline)
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(3.0))
                                    .bg(surface::color_with_alpha(hex, 0x22))
                                    .text_size(px(9.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(hex))
                                    .child(i18n.t(tag_key)),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .font_family(mono_font.clone())
                                    .text_size(px(tokens.metrics.ui_text_2xs))
                                    .text_color(rgb(theme.text_heading))
                                    .child(entry.key_label.clone()),
                            ),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_family(mono_font.clone())
                            .text_size(px(10.0))
                            .text_color(rgb(theme.text_muted))
                            .child(entry.sync_sql.clone()),
                    )
                    .into_any_element()
            }));
        } else if let Some(summary) = &modal.transfer_summary {
            report_body = report_body.child(
                div()
                    .p(px(12.0))
                    .rounded(px(control_radius(tokens)))
                    .border_1()
                    .border_color(surface::color_with_alpha(theme.success, 0x55))
                    .bg(surface::color_with_alpha(theme.success, 0x16))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(tokens.metrics.ui_text_sm))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme.success))
                            .child(
                                i18n.t("sqlite.compare.copied_rows")
                                    .replace("{{count}}", &summary.rows_copied.to_string()),
                            ),
                    )
                    .child(
                        div()
                            .font_family(mono_font.clone())
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child(summary.table.clone()),
                    ),
            );
        }

        let target_label = modal
            .target_path
            .as_ref()
            .map(|p| {
                let raw = p.display().to_string();
                if oxideterm_gpui_ui::privacy_mode_enabled() {
                    oxideterm_gpui_ui::mask_path(&raw)
                } else {
                    raw
                }
            })
            .unwrap_or_else(|| i18n.t("sqlite.compare.no_target"));

        let card = dialog_card(tokens, 680.0)
            .child(modal_header(
                i18n.t("sqlite.compare.title"),
                LucideIcon::FileCode,
                ("sqlite-cmp-close", tab_id.0),
                tokens,
                cx.listener(move |_, _, _, cx| {
                    close_hdr.update(cx, |s, cx| s.close_compare_modal(tab_id, cx));
                    cx.stop_propagation();
                }),
            ))
            .child(
                div()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(hairline)
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .self_start()
                            .p(px(2.0))
                            .rounded(px(tokens.radii.sm))
                            .border_1()
                            .border_color(border)
                            .bg(surface::control_soft_fill_color(tokens))
                            .overflow_hidden()
                            .child(
                                div()
                                    .relative()
                                    .grid()
                                    .grid_cols(3)
                                    .child(cmp_indicator)
                                    .child(mode_chip(
                                        "sqlite-cmp-schema",
                                        CompareModalMode::SchemaDiff,
                                        0,
                                        i18n.t("sqlite.compare.mode_schema"),
                                    ))
                                    .child(mode_chip(
                                        "sqlite-cmp-data",
                                        CompareModalMode::DataCompare,
                                        1,
                                        i18n.t("sqlite.compare.mode_data"),
                                    ))
                                    .child(mode_chip(
                                        "sqlite-cmp-transfer",
                                        CompareModalMode::Transfer,
                                        2,
                                        i18n.t("sqlite.compare.mode_transfer"),
                                    )),
                            ),
                    )
                    .child(form_field(
                        tokens,
                        i18n.t("sqlite.compare.select_target"),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                button(
                                    tokens,
                                    i18n.t("sqlite.compare.pick_target"),
                                    ButtonTone::Secondary,
                                )
                                .h(px(28.0))
                                .px(px(10.0))
                                .flex_none()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        pick_e.update(cx, |s, cx| {
                                            s.request_compare_target_db(tab_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .h(px(28.0))
                                    .px(px(8.0))
                                    .rounded(px(tokens.radii.sm))
                                    .border_1()
                                    .border_color(hairline)
                                    .bg(surface::control_soft_fill_color(tokens))
                                    .flex()
                                    .items_center()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .truncate()
                                            .font_family(mono_font.clone())
                                            .text_size(px(tokens.metrics.ui_text_2xs))
                                            .text_color(if modal.target_path.is_some() {
                                                rgb(theme.text)
                                            } else {
                                                rgb(theme.text_muted)
                                            })
                                            .child(target_label),
                                    ),
                            ),
                    ))
                    .when(modal.mode != CompareModalMode::SchemaDiff, |col| {
                        col.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_end()
                                .gap(px(10.0))
                                .child(div().flex_1().min_w(px(180.0)).child(form_field(
                                    tokens,
                                    i18n.t("sqlite.compare.table"),
                                    select_trigger(
                                        tokens,
                                        ("sqlite-cmp-table", tab_id.0),
                                        if modal.selected_table.is_empty() {
                                            "—".to_owned()
                                        } else {
                                            modal.selected_table.clone()
                                        },
                                        modal.selected_table.is_empty(),
                                        false,
                                        Some(mono_font),
                                        cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                            table_e.update(cx, |s, cx| {
                                                s.open_dropdown(
                                                    tab_id,
                                                    event.position,
                                                    200.0,
                                                    DropdownTarget::CompareTable,
                                                    cx,
                                                );
                                            });
                                            cx.stop_propagation();
                                        }),
                                    ),
                                )))
                                .when(modal.mode == CompareModalMode::Transfer, |row| {
                                    row.child(
                                        checkbox::checkbox(
                                            tokens,
                                            ("sqlite-cmp-create-tbl", tab_id.0),
                                            i18n.t("sqlite.compare.create_if_missing"),
                                            modal.create_if_missing,
                                        )
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |_, _, _, cx| {
                                                create_e.update(cx, |s, cx| {
                                                    s.toggle_compare_create_table(tab_id, cx);
                                                });
                                                cx.stop_propagation();
                                            }),
                                        ),
                                    )
                                }),
                        )
                    }),
            )
            .child(report_body)
            .child(
                div()
                    .h(px(48.0))
                    .px_4()
                    .border_t_1()
                    .border_color(hairline)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .when(has_sql, |row| {
                                row.child(
                                    button(
                                        tokens,
                                        i18n.t("sqlite.compare.copy_sql"),
                                        ButtonTone::Secondary,
                                    )
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            copy_e
                                                .update(cx, |s, cx| s.copy_compare_sql(tab_id, cx));
                                            cx.stop_propagation();
                                        }),
                                    ),
                                )
                                .child(
                                    button(
                                        tokens,
                                        i18n.t("sqlite.compare.apply_sql"),
                                        ButtonTone::Secondary,
                                    )
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            apply_e.update(cx, |s, cx| {
                                                s.apply_compare_sql_to_target(tab_id, cx);
                                            });
                                            cx.stop_propagation();
                                        }),
                                    ),
                                )
                            }),
                    )
                    .child(
                        button(tokens, i18n.t("sqlite.compare.run"), ButtonTone::Primary)
                            .h(px(28.0))
                            .px(px(14.0))
                            .when(modal.running, |el| el.opacity(0.5))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    run_e.update(cx, |s, cx| {
                                        s.run_compare_or_transfer(tab_id, cx);
                                    });
                                    cx.stop_propagation();
                                }),
                            ),
                    ),
            );

        dialog_overlay(
            tokens,
            ("sqlite-compare-modal", tab_id.0),
            card,
            move |_, cx| {
                close_bg.update(cx, |s, cx| s.close_compare_modal(tab_id, cx));
            },
        )
    }

    pub(super) fn render_mock_modal(
        &self,
        modal: &MockModalState,
        is_rw: bool,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font: &SharedString,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = tokens.ui;
        let tab_id = self.tab_id;
        let entity = self.entity.clone();
        let hairline = surface::hairline_divider_color(tokens, false);
        let close_bg = entity.clone();
        let close_hdr = entity.clone();
        let close_btn = entity.clone();
        let table_e = entity.clone();
        let exec_e = entity.clone();

        let can_run =
            is_rw && !modal.running && modal.preview_sql.is_ok() && !modal.rules.is_empty();

        let mut rules_list = div()
            .id(("sqlite-mock-rules", tab_id.0))
            .max_h(px(210.0))
            .overflow_y_scrollbar()
            .flex()
            .flex_col()
            .gap(px(5.0));

        if modal.rules.is_empty() {
            rules_list = rules_list.child(
                div()
                    .py_4()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(i18n.t("sqlite.mock.empty")),
            );
        } else {
            for (idx, rule) in modal.rules.iter().enumerate() {
                let preset_e = entity.clone();
                rules_list = rules_list.child(
                    div()
                        .h(px(28.0))
                        .px(px(8.0))
                        .rounded(px(tokens.radii.sm))
                        .border_1()
                        .border_color(hairline)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .font_family(mono_font.clone())
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text))
                                .child(rule.column_name.clone()),
                        )
                        .child(
                            select_trigger(
                                tokens,
                                ("sqlite-mock-preset", (tab_id.0 << 8) | idx as u64),
                                mock_preset_label(rule.preset).to_owned(),
                                false,
                                true,
                                Some(mono_font),
                                cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                    preset_e.update(cx, |s, cx| {
                                        s.open_dropdown(
                                            tab_id,
                                            event.position,
                                            150.0,
                                            DropdownTarget::MockPreset { rule_index: idx },
                                            cx,
                                        );
                                    });
                                    cx.stop_propagation();
                                }),
                            )
                            .w(px(136.0))
                            .flex_none(),
                        ),
                );
            }
        }

        let preview_box = div()
            .id(("sqlite-mock-preview", tab_id.0))
            .max_h(px(110.0))
            .overflow_y_scrollbar()
            .p(px(8.0))
            .rounded(px(tokens.radii.sm))
            .border_1()
            .border_color(hairline)
            .bg(surface::control_soft_fill_color(tokens))
            .font_family(mono_font.clone())
            .text_size(px(10.5))
            .text_color(match &modal.preview_sql {
                Ok(_) => rgb(theme.text),
                Err(_) => rgb(theme.error),
            })
            .child(match &modal.preview_sql {
                Ok(sql) if !sql.is_empty() => sql.clone(),
                Ok(_) => "—".to_owned(),
                Err(err) => err.clone(),
            });

        let card = dialog_card(tokens, 600.0)
            .child(modal_header(
                i18n.t("sqlite.mock.title"),
                LucideIcon::Sparkles,
                ("sqlite-mock-close", tab_id.0),
                tokens,
                cx.listener(move |_, _, _, cx| {
                    close_hdr.update(cx, |s, cx| s.close_mock_modal(tab_id, cx));
                    cx.stop_propagation();
                }),
            ))
            .child(
                div()
                    .px_4()
                    .py_3()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_end()
                            .gap(px(10.0))
                            .child(div().flex_1().min_w(px(180.0)).child(form_field(
                                tokens,
                                i18n.t("sqlite.mock.table"),
                                select_trigger(
                                    tokens,
                                    ("sqlite-mock-table", tab_id.0),
                                    if modal.table.is_empty() {
                                        "—".to_owned()
                                    } else {
                                        modal.table.clone()
                                    },
                                    modal.table.is_empty(),
                                    false,
                                    Some(mono_font),
                                    cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                                        table_e.update(cx, |s, cx| {
                                            s.open_dropdown(
                                                tab_id,
                                                event.position,
                                                200.0,
                                                DropdownTarget::MockTable,
                                                cx,
                                            );
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                            )))
                            .child(div().w(px(110.0)).flex_none().child(form_field(
                                tokens,
                                i18n.t("sqlite.mock.rows"),
                                modal.row_count_field.clone(),
                            )))
                            .child(div().w(px(110.0)).flex_none().child(form_field(
                                tokens,
                                i18n.t("sqlite.mock.seed"),
                                modal.seed_field.clone(),
                            ))),
                    )
                    .child(
                        div()
                            .rounded(px(tokens.radii.sm))
                            .border_1()
                            .border_color(hairline)
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .h(px(26.0))
                                    .px(px(10.0))
                                    .border_b_1()
                                    .border_color(hairline)
                                    .bg(surface::control_soft_fill_color(tokens))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(px(tokens.metrics.ui_text_2xs))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(theme.text_muted))
                                    .child(i18n.t("sqlite.structure.columns"))
                                    .child(
                                        div()
                                            .w(px(136.0))
                                            .flex_none()
                                            .child(i18n.t("sqlite.mock.preset")),
                                    ),
                            )
                            .child(div().p(px(6.0)).child(rules_list)),
                    )
                    .child(form_field(
                        tokens,
                        i18n.t("sqlite.mock.preview"),
                        preview_box,
                    ))
                    .when_some(modal.error.clone(), |col, err| {
                        col.child(
                            div()
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.error))
                                .child(err),
                        )
                    }),
            )
            .child(
                div()
                    .h(px(48.0))
                    .px_4()
                    .border_t_1()
                    .border_color(hairline)
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .child(
                        button(
                            tokens,
                            i18n.t("common.actions.cancel"),
                            ButtonTone::Secondary,
                        )
                        .h(px(28.0))
                        .px(px(12.0))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                close_btn.update(cx, |s, cx| s.close_mock_modal(tab_id, cx));
                                cx.stop_propagation();
                            }),
                        ),
                    )
                    .child(
                        button(tokens, i18n.t("sqlite.mock.generate"), ButtonTone::Primary)
                            .h(px(28.0))
                            .px(px(14.0))
                            .when(!can_run, |el| el.opacity(0.45))
                            .when(can_run, |el| {
                                el.on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        exec_e
                                            .update(cx, |s, cx| s.execute_mock_insert(tab_id, cx));
                                        cx.stop_propagation();
                                    }),
                                )
                            }),
                    ),
            );

        dialog_overlay(
            tokens,
            ("sqlite-mock-modal", tab_id.0),
            card,
            move |_, cx| {
                close_bg.update(cx, |s, cx| s.close_mock_modal(tab_id, cx));
            },
        )
    }

    pub(super) fn render_codegen_modal(
        &self,
        modal: &CodegenModalState,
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
        let close_bg = entity.clone();
        let close_hdr = entity.clone();
        let copy_e = entity.clone();
        let export_e = entity.clone();

        let mut targets_row = div().flex().flex_wrap().items_center().gap(px(5.0));
        for target in CodegenTarget::ALL {
            let active = modal.target == *target;
            let t = *target;
            let e = entity.clone();
            targets_row = targets_row.child(
                div()
                    .id(("sqlite-codegen-target", (tab_id.0 << 5) | (t as u64)))
                    .h(px(24.0))
                    .px(px(8.0))
                    .rounded(px(tokens.radii.sm))
                    .border_1()
                    .border_color(if active {
                        surface::color_with_alpha(theme.accent, 0x77)
                    } else {
                        border
                    })
                    .bg(if active {
                        surface::color_with_alpha(theme.accent, 0x1e)
                    } else {
                        surface::control_soft_fill_color(tokens)
                    })
                    .hover(move |s| if active { s } else { s.bg(hover_bg) })
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .text_size(px(tokens.metrics.ui_text_2xs))
                    .font_weight(if active {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if active {
                        rgb(theme.accent)
                    } else {
                        rgb(theme.text)
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |_, _, _, cx| {
                            e.update(cx, |s, cx| s.set_codegen_target(tab_id, t, cx));
                            cx.stop_propagation();
                        }),
                    )
                    .child(t.label()),
            );
        }

        let code_body = div()
            .id(("sqlite-codegen-output", tab_id.0))
            .flex_1()
            .min_h(px(280.0))
            .max_h(px(420.0))
            .overflow_y_scrollbar()
            .m_4()
            .p(px(12.0))
            .rounded(px(control_radius(tokens)))
            .border_1()
            .border_color(hairline)
            .bg(surface::control_soft_fill_color(tokens))
            .font_family(mono_font.clone())
            .text_size(px(11.0))
            .text_color(if modal.error.is_some() {
                rgb(theme.error)
            } else {
                rgb(theme.text)
            })
            .child(if modal.loading {
                i18n.t("plugin.status.loading")
            } else if let Some(err) = &modal.error {
                err.clone()
            } else if modal.output.is_empty() {
                i18n.t("sqlite.codegen.empty")
            } else {
                modal.output.clone()
            });

        let card = dialog_card(tokens, 720.0)
            .child(modal_header(
                i18n.t("sqlite.codegen.title"),
                LucideIcon::Code2,
                ("sqlite-codegen-close", tab_id.0),
                tokens,
                cx.listener(move |_, _, _, cx| {
                    close_hdr.update(cx, |s, cx| s.close_codegen_modal(tab_id, cx));
                    cx.stop_propagation();
                }),
            ))
            .child(
                div()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(hairline)
                    .child(targets_row),
            )
            .child(code_body)
            .child(
                div()
                    .h(px(48.0))
                    .px_4()
                    .border_t_1()
                    .border_color(hairline)
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .when(!modal.output.is_empty(), |row| {
                        row.child(
                            button(tokens, i18n.t("sqlite.codegen.copy"), ButtonTone::Secondary)
                                .h(px(28.0))
                                .px(px(12.0))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        copy_e.update(cx, |s, cx| {
                                            s.copy_codegen_output(tab_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                        )
                        .child(
                            button(tokens, i18n.t("sqlite.codegen.export"), ButtonTone::Primary)
                                .h(px(28.0))
                                .px(px(14.0))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |_, _, _, cx| {
                                        export_e.update(cx, |s, cx| {
                                            s.export_codegen_output(tab_id, cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                ),
                        )
                    }),
            );

        dialog_overlay(
            tokens,
            ("sqlite-codegen-modal", tab_id.0),
            card,
            move |_, cx| {
                close_bg.update(cx, |s, cx| s.close_codegen_modal(tab_id, cx));
            },
        )
    }
}
