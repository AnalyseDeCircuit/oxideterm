// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use std::rc::Rc;
pub(super) struct PluginRowCallbacks {
    pub on_select: Rc<dyn Fn(u64, serde_json::Value, &mut App)>,
    pub on_activate: Rc<dyn Fn(serde_json::Value, &mut App)>,
    pub on_context_menu: Option<Rc<dyn Fn(serde_json::Value, Point<Pixels>, &mut App)>>,
}

pub struct ControlStyle {
    pub tokens: ThemeTokens,
}
impl ControlStyle {
    pub(super) fn render_lucide_icon(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
        svg()
            .path(icon.path())
            .size(px(size))
            .text_color(color)
            .into_any_element()
    }
    pub fn render_native_plugin_alert_control(
        &self,
        control: &plugin_host::NativePluginDeclarativeUiControl,
    ) -> AnyElement {
        let tone = native_plugin_ui_state_tone(control.tone.as_deref());
        oxideterm_gpui_ui::state_notice(
            &self.tokens,
            tone,
            Self::render_lucide_icon(
                LucideIcon::from_plugin_name(control.icon.as_deref().unwrap_or("info")),
                self.tokens.metrics.ui_menu_icon_size,
                rgb(native_plugin_ui_tone_color(
                    &self.tokens,
                    control.tone.as_deref(),
                )),
            ),
            native_plugin_control_label(control, ""),
            control.description.clone(),
        )
        .into_any_element()
    }

    pub fn render_native_plugin_form_field(
        &self,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        input: impl IntoElement,
    ) -> AnyElement {
        self.render_native_plugin_form_field_in(control, input, false)
    }

