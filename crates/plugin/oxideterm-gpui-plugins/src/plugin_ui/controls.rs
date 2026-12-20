// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use std::rc::Rc;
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
        let mut field = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.one));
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

    pub fn render_native_plugin_table_control(
        &self,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        key: Option<u64>,
        state: ListState,
        rows: Arc<Vec<serde_json::Value>>,
        selected: serde_json::Value,
        focus: Option<FocusHandle>,
        owner: Rc<dyn Fn(u64, serde_json::Value, &mut App)>,
    ) -> AnyElement {
        let row_count = rows.len();
        let metrics = oxideterm_gpui_ui::TauriTableMetrics::from_tokens(&self.tokens);
        let spec =
            TauriVirtualListSpec::new(px(metrics.row_min_height), NATIVE_PLUGIN_UI_LIST_OVERSCAN);
        let height = native_plugin_virtual_list_height(row_count, metrics.row_min_height)
            + metrics.header_min_height;
        let columns = Arc::new(native_plugin_table_columns(control));
        let colors = native_plugin_table_colors(&self.tokens);
        let tokens = self.tokens;
        let keyboard_owner = owner.clone();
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
            for (_, label, _) in columns.iter() {
                header = header.child(div().min_w_0().flex_1().truncate().child(label.clone()));
            }
        }
        div()
            .when_some(focus, |table, focus| table.track_focus(&focus))
            .when_some(key.filter(|_| selectable), |table, key| {
                table.on_key_down(move |event: &KeyDownEvent, _, cx| {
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
                    .border_color(rgb(self.tokens.ui.border))
                    .overflow_hidden()
                    .child(header)
                    .child(tauri_virtual_list(
                        state,
                        spec,
                        move |index, _window, _cx| {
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
                            if let Some(key) = key.filter(|_| selectable) {
                                let owner = owner.clone();
                                let focus = row_focus.clone();
                                div()
                                    .id(("plugin-table-row", index))
                                    .cursor_pointer()
                                    .child(element)
                                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                        if let Some(focus) = &focus {
                                            window.focus(focus, cx);
                                        }
                                        owner(key, identity.clone(), cx);
                                        cx.stop_propagation();
                                    })
                                    .into_any_element()
                            } else {
                                element
                            }
                        },
                    )),
            )
            .into_any_element()
    }

    pub fn render_native_plugin_list_control(
        &self,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        state: ListState,
        rows: Arc<Vec<serde_json::Value>>,
    ) -> AnyElement {
        let row_count = rows.len();
        let row_height = self.tokens.metrics.ui_button_sm_height + self.tokens.spacing.one;
        let spec = TauriVirtualListSpec::new(px(row_height), NATIVE_PLUGIN_UI_LIST_OVERSCAN);
        let height = native_plugin_virtual_list_height(row_count, row_height);
        let tokens = self.tokens;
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
                    .border_color(rgb(self.tokens.ui.border))
                    .overflow_hidden()
                    .child(tauri_virtual_list(
                        state,
                        spec,
                        move |index, _window, _cx| {
                            let row = rows.get(index).cloned().unwrap_or(serde_json::Value::Null);
                            native_plugin_list_row_element(row, tokens)
                        },
                    )),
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
    ) -> AnyElement {
        let theme = self.tokens.ui;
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
            .child(
                div()
                    .flex_none()
                    .max_w(px(220.0))
                    .truncate()
                    .text_color(rgb(theme.text))
                    .child(native_plugin_control_value_label(control)),
            )
            .into_any_element()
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

fn native_plugin_layout_gap(tokens: &ThemeTokens, gap: Option<&str>) -> f32 {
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

fn native_plugin_ui_tone_color(tokens: &ThemeTokens, tone: Option<&str>) -> u32 {
    match tone {
        Some("success") => tokens.ui.success,
        Some("warning") => tokens.ui.warning,
        Some("error") => tokens.ui.error,
        Some("info") => tokens.ui.info,
        Some("neutral") => tokens.ui.text_muted,
        _ => tokens.ui.accent,
    }
}

fn native_plugin_virtual_list_height(row_count: usize, row_height: f32) -> f32 {
    let visible_rows = row_count.clamp(1, NATIVE_PLUGIN_UI_MAX_VISIBLE_ROWS);
    visible_rows as f32 * row_height
}

fn native_plugin_list_row_element(value: serde_json::Value, tokens: ThemeTokens) -> AnyElement {
    oxideterm_gpui_ui::entity_list_row(
        &tokens,
        oxideterm_gpui_ui::EntityListRowOptions::new().compact(),
        None,
        div()
            .min_w_0()
            .truncate()
            .text_size(px(tokens.metrics.ui_text_sm))
            .text_color(rgb(tokens.ui.text))
            .child(native_plugin_ui_value_label(&value))
            .into_any_element(),
        None,
        Vec::new(),
        Vec::new(),
    )
    .into_any_element()
}

fn native_plugin_table_row_element(
    value: serde_json::Value,
    columns: Arc<Vec<(String, String, String)>>,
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
    for (index, (column, _, style)) in columns.iter().enumerate() {
        let label = value
            .get(column)
            .map(native_plugin_ui_value_label)
            .unwrap_or_default();
        let cell_style = match style.as_str() {
            "mono" => oxideterm_gpui_ui::TauriTableCellStyle::MetaMono,
            "meta" => oxideterm_gpui_ui::TauriTableCellStyle::Meta,
            _ if index == 0 => oxideterm_gpui_ui::TauriTableCellStyle::Primary,
            _ => oxideterm_gpui_ui::TauriTableCellStyle::Meta,
        };
        row = row.child(oxideterm_gpui_ui::tauri_table_cell(
            &tokens,
            &oxideterm_gpui_ui::TauriTableCellOptions {
                width: NATIVE_PLUGIN_UI_TABLE_COLUMN_WIDTH,
                min_width: NATIVE_PLUGIN_UI_TABLE_COLUMN_MIN_WIDTH,
                flexible: true,
                padding_left: 0.0,
                primary_text_size: tokens.metrics.ui_text_sm,
                meta_text_size: tokens.metrics.ui_text_xs,
                mono_font: Some(SharedString::from(tokens.metrics.font_family)),
            },
            cell_style,
            label,
        ));
    }
    row.into_any_element()
}

fn native_plugin_table_columns(
    control: &plugin_host::NativePluginDeclarativeUiControl,
) -> Vec<(String, String, String)> {
    if let Some(columns) = &control.column_defs {
        return columns
            .iter()
            .map(|column| {
                (
                    column.key.clone(),
                    column.label.clone(),
                    column.style.clone().unwrap_or_else(|| "meta".to_string()),
                )
            })
            .collect();
    }
    control
        .columns
        .clone()
        .unwrap_or_default()
        .into_iter()
        .map(|column| (column.clone(), column, "meta".to_string()))
        .collect()
}

fn native_plugin_table_colors(tokens: &ThemeTokens) -> oxideterm_gpui_ui::TauriTableColors {
    oxideterm_gpui_ui::TauriTableColors {
        header_border: rgb(tokens.ui.border),
        header_bg: rgb(tokens.ui.bg_sunken),
        row_border: rgba((tokens.ui.border << 8) | 0x66),
        row_hover_bg: rgb(tokens.ui.bg_hover),
        row_selected_bg: rgb(tokens.ui.bg_active),
    }
}

pub struct SchemaLayout<'a> {
    pub tokens: ThemeTokens,
    pub leaf:
        &'a mut dyn FnMut(&str, &plugin_host::NativePluginDeclarativeUiControl, bool) -> AnyElement,
}
impl SchemaLayout<'_> {
    pub fn render(
        &mut self,
        surface_kind: &str,
        schema: &plugin_host::NativePluginDeclarativeUiSchema,
    ) -> Div {
        let mut body = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.three));
        if let Some(title) = &schema.title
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
            body = body
                .child(self.render_native_plugin_declarative_controls("root", &schema.controls));
        }
        for section in &schema.sections {
            body = body.child(self.render_native_plugin_declarative_section(section));
        }
        body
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
        let mut group = div().w_full().flex().flex_col().gap(px(8.0));
        for control in controls {
            group = group.child(self.render_native_plugin_declarative_control(section_id, control));
        }
        group.into_any_element()
    }
    fn render_native_plugin_declarative_control(
        &mut self,
        section_id: &str,
        control: &plugin_host::NativePluginDeclarativeUiControl,
    ) -> AnyElement {
        if !matches!(
            control.kind.as_str(),
            "stack" | "row" | "columns" | "actionRow" | "card" | "toolbar"
        ) {
            return (self.leaf)(section_id, control, false);
        }
        let gap = native_plugin_layout_gap(&self.tokens, control.gap.as_deref());
        let mut children = Vec::with_capacity(control.children.len());
        for (index, child) in control.children.iter().enumerate() {
            if control.kind == "actionRow" && index == 0 && child.kind == "button" {
                children.push((self.leaf)(section_id, child, true));
                continue;
            }
            children.push(self.render_native_plugin_declarative_control(section_id, child));
        }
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
                        .map(|child| div().min_w_0().flex_1().flex_basis(px(360.0)).child(child)),
                )
                .into_any_element(),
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
            "row" => div()
                .w_full()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(gap))
                .children(children)
                .into_any_element(),
            "card" => oxideterm_gpui_ui::semantic_surface(
                &self.tokens,
                native_plugin_card_surface_options(control),
            )
            .w_full()
            .flex()
            .flex_col()
            .gap(px(gap))
            .children(children)
            .into_any_element(),
            "toolbar" => oxideterm_gpui_ui::semantic_surface(
                &self.tokens,
                oxideterm_gpui_ui::SurfaceOptions::new(oxideterm_gpui_ui::SurfaceKind::InsetGroup)
                    .padding(oxideterm_gpui_ui::SurfacePadding::Compact),
            )
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(gap))
            .children(children)
            .into_any_element(),
            _ => div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(gap))
                .children(children)
                .into_any_element(),
        };
        if let Some(title) = &control.label {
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