    pub fn render_native_plugin_form_field_in(
        &self,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        input: impl IntoElement,
        in_horizontal: bool,
    ) -> AnyElement {
        let mut field = div().flex().flex_col().gap(px(self.tokens.spacing.one));
        field = if in_horizontal {
            if control.kind == "select" {
                field.min_w(px(108.0)).flex_none()
            } else {
                field.flex_1().min_w(px(140.0))
            }
        } else {
            field.w_full()
        };
        if let Some(label) = control.label.clone() {
            field = field.child(oxideterm_gpui_ui::form_field(&self.tokens, label, input));
        } else {
            field = field.child(input);
        }
        field
            .when_some(control.description.clone(), |field, description| {
                field.child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(description),
                )
            })
            .into_any_element()
    }

    pub fn render_native_plugin_divider_control(&self) -> AnyElement {
        oxideterm_gpui_ui::separator::separator(
            &self.tokens,
            oxideterm_gpui_ui::separator::SeparatorOrientation::Horizontal,
        )
        .into_any_element()
    }

    /// Static icon + value pair with an optional hover hint, used by plugin
    /// status rows. The host owns the tooltip chrome so plugins can expose
    /// hints without an interactive control; the icon carries meaning and
    /// the text carries the value, matching the app's own status bars.
    pub fn render_native_plugin_readout_control(
        &self,
        control: &plugin_host::NativePluginDeclarativeUiControl,
    ) -> AnyElement {
        let muted = rgb(self.tokens.ui.text_muted);
        let row = div()
            .id(gpui::ElementId::Name(
                format!(
                    "native-plugin-readout-{}",
                    control.id.as_deref().unwrap_or("readout")
                )
                .into(),
            ))
            .flex()
            .items_center()
            .gap(px(4.0))
            .when_some(
                control.icon.as_deref().map(LucideIcon::from_plugin_name),
                |row, icon| row.child(Self::render_lucide_icon(icon, 13.0, muted)),
            )
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .text_color(rgb(self.tokens.ui.text))
                    .child(native_plugin_control_text(control)),
            );
        match control.tooltip.as_deref() {
            Some(hint) => {
                let tokens = self.tokens;
                let hint = hint.to_string();
                row.tooltip(move |_window, cx| {
                    oxideterm_gpui_ui::tooltip::tooltip_view(tokens, hint.clone(), None, cx)
                })
                .into_any_element()
            }
            None => row.into_any_element(),
        }
    }

    pub fn render_native_plugin_status_badge(
        &self,
        control: &plugin_host::NativePluginDeclarativeUiControl,
    ) -> AnyElement {
        let mut options = oxideterm_gpui_ui::StatusPillOptions::new(native_plugin_ui_status_tone(
            control.tone.as_deref(),
        ));
        if control.size.as_deref() == Some("small") {
            options = options.compact();
        }
        if control.strong {
            options = options.strong();
        }
        oxideterm_gpui_ui::status_pill(
            &self.tokens,
            native_plugin_control_label(control, ""),
            options,
        )
        .into_any_element()
    }

    pub fn render_native_plugin_progress_control(
        &self,
        control: &plugin_host::NativePluginDeclarativeUiControl,
    ) -> AnyElement {
        let raw_value = control
            .value
            .as_ref()
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0) as f32;
        let progress = if raw_value <= 1.0 {
            raw_value * 100.0
        } else {
            raw_value
        };
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.one))
            .when_some(
                self.render_native_plugin_control_label(control),
                |view, label| view.child(label),
            )
            .child(oxideterm_gpui_ui::progress::progress(
                &self.tokens,
                Some(progress),
                control.indeterminate,
            ))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_native_plugin_table_control(
        &self,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        key: Option<u64>,
        state: ListState,
        rows: Arc<Vec<serde_json::Value>>,
        selected: serde_json::Value,
        focus: Option<FocusHandle>,
        callbacks: PluginRowCallbacks,
    ) -> AnyElement {
        let owner = callbacks.on_select;
        let on_activate = callbacks.on_activate;
        let on_context_menu = callbacks.on_context_menu;
        let row_count = rows.len();
        let metrics = oxideterm_gpui_ui::TauriTableMetrics::from_tokens(&self.tokens);
        let spec =
            TauriVirtualListSpec::new(px(metrics.row_min_height), NATIVE_PLUGIN_UI_LIST_OVERSCAN);
        let body_height = if row_count == 0 {
            (metrics.row_min_height * 3.0).max(96.0)
        } else {
            native_plugin_data_body_height(control, row_count, metrics.row_min_height)
        };
        let height = body_height + metrics.header_min_height;
        let columns = Arc::new(native_plugin_table_columns(control));
        let colors = native_plugin_table_colors(&self.tokens);
        let tokens = self.tokens;
        let keyboard_owner = owner.clone();
        let keyboard_activate = on_activate.clone();
        let selectable = control.selectable && !control.disabled && !control.loading;
        let row_key = control.row_key.clone();
        let keyboard_rows = rows.clone();
        let keyboard_row_key = row_key.clone();
        let keyboard_selected = selected.clone();
        let keyboard_list = state.clone();
        let row_focus = focus.clone();
        let mut header = oxideterm_gpui_ui::tauri_table_header(&self.tokens, colors, metrics);
        if columns.is_empty() {
            header = header.child(
                div()
                    .flex_1()
                    .child(native_plugin_control_label(control, "")),
            );
        } else {
            for column in columns.iter() {
                let mut cell = div().min_w_0().truncate().child(column.label.clone());
                cell = if let Some(width) = column.fixed_width {
                    cell.w(px(width)).flex_none()
                } else {
                    cell.flex_1().min_w(px(column.min_width))
                };
                cell = match column.align {
                    NativePluginColumnAlign::Right => cell.text_right(),
                    NativePluginColumnAlign::Center => cell.text_center(),
                    NativePluginColumnAlign::Left => cell,
                };
                header = header.child(cell);
            }
        }
        let body: AnyElement = if row_count == 0 {
            div()
                .flex_1()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .px_3()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .text_color(rgb(self.tokens.ui.text_muted))
                .child(control.placeholder.clone().unwrap_or_else(|| "—".into()))
                .into_any_element()
        } else {
            tauri_virtual_list(state, spec, move |index, _window, _cx| {
                let row = rows.get(index).cloned().unwrap_or(serde_json::Value::Null);
                let identity = row_key
                    .as_ref()
                    .and_then(|key| row.get(key))
                    .cloned()
                    .unwrap_or_default();
                let element = native_plugin_table_row_element(
                    row,
                    columns.clone(),
                    tokens,
                    colors,
                    metrics,
                    identity == selected && !identity.is_null(),
                );
                if let Some(key) = key.filter(|_| selectable || on_context_menu.is_some()) {
                    let owner = owner.clone();
                    let activate = on_activate.clone();
                    let context_menu = on_context_menu.clone();
                    let focus = row_focus.clone();
                    let menu_identity = identity.clone();
                    div()
                        .id(("plugin-table-row", index))
                        .when(selectable, |row| row.cursor_pointer())
                        .child(element)
                        .when(selectable, |row| {
                            row.on_mouse_down(MouseButton::Left, move |event, window, cx| {
                                if let Some(focus) = &focus {
                                    window.focus(focus, cx);
                                }
                                owner(key, identity.clone(), cx);
                                if event.click_count >= 2 {
                                    activate(identity.clone(), cx);
                                }
                                cx.stop_propagation();
                            })
                        })
                        .when_some(context_menu, |row, menu| {
                            row.on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                                menu(menu_identity.clone(), event.position, cx);
                                cx.stop_propagation();
                            })
                        })
                        .into_any_element()
                } else {
                    element
                }
            })
            .into_any_element()
        };
        div()
            .when_some(focus, |table, focus| table.track_focus(&focus))
            .when_some(key.filter(|_| selectable), |table, key| {
                table.on_key_down(move |event: &KeyDownEvent, _, cx| {
                    let current = keyboard_rows.iter().position(|row| {
                        keyboard_row_key.as_ref().and_then(|field| row.get(field))
                            == Some(&keyboard_selected)
                    });
                    if event.keystroke.key == "enter" {
                        if !keyboard_selected.is_null() {
                            keyboard_activate(keyboard_selected.clone(), cx);
                            cx.stop_propagation();
                        }
                        return;
                    }
                    let index = match event.keystroke.key.as_str() {
                        "up" => current.unwrap_or(0).saturating_sub(1),
                        "down" => current
                            .map_or(0, |index| index + 1)
                            .min(keyboard_rows.len().saturating_sub(1)),
                        "home" => 0,
                        "end" => keyboard_rows.len().saturating_sub(1),
                        _ => return,
                    };
                    if let Some(value) = keyboard_rows
                        .get(index)
                        .and_then(|row| keyboard_row_key.as_ref().and_then(|field| row.get(field)))
                    {
                        keyboard_owner(key, value.clone(), cx);
                        keyboard_list.scroll_to_reveal_item(index);
                        cx.stop_propagation();
                    }
                })
            })
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .when_some(
                self.render_native_plugin_control_label(control),
                |view, label| view.child(label),
            )
            .child(
                div()
                    .h(px(height))
                    .w_full()
                    .flex()
                    .flex_col()
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(oxideterm_gpui_ui::surface::control_border_color(
                        &self.tokens,
                    ))
                    .bg(rgb(self.tokens.ui.bg_panel))
                    .overflow_hidden()
                    .child(header)
                    .child(body),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_native_plugin_list_control(
        &self,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        key: Option<u64>,
        state: ListState,
        rows: Arc<Vec<serde_json::Value>>,
        selected: serde_json::Value,
        focus: Option<FocusHandle>,
        callbacks: PluginRowCallbacks,
    ) -> AnyElement {
        let owner = callbacks.on_select;
        let on_activate = callbacks.on_activate;
        let on_context_menu = callbacks.on_context_menu;
        let row_count = rows.len();
        let has_subtitles = rows
            .iter()
            .take(16)
            .any(|row| row.get("subtitle").is_some() || row.get("description").is_some());
        let row_height = if has_subtitles {
            self.tokens.metrics.ui_button_lg_height + self.tokens.spacing.two
        } else {
            self.tokens.metrics.ui_button_sm_height + self.tokens.spacing.one
        };
        let spec = TauriVirtualListSpec::new(px(row_height), NATIVE_PLUGIN_UI_LIST_OVERSCAN);
        let height = if row_count == 0 {
            (row_height * 3.0).max(88.0)
        } else {
            native_plugin_data_body_height(control, row_count, row_height)
        };
        let tokens = self.tokens;
        let selectable = control.selectable && !control.disabled && !control.loading;
        let row_key = control.row_key.clone();
        let keyboard_rows = rows.clone();
        let keyboard_row_key = row_key.clone();
        let keyboard_selected = selected.clone();
        let keyboard_list = state.clone();
        let keyboard_owner = owner.clone();
        let row_focus = focus.clone();
        let body: AnyElement = if row_count == 0 {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .px_3()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .text_color(rgb(self.tokens.ui.text_muted))
                .child(control.placeholder.clone().unwrap_or_else(|| "—".into()))
                .into_any_element()
        } else {
            tauri_virtual_list(state, spec, move |index, _window, _cx| {
                let row = rows.get(index).cloned().unwrap_or(serde_json::Value::Null);
                let identity = row_key
                    .as_ref()
                    .and_then(|key| row.get(key))
                    .cloned()
                    .unwrap_or_default();
                let is_selected = selectable && identity == selected && !identity.is_null();
                let element = native_plugin_list_row_element(row, tokens, is_selected);
                if let Some(key) = key.filter(|_| selectable || on_context_menu.is_some()) {
                    let owner = owner.clone();
                    let activate = on_activate.clone();
                    let context_menu = on_context_menu.clone();
                    let focus = row_focus.clone();
                    let menu_identity = identity.clone();
                    div()
                        .id(("plugin-list-row", index))
                        .when(selectable, |row| row.cursor_pointer())
                        .child(element)
                        .when(selectable, |row| {
                            row.on_mouse_down(MouseButton::Left, move |event, window, cx| {
                                if let Some(focus) = &focus {
                                    window.focus(focus, cx);
                                }
                                owner(key, identity.clone(), cx);
                                if event.click_count >= 2 {
                                    activate(identity.clone(), cx);
                                }
                                cx.stop_propagation();
                            })
                        })
                        .when_some(context_menu, |row, menu| {
                            row.on_mouse_down(MouseButton::Right, move |event, _window, cx| {
                                menu(menu_identity.clone(), event.position, cx);
                                cx.stop_propagation();
                            })
                        })
                        .into_any_element()
                } else {
                    element
                }
            })
            .into_any_element()
        };
        div()
            .when_some(focus, |list, focus| list.track_focus(&focus))
            .when_some(key.filter(|_| selectable), |list, key| {
                list.on_key_down(move |event: &KeyDownEvent, _, cx| {
                    let current = keyboard_rows.iter().position(|row| {
                        keyboard_row_key.as_ref().and_then(|field| row.get(field))
                            == Some(&keyboard_selected)
                    });
                    let index = match event.keystroke.key.as_str() {
                        "up" => current.unwrap_or(0).saturating_sub(1),
                        "down" => current
                            .map_or(0, |index| index + 1)
                            .min(keyboard_rows.len().saturating_sub(1)),
                        "home" => 0,
                        "end" => keyboard_rows.len().saturating_sub(1),
                        _ => return,
                    };
                    if let Some(value) = keyboard_rows
                        .get(index)
                        .and_then(|row| keyboard_row_key.as_ref().and_then(|field| row.get(field)))
                    {
                        keyboard_owner(key, value.clone(), cx);
                        keyboard_list.scroll_to_reveal_item(index);
                        cx.stop_propagation();
                    }
                })
            })
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .when_some(
                self.render_native_plugin_control_label(control),
                |view, label| view.child(label),
            )
            .child(
                div()
                    .h(px(height))
                    .w_full()
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(oxideterm_gpui_ui::surface::control_border_color(
                        &self.tokens,
                    ))
                    .bg(rgb(self.tokens.ui.bg_panel))
                    .overflow_hidden()
                    .child(body),
            )
            .into_any_element()
    }

    pub fn render_native_plugin_tree_control(
        &self,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        expanded: &std::collections::HashSet<String>,
        selected_id: Option<&str>,
        on_select: Rc<dyn Fn(String, &mut App)>,
        on_toggle: Rc<dyn Fn(String, &mut App)>,
    ) -> AnyElement {
        let mut flat = Vec::new();
        if let Some(nodes) = control.nodes.as_deref() {
            let mut ancestor_continues = Vec::new();
            flatten_tree_nodes(nodes, expanded, 0, &mut ancestor_continues, &mut flat);
        }
        let row_height = self.tokens.metrics.ui_button_sm_height + self.tokens.spacing.one;
        let height = if let Some(explicit) = control.height {
            (explicit as f32).clamp(80.0, 1600.0)
        } else if flat.is_empty() {
            96.0
        } else {
            native_plugin_data_body_height(control, flat.len(), row_height)
        };
        let theme = self.tokens.ui;
        let guide_metrics = oxideterm_gpui_ui::tree::TreeGuideMetrics::session_tree();
        let body: AnyElement = if flat.is_empty() {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .px_3()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .text_color(rgb(theme.text_muted))
                .child(control.placeholder.clone().unwrap_or_else(|| "—".into()))
                .into_any_element()
        } else {
            let mut list = div()
                .id(ElementId::Name(
                    format!(
                        "native-plugin-tree-{}",
                        control.id.as_deref().unwrap_or("tree")
                    )
                    .into(),
                ))
                .size_full()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .p_1()
                .gap(px(1.0));
            for (index, item) in flat.into_iter().enumerate() {
                let is_selected = selected_id == Some(item.id.as_str());
                let node_id_select = item.id.clone();
                let node_id_toggle = item.id.clone();
                let on_select = on_select.clone();
                let on_toggle = on_toggle.clone();
                let chevron: AnyElement = if item.expandable {
                    let icon = if item.is_expanded {
                        LucideIcon::ChevronDown
                    } else {
                        LucideIcon::ChevronRight
                    };
                    div()
                        .id(("plugin-tree-toggle", index))
                        .w(px(16.0))
                        .h(px(16.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(self.tokens.radii.sm))
                        .cursor_pointer()
                        .hover(|style| style.bg(rgb(theme.bg_hover)))
                        .child(Self::render_lucide_icon(icon, 12.0, rgb(theme.text_muted)))
                        .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                            on_toggle(node_id_toggle.clone(), cx);
                            cx.stop_propagation();
                        })
                        .into_any_element()
                } else {
                    div().w(px(16.0)).h(px(16.0)).into_any_element()
                };
                let row = div()
                    .id(("plugin-tree-node", index))
                    .w_full()
                    .h(px(row_height))
                    .px_2()
                    .rounded(px(self.tokens.radii.sm))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .bg(if is_selected {
                        rgb(theme.bg_active)
                    } else {
                        rgba(0x00000000)
                    })
                    .hover(|style| {
                        style.bg(rgb(if is_selected {
                            theme.bg_active
                        } else {
                            theme.bg_hover
                        }))
                    })
                    .child(chevron)
                    .when_some(
                        item.icon.as_deref().map(LucideIcon::from_plugin_name),
                        |row, icon| {
                            row.child(Self::render_lucide_icon(
                                icon,
                                13.0,
                                rgb(if is_selected {
                                    theme.accent
                                } else {
                                    theme.text_muted
                                }),
                            ))
                        },
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .text_color(rgb(if is_selected {
                                theme.text_heading
                            } else {
                                theme.text
                            }))
                            .child(item.label),
                    )
                    .when_some(item.badge, |row, badge| {
                        row.child(
                            div()
                                .flex_none()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_muted))
                                .font_features(
                                    oxideterm_gpui_ui::typography::tabular_nums_features(),
                                )
                                .child(badge),
                        )
                    })
                    .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                        on_select(node_id_select.clone(), cx);
                        cx.stop_propagation();
                    });
                let guided = oxideterm_gpui_ui::tree::tree_guide_child(
                    &self.tokens,
                    guide_metrics,
                    item.depth,
                    &item.ancestor_continues,
                    item.line_stops_here,
                    row,
                );
                list = list.child(guided);
            }
            list.into_any_element()
        };
        if control.size.as_deref() == Some("fill") {
            return div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                .when_some(
                    self.render_native_plugin_control_label(control),
                    |view, label| view.child(div().px_2().pt_2().pb_1().child(label)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_hidden()
                        .child(body),
                )
                .into_any_element();
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .when_some(
                self.render_native_plugin_control_label(control),
                |view, label| view.child(label),
            )
            .child(
                div()
                    .h(px(height))
                    .w_full()
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(oxideterm_gpui_ui::surface::control_border_color(
                        &self.tokens,
                    ))
                    .bg(rgb(theme.bg_panel))
                    .overflow_hidden()
                    .child(body),
            )
            .into_any_element()
    }

    pub fn render_native_plugin_empty_state_control(
        &self,
        control: &plugin_host::NativePluginDeclarativeUiControl,
    ) -> AnyElement {
        oxideterm_gpui_ui::empty_state(
            &self.tokens,
            Self::render_lucide_icon(
                LucideIcon::from_plugin_name(control.icon.as_deref().unwrap_or("inbox")),
                self.tokens.metrics.activity_icon_glyph_size,
                rgb(self.tokens.ui.accent),
            ),
            native_plugin_control_label(control, ""),
            control.description.clone(),
            None,
        )
        .min_h(px(self.tokens.metrics.ui_button_lg_height * 2.0))
        .into_any_element()
    }

    pub fn render_native_plugin_key_value_control(
        &self,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        in_horizontal: bool,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let value = div()
            .flex_none()
            .max_w(px(if in_horizontal { 180.0 } else { 260.0 }))
            .truncate()
            .font_features(oxideterm_gpui_ui::typography::tabular_nums_features())
            .text_color(rgb(theme.text))
            .child(native_plugin_control_value_label(control));
        if in_horizontal {
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(5.0))
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .child(
                    div()
                        .text_color(rgb(theme.text_muted))
                        .child(native_plugin_control_label(control, "")),
                )
                .child(value)
                .into_any_element()
        } else {
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.0))
                .text_size(px(self.tokens.metrics.ui_text_sm))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(theme.text_muted))
                        .child(native_plugin_control_label(control, "")),
                )
                .child(value)
                .into_any_element()
        }
    }

    pub fn render_native_plugin_control_label(
        &self,
        control: &plugin_host::NativePluginDeclarativeUiControl,
    ) -> Option<AnyElement> {
        let label = control.label.clone()?;
        Some(
            div()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .text_color(rgb(self.tokens.ui.text_muted))
                .child(label)
                .into_any_element(),
        )
    }
}

pub(super) fn native_plugin_layout_gap(tokens: &ThemeTokens, gap: Option<&str>) -> f32 {
    match gap {
        Some("none") => 0.0,
        Some("compact") => tokens.spacing.one,
        Some("spacious") => tokens.spacing.three * 2.0,
        _ => tokens.spacing.three,
    }
}

fn native_plugin_card_surface_options(
    control: &plugin_host::NativePluginDeclarativeUiControl,
) -> oxideterm_gpui_ui::SurfaceOptions {
    let kind = match control.variant.as_deref() {
        Some("inset") => oxideterm_gpui_ui::SurfaceKind::InsetGroup,
        Some("inspector") => oxideterm_gpui_ui::SurfaceKind::Inspector,
        _ => oxideterm_gpui_ui::SurfaceKind::Panel,
    };
    oxideterm_gpui_ui::SurfaceOptions::new(kind)
}

fn native_plugin_ui_state_tone(tone: Option<&str>) -> oxideterm_gpui_ui::UiStateTone {
    match tone {
        Some("success") => oxideterm_gpui_ui::UiStateTone::Success,
        Some("warning") => oxideterm_gpui_ui::UiStateTone::Warning,
        Some("error") => oxideterm_gpui_ui::UiStateTone::Error,
        Some("neutral") => oxideterm_gpui_ui::UiStateTone::Muted,
        _ => oxideterm_gpui_ui::UiStateTone::Accent,
    }
}

fn native_plugin_ui_status_tone(tone: Option<&str>) -> oxideterm_gpui_ui::StatusTone {
    match tone {
        Some("accent") => oxideterm_gpui_ui::StatusTone::Accent,
        Some("success") => oxideterm_gpui_ui::StatusTone::Success,
        Some("warning") => oxideterm_gpui_ui::StatusTone::Warning,
        Some("error") => oxideterm_gpui_ui::StatusTone::Error,
        Some("info") => oxideterm_gpui_ui::StatusTone::Info,
        _ => oxideterm_gpui_ui::StatusTone::Neutral,
    }
}

pub(super) fn native_plugin_ui_tone_color(tokens: &ThemeTokens, tone: Option<&str>) -> u32 {
    match tone {
        Some("success") => tokens.ui.success,
        Some("warning") => tokens.ui.warning,
        Some("error") => tokens.ui.error,
        Some("info") => tokens.ui.info,
        Some("neutral") => tokens.ui.text_muted,
        _ => tokens.ui.accent,
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum NativePluginColumnAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug)]
struct NativePluginTableColumnSpec {
    key: String,
    label: String,
    style: String,
    fixed_width: Option<f32>,
    min_width: f32,
    align: NativePluginColumnAlign,
}

struct FlatTreeNode {
    id: String,
    label: String,
    icon: Option<String>,
    badge: Option<String>,
    depth: usize,
    expandable: bool,
    is_expanded: bool,
    ancestor_continues: Vec<bool>,
    line_stops_here: bool,
}

fn flatten_tree_nodes(
    nodes: &[serde_json::Value],
    expanded: &std::collections::HashSet<String>,
    depth: usize,
    ancestor_continues: &mut Vec<bool>,
    out: &mut Vec<FlatTreeNode>,
) {
    let total = nodes.len();
    for (index, node) in nodes.iter().enumerate() {
        let is_last = index + 1 == total;
        let id = node
            .get("id")
            .map(native_plugin_ui_value_label)
            .unwrap_or_else(|| format!("node-{depth}-{index}"));
        let label = node
            .get("label")
            .or_else(|| node.get("title"))
            .map(native_plugin_ui_value_label)
            .unwrap_or_else(|| id.clone());
        let icon = node
            .get("icon")
            .and_then(serde_json::Value::as_str)
            .map(ToOwned::to_owned);
        let badge = node
            .get("badge")
            .or_else(|| node.get("count"))
            .filter(|value| !value.is_null())
            .map(native_plugin_ui_value_label);
        let children = node
            .get("children")
            .and_then(serde_json::Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let expandable = !children.is_empty()
            || node
                .get("expandable")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
        let is_expanded = expandable && expanded.contains(&id);
        out.push(FlatTreeNode {
            id,
            label,
            icon,
            badge,
            depth,
            expandable,
            is_expanded,
            ancestor_continues: ancestor_continues.clone(),
            line_stops_here: is_last,
        });
        if is_expanded && !children.is_empty() {
            ancestor_continues.push(!is_last);
            flatten_tree_nodes(children, expanded, depth + 1, ancestor_continues, out);
            ancestor_continues.pop();
        }
    }
}

fn native_plugin_data_body_height(
    control: &plugin_host::NativePluginDeclarativeUiControl,
    row_count: usize,
    row_height: f32,
) -> f32 {
    if let Some(explicit) = control.height {
        return (explicit as f32).clamp(80.0, 1600.0);
    }
    let max_rows = match control.size.as_deref() {
        Some("small" | "compact") => 6,
        Some("large") => 24,
        Some("fill") => 32,
        _ => NATIVE_PLUGIN_UI_MAX_VISIBLE_ROWS,
    };
    let visible_rows = row_count.clamp(1, max_rows);
    visible_rows as f32 * row_height
}

fn native_plugin_list_row_element(
    value: serde_json::Value,
    tokens: ThemeTokens,
    selected: bool,
) -> AnyElement {
    let leading = value
        .get("icon")
        .and_then(serde_json::Value::as_str)
        .map(LucideIcon::from_plugin_name)
        .map(|icon| {
            ControlStyle::render_lucide_icon(
                icon,
                14.0,
                rgb(if selected {
                    tokens.ui.accent
                } else {
                    tokens.ui.text_muted
                }),
            )
        });
    let title_text = value
        .get("label")
        .or_else(|| value.get("title"))
        .map(native_plugin_ui_value_label)
        .unwrap_or_else(|| native_plugin_ui_value_label(&value));
    let subtitle = value
        .get("subtitle")
        .or_else(|| value.get("description"))
        .filter(|item| !item.is_null())
        .map(|item| {
            div()
                .min_w_0()
                .truncate()
                .text_size(px(tokens.metrics.ui_text_xs))
                .text_color(rgb(tokens.ui.text_muted))
                .child(native_plugin_ui_value_label(item))
                .into_any_element()
        });
    let mut badges = Vec::new();
    if let Some(badge) = value.get("badge").filter(|item| !item.is_null()) {
        let tone = value.get("tone").and_then(serde_json::Value::as_str);
        badges.push(
            oxideterm_gpui_ui::status_pill(
                &tokens,
                native_plugin_ui_value_label(badge),
                oxideterm_gpui_ui::StatusPillOptions::new(native_plugin_ui_status_tone(tone))
                    .compact(),
            )
            .into_any_element(),
        );
    }
    oxideterm_gpui_ui::entity_list_row(
        &tokens,
        oxideterm_gpui_ui::EntityListRowOptions::new()
            .compact()
            .active(selected),
        leading,
        div()
            .min_w_0()
            .truncate()
            .text_size(px(tokens.metrics.ui_text_sm))
            .text_color(rgb(tokens.ui.text))
            .child(title_text)
            .into_any_element(),
        subtitle,
        badges,
        Vec::new(),
    )
    .into_any_element()
}

fn native_plugin_table_row_element(
    value: serde_json::Value,
    columns: Arc<Vec<NativePluginTableColumnSpec>>,
    tokens: ThemeTokens,
    colors: oxideterm_gpui_ui::TauriTableColors,
    metrics: oxideterm_gpui_ui::TauriTableMetrics,
    selected: bool,
) -> AnyElement {
    let mut row = oxideterm_gpui_ui::tauri_table_row(colors, metrics, selected);
    if columns.is_empty() {
        return row
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_size(px(tokens.metrics.ui_text_sm))
                    .text_color(rgb(tokens.ui.text))
                    .child(native_plugin_ui_value_label(&value)),
            )
            .into_any_element();
    }
    for (index, column) in columns.iter().enumerate() {
        let label = value
            .get(&column.key)
            .map(native_plugin_ui_value_label)
            .unwrap_or_default();
        let cell_style = match column.style.as_str() {
            "mono" => oxideterm_gpui_ui::TauriTableCellStyle::MetaMono,
            "primary" => oxideterm_gpui_ui::TauriTableCellStyle::Primary,
            "meta" | "narrow" | "badge" => oxideterm_gpui_ui::TauriTableCellStyle::Meta,
            _ if index == 0 => oxideterm_gpui_ui::TauriTableCellStyle::Primary,
            _ => oxideterm_gpui_ui::TauriTableCellStyle::Meta,
        };
        let mut cell = oxideterm_gpui_ui::tauri_table_cell(
            &tokens,
            &oxideterm_gpui_ui::TauriTableCellOptions {
                width: column
                    .fixed_width
                    .unwrap_or(NATIVE_PLUGIN_UI_TABLE_COLUMN_WIDTH),
                min_width: column.min_width,
                flexible: column.fixed_width.is_none(),
                padding_left: 0.0,
                primary_text_size: tokens.metrics.ui_text_sm,
                meta_text_size: tokens.metrics.ui_text_xs,
                mono_font: Some(SharedString::from(tokens.metrics.markdown_code_font_family)),
            },
            cell_style,
            label,
        )
        .font_features(oxideterm_gpui_ui::typography::tabular_nums_features());
        cell = match column.align {
            NativePluginColumnAlign::Right => cell.text_right(),
            NativePluginColumnAlign::Center => cell.text_center(),
            NativePluginColumnAlign::Left => cell,
        };
        row = row.child(cell);
    }
    row.into_any_element()
}

fn native_plugin_table_columns(
    control: &plugin_host::NativePluginDeclarativeUiControl,
) -> Vec<NativePluginTableColumnSpec> {
    if let Some(columns) = &control.column_defs {
        return columns
            .iter()
            .map(|column| {
                let style = column.style.clone().unwrap_or_else(|| "meta".to_string());
                let fixed_width = column
                    .width
                    .map(|width| (width as f32).clamp(36.0, 800.0))
                    .or_else(|| match style.as_str() {
                        "narrow" => Some(68.0),
                        "badge" => Some(84.0),
                        _ => None,
                    });
                let min_width = match style.as_str() {
                    "primary" => 120.0,
                    "narrow" => 44.0,
                    "badge" => 64.0,
                    _ => NATIVE_PLUGIN_UI_TABLE_COLUMN_MIN_WIDTH,
                };
                let align = match column.align.as_deref() {
                    Some("right") => NativePluginColumnAlign::Right,
                    Some("center") => NativePluginColumnAlign::Center,
                    _ => NativePluginColumnAlign::Left,
                };
                NativePluginTableColumnSpec {
                    key: column.key.clone(),
                    label: column.label.clone(),
                    style,
                    fixed_width,
                    min_width,
                    align,
                }
            })
            .collect();
    }
    control
        .columns
        .clone()
        .unwrap_or_default()
        .into_iter()
        .map(|column| NativePluginTableColumnSpec {
            key: column.clone(),
            label: column,
            style: "meta".to_string(),
            fixed_width: None,
            min_width: NATIVE_PLUGIN_UI_TABLE_COLUMN_MIN_WIDTH,
            align: NativePluginColumnAlign::Left,
        })
        .collect()
}

fn native_plugin_table_colors(tokens: &ThemeTokens) -> oxideterm_gpui_ui::TauriTableColors {
    oxideterm_gpui_ui::TauriTableColors {
        header_border: oxideterm_gpui_ui::surface::control_border_color(tokens),
        header_bg: rgb(tokens.ui.bg_sunken),
        row_border: rgba((tokens.ui.border << 8) | 0x4d),
        row_hover_bg: rgb(tokens.ui.bg_hover),
        row_selected_bg: rgb(tokens.ui.bg_active),
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LeafLayout {
    pub full_width: bool,
    pub in_horizontal: bool,
}

pub struct SchemaLayout<'a> {
    pub tokens: ThemeTokens,
    pub leaf: &'a mut dyn FnMut(
        &str,
        &plugin_host::NativePluginDeclarativeUiControl,
        LeafLayout,
    ) -> AnyElement,
}
impl SchemaLayout<'_> {
    pub fn render(
        &mut self,
        surface_kind: &str,
        schema: &plugin_host::NativePluginDeclarativeUiSchema,
    ) -> Div {
        let workbench = schema.kind == "workbench";
        let mut body = if workbench {
            div()
                .flex_1()
                .size_full()
                .min_w_0()
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_hidden()
        } else {
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(self.tokens.spacing.three))
        };
        if !workbench
            && let Some(title) = &schema.title
            && surface_kind != "tab"
        {
            let mut options = oxideterm_gpui_ui::SectionHeaderOptions::new();
            if let Some(description) = &schema.description {
                options = options.description(description.clone());
            }
            body = body.child(oxideterm_gpui_ui::section_header(
                &self.tokens,
                title.clone(),
                options,
                None,
                None,
            ));
        }
        if !schema.controls.is_empty() {
            if workbench {
                for control in &schema.controls {
                    body = body.child(
                        self.render_native_plugin_declarative_control("root", control, false),
                    );
                }
            } else {
                body = body.child(
                    self.render_native_plugin_declarative_controls("root", &schema.controls),
                );
            }
        }
        for section in &schema.sections {
            body = body.child(self.render_native_plugin_declarative_section(section));
        }
        body
    }

    pub fn render_control(
        &mut self,
        section_id: &str,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        in_horizontal: bool,
    ) -> AnyElement {
        self.render_native_plugin_declarative_control(section_id, control, in_horizontal)
    }

    pub fn render_controls(
        &mut self,
        section_id: &str,
        controls: &[plugin_host::NativePluginDeclarativeUiControl],
    ) -> AnyElement {
        self.render_native_plugin_declarative_controls(section_id, controls)
    }

    fn render_native_plugin_declarative_section(
        &mut self,
        section: &plugin_host::NativePluginDeclarativeUiSection,
    ) -> AnyElement {
        let mut section_el = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.two));
        if let Some(title) = &section.title {
            let mut options = oxideterm_gpui_ui::SectionHeaderOptions::new().compact();
            if let Some(description) = &section.description {
                options = options.description(description.clone());
            }
            section_el = section_el.child(oxideterm_gpui_ui::section_header(
                &self.tokens,
                title.clone(),
                options,
                None,
                None,
            ));
        }
        section_el
            .child(self.render_native_plugin_declarative_controls(&section.id, &section.controls))
            .into_any_element()
    }

    fn render_native_plugin_declarative_controls(
        &mut self,
        section_id: &str,
        controls: &[plugin_host::NativePluginDeclarativeUiControl],
    ) -> AnyElement {
        let mut group = div().w_full().min_w_0().flex().flex_col().gap(px(8.0));
        for control in controls {
            group = group
                .child(self.render_native_plugin_declarative_control(section_id, control, false));
        }
        group.into_any_element()
    }

    fn render_native_plugin_declarative_control(
        &mut self,
        section_id: &str,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        in_horizontal: bool,
    ) -> AnyElement {
        let is_static_layout = matches!(
            control.kind.as_str(),
            "stack" | "row" | "columns" | "grid" | "actionRow" | "card" | "toolbar"
        ) || (control.kind == "split" && !control.resizable);
        if !is_static_layout {
            let leaf = (self.leaf)(
                section_id,
                control,
                LeafLayout {
                    full_width: false,
                    in_horizontal,
                },
            );
            return apply_control_layout_constraints(leaf, control);
        }
        let gap = native_plugin_layout_gap(&self.tokens, control.gap.as_deref());
        let child_horizontal = matches!(control.kind.as_str(), "row" | "toolbar");
        let mut children = Vec::with_capacity(control.children.len());
        for (index, child) in control.children.iter().enumerate() {
            if control.kind == "actionRow" && index == 0 && child.kind == "button" {
                children.push((self.leaf)(
                    section_id,
                    child,
                    LeafLayout {
                        full_width: true,
                        in_horizontal: true,
                    },
                ));
                continue;
            }
            children.push(self.render_native_plugin_declarative_control(
                section_id,
                child,
                child_horizontal,
            ));
        }
        let has_labeled_form_child = control.kind == "row"
            && control.children.iter().any(|child| {
                child.label.is_some()
                    && matches!(
                        child.kind.as_str(),
                        "text" | "password" | "number" | "select" | "searchBar" | "search-bar"
                    )
            });
        let header_in_card = control.kind == "card" && control.label.is_some();
        let layout = match control.kind.as_str() {
            "columns" => div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_wrap()
                .items_start()
                .gap(px(gap))
                .children(
                    children
                        .into_iter()
                        .map(|child| div().min_w_0().flex_1().flex_basis(px(340.0)).child(child)),
                )
                .into_any_element(),
            "grid" => {
                let min_col = control
                    .min_col_width
                    .map(|w| (w as f32).clamp(120.0, 640.0))
                    .unwrap_or(220.0);
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_stretch()
                    .gap(px(gap))
                    .children(children.into_iter().enumerate().map(|(idx, child)| {
                        let span = control
                            .children
                            .get(idx)
                            .and_then(|c| c.col_span)
                            .unwrap_or(1)
                            .clamp(1, 4) as f32;
                        let basis = min_col * span + gap * (span - 1.0);
                        let mut cell = div().min_w_0().flex_basis(px(basis)).child(child);
                        cell.style().flex_grow = Some(span);
                        cell
                    }))
                    .into_any_element()
            }
            "split" => {
                let vertical = control.direction.as_deref() == Some("vertical");
                let fill = control.size.as_deref() == Some("fill");
                if vertical {
                    let container = div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(gap))
                        .children(children);
                    if fill {
                        container.flex_1().min_h_0().overflow_hidden()
                    } else {
                        container
                    }
                    .into_any_element()
                } else {
                    let mut iter = children.into_iter();
                    let first = iter.next();
                    let rest: Vec<AnyElement> = iter.collect();
                    let seam = oxideterm_gpui_ui::chrome_seam_color(&self.tokens, false);
                    let mut split = div().w_full().min_w_0().flex().flex_row().gap(px(gap));
                    split = if fill {
                        split.flex_1().min_h_0().items_stretch().overflow_hidden()
                    } else {
                        split.items_start()
                    };
                    if let Some(first) = first {
                        let first_pane = if let Some(sidebar_width) = control.sidebar_width {
                            div()
                                .w(px((sidebar_width as f32).clamp(160.0, 640.0)))
                                .flex_none()
                                .min_w_0()
                        } else if let Some(ratio) = control.ratio {
                            let fraction = (ratio as f32).clamp(0.15, 0.85);
                            div().w(relative(fraction)).flex_none().min_w(px(180.0))
                        } else {
                            div().w(px(280.0)).flex_none().min_w_0()
                        };
                        let first_pane = if fill {
                            first_pane
                                .h_full()
                                .min_h_0()
                                .flex()
                                .flex_col()
                                .overflow_hidden()
                                .when(gap <= 0.5, |pane| {
                                    pane.bg(rgb(self.tokens.ui.bg_panel))
                                        .border_r_1()
                                        .border_color(seam)
                                })
                                .child(first)
                        } else {
                            first_pane.child(first)
                        };
                        split = split.child(first_pane);
                    }
                    if !rest.is_empty() {
                        let right_pane = div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(gap))
                            .children(rest);
                        let right_pane = if fill {
                            right_pane.h_full().min_h_0().overflow_hidden()
                        } else {
                            right_pane
                        };
                        split = split.child(right_pane);
                    }
                    split.into_any_element()
                }
            }
            "actionRow" => {
                let mut children = children.into_iter();
                oxideterm_gpui_ui::action_slot_row(
                    &self.tokens,
                    oxideterm_gpui_ui::ActionSlotRowOptions::new()
                        .gap(gap)
                        .trailing_gap(gap),
                    None,
                    children.next().unwrap_or_else(|| div().into_any_element()),
                    children.collect(),
                )
                .into_any_element()
            }
            "row" => {
                let mut row = div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(gap))
                    .children(children);
                row = apply_flex_alignment(row, control, has_labeled_form_child);
                row.into_any_element()
            }
            "card" => {
                let mut card = oxideterm_gpui_ui::semantic_surface(
                    &self.tokens,
                    native_plugin_card_surface_options(control),
                )
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(gap));
                if let Some(title) = &control.label {
                    let mut options = oxideterm_gpui_ui::SectionHeaderOptions::new().compact();
                    if let Some(description) = &control.description {
                        options = options.description(description.clone());
                    }
                    card = card.child(oxideterm_gpui_ui::section_header(
                        &self.tokens,
                        title.clone(),
                        options,
                        None,
                        None,
                    ));
                }
                card.children(children).into_any_element()
            }
            "toolbar" => {
                if control.size.as_deref() == Some("compact") {
                    div()
                        .w_full()
                        .min_w_0()
                        .flex_none()
                        .px(px(10.0))
                        .py(px(6.0))
                        .border_b_1()
                        .border_color(oxideterm_gpui_ui::chrome_seam_color(&self.tokens, false))
                        .bg(rgb(self.tokens.ui.bg_panel))
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(gap))
                        .children(children)
                        .into_any_element()
                } else {
                    oxideterm_gpui_ui::semantic_surface(
                        &self.tokens,
                        oxideterm_gpui_ui::SurfaceOptions::new(
                            oxideterm_gpui_ui::SurfaceKind::InsetGroup,
                        )
                        .padding(oxideterm_gpui_ui::SurfacePadding::Compact),
                    )
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(gap))
                    .children(children)
                    .into_any_element()
                }
            }
            _ => {
                let mut stack = div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(gap))
                    .children(children);
                stack = apply_flex_alignment(stack, control, false);
                if control.size.as_deref() == Some("fill") {
                    stack.flex_1().min_h_0().overflow_hidden()
                } else {
                    stack
                }
                .into_any_element()
            }
        };
        let layout = apply_control_layout_constraints(layout, control);
        if !header_in_card && let Some(title) = &control.label {
            let mut options = oxideterm_gpui_ui::SectionHeaderOptions::new().compact();
            if let Some(description) = &control.description {
                options = options.description(description.clone());
            }
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(self.tokens.spacing.two))
                .child(oxideterm_gpui_ui::section_header(
                    &self.tokens,
                    title.clone(),
                    options,
                    None,
                    None,
                ))
                .child(layout)
                .into_any_element()
        } else {
            layout
        }
    }
}

fn apply_flex_alignment(
    mut container: Div,
    control: &plugin_host::NativePluginDeclarativeUiControl,
    default_items_end: bool,
) -> Div {
    container = match control.align.as_deref() {
        Some("start") => container.items_start(),
        Some("center") => container.items_center(),
        Some("end") => container.items_end(),
        Some("stretch") => container.items_stretch(),
        _ if control.kind == "row" => {
            if default_items_end {
                container.items_end()
            } else {
                container.items_center()
            }
        }
        _ => container,
    };
    match control.justify.as_deref() {
        Some("start") => container.justify_start(),
        Some("center") => container.justify_center(),
        Some("end") => container.justify_end(),
        Some("between") => container.justify_between(),
        Some("around") => container.justify_around(),
        _ => container,
    }
}

fn apply_control_layout_constraints(
    element: AnyElement,
    control: &plugin_host::NativePluginDeclarativeUiControl,
) -> AnyElement {
    let has_width = control.width.is_some();
    let has_max_width = control.max_width.is_some();
    let has_grow = control.flex_grow.is_some_and(|g| g.is_finite() && g >= 0.0);
    // Avoid wrapping overlays or unconstrained controls so layout flex rules stay exact.
    if (!has_width && !has_max_width && !has_grow)
        || matches!(control.kind.as_str(), "modal" | "drawer")
    {
        return element;
    }
    let mut wrapper = div().min_w_0().child(element);
    if let Some(width) = control.width.filter(|w| w.is_finite() && *w > 0.0) {
        wrapper = wrapper.w(px(width as f32)).flex_none();
    }
    if let Some(max_width) = control.max_width.filter(|w| w.is_finite() && *w > 0.0) {
        wrapper = wrapper.max_w(px(max_width as f32));
    }
    if let Some(grow) = control.flex_grow.filter(|g| g.is_finite() && *g >= 0.0) {
        wrapper.style().flex_grow = Some(grow as f32);
    }
    wrapper.into_any_element()
}
