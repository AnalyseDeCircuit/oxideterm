// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::plugin_entity::PluginWorkspaceEntity;

use oxideterm_gpui_ui::{
    IconButtonOptions,
    select::{SelectAnchorId, select_anchor_probe},
    text_input::TextInputAnchorId,
};
use std::{cell::Cell, rc::Rc};

pub type ButtonListener = Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;

pub trait ControlHost {
    fn dispatch(
        &self,
        context: NativePluginUiControlContext,
        event: &str,
        value: serde_json::Value,
        cx: &mut App,
    );
    fn blur(&self, cx: &mut App);
    fn focus_editor(&self, cx: &mut App);
    fn refresh(&self, cx: &mut App);
    fn input(
        &self,
        key: u64,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        cx: &mut App,
    ) -> AnyElement;
    fn icon_button(
        &self,
        key: u64,
        icon: LucideIcon,
        options: IconButtonOptions,
        label: String,
        listener: ButtonListener,
        cx: &App,
    ) -> AnyElement;
    fn markdown_options(&self, cx: &App) -> Option<oxideterm_gpui_markdown::MarkdownOptions>;
}

/// Keep the view local to its window and mount point. The plugin entity owns
/// drafts and editor subscriptions across detaches; this frame owns no drafts.
#[derive(IntoElement)]
pub struct ControlSurface {
    pub plugin_entity: Entity<PluginWorkspaceEntity>,
    pub host: Rc<dyn ControlHost>,
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub mono_font: SharedString,
    pub plugin_id: String,
    pub surface_kind: &'static str,
    pub surface_id: String,
    pub schema: Arc<plugin_host::NativePluginDeclarativeUiSchema>,
}

impl RenderOnce for ControlSurface {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut id = DefaultHasher::new();
        (&self.plugin_id, self.surface_kind, &self.surface_id).hash(&mut id);
        window.with_global_id(("plugin-controls", id.finish()).into(), |key, window| {
            window.with_element_state(key, |previous: Option<Entity<ControlPanel>>, _| {
                let view = if let Some(view) = previous {
                    view.update(cx, |panel, _| panel.0 = self);
                    view
                } else {
                    cx.new(|_| ControlPanel(self))
                };
                (view.clone(), view)
            })
        })
    }
}

struct ControlPanel(ControlSurface);
impl std::ops::Deref for ControlPanel {
    type Target = ControlSurface;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl Render for ControlPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.controls(cx)
    }
}
impl ControlPanel {
    fn plugin_ui_state<'a>(&self, cx: &'a App) -> &'a NativePluginUiState {
        // IME and render adapters access the Entity-owned control state without
        // keeping a second workspace copy of secret-bearing drafts.
        self.plugin_entity.read(cx).ui_state()
    }

    fn update_plugin_ui_state<R>(
        &self,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut NativePluginUiState) -> R,
    ) -> R {
        self.plugin_entity
            .update(cx, |plugins, _cx| update(plugins.ui_state_mut()))
    }

    fn native_plugin_text_workbench(
        &self,
        plugin_id: &str,
        surface_kind: &str,
        surface_id: &str,
        section_id: &str,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        generation: u64,
        cx: &mut Context<Self>,
    ) -> Option<Entity<PluginTextWorkbench>> {
        self.plugin_entity.update(cx, |entity, cx| {
            entity.workbench(
                native_plugin_ui_control_context(
                    plugin_id,
                    surface_kind,
                    surface_id,
                    section_id,
                    control,
                ),
                control,
                generation,
                self.tokens,
                &self.i18n,
                cx,
            )
        })
    }

    fn controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let plugin_id = self.plugin_id.as_str();
        let surface_kind = self.surface_kind;
        let surface_id = self.surface_id.as_str();
        let schema = self.schema.as_ref();
        let render_generation =
            self.update_plugin_ui_state(cx, NativePluginUiState::begin_surface_render);

        let body = SchemaLayout {
            tokens: self.tokens,
            leaf: &mut |section_id, control, full_width| {
                self.render_native_plugin_declarative_control(
                    plugin_id,
                    surface_kind,
                    surface_id,
                    section_id,
                    control,
                    render_generation,
                    full_width,
                    cx,
                )
            },
        }
        .render(surface_kind, schema);

        self.update_plugin_ui_state(cx, |ui| {
            ui.finish_surface_render(plugin_id, surface_kind, surface_id, render_generation);
        });
        body.on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _event, _window, cx| {
                this.host.blur(cx);
                this.update_plugin_ui_state(cx, |ui| ui.open_select = None);
                this.host.refresh(cx);
            }),
        )
        .into_any_element()
    }

    fn render_native_plugin_declarative_control(
        &self,
        plugin_id: &str,
        surface_kind: &str,
        surface_id: &str,
        section_id: &str,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        render_generation: u64,
        full_width: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let style = ControlStyle {
            tokens: self.tokens,
        };
        let element = match control.kind.as_str() {
            "textarea" => self.render_native_plugin_text_area(
                native_plugin_ui_control_context(
                    plugin_id,
                    surface_kind,
                    surface_id,
                    section_id,
                    control,
                ),
                control,
                render_generation,
                cx,
            ),
            "textWorkbench" => self
                .native_plugin_text_workbench(
                    plugin_id,
                    surface_kind,
                    surface_id,
                    section_id,
                    control,
                    render_generation,
                    cx,
                )
                .map(|view| div().w_full().min_w_0().child(view).into_any_element())
                .unwrap_or_else(|| div().into_any_element()),
            "button" | "iconButton" | "icon-button" => self.render_native_plugin_button_control(
                plugin_id,
                surface_kind,
                surface_id,
                section_id,
                control,
                full_width,
                cx,
            ),
            "text" | "password" | "number" => {
                let context = native_plugin_ui_control_context(
                    plugin_id,
                    surface_kind,
                    surface_id,
                    section_id,
                    control,
                );
                let key = self.update_plugin_ui_state(cx, |ui| {
                    ui.sync_control(context, control, render_generation)
                });
                self.host.input(key, control, cx)
            }
            "checkbox" => self.render_native_plugin_checkbox_control(
                plugin_id,
                surface_kind,
                surface_id,
                section_id,
                control,
                render_generation,
                cx,
            ),
            "select" => self.render_native_plugin_select_control(
                plugin_id,
                surface_kind,
                surface_id,
                section_id,
                control,
                render_generation,
                cx,
            ),
            "radioGroup" | "radio-group" => self.render_native_plugin_radio_control(
                plugin_id,
                surface_kind,
                surface_id,
                section_id,
                control,
                render_generation,
                cx,
            ),
            "segmentedControl" | "segmented-control" => self
                .render_native_plugin_segmented_control(
                    plugin_id,
                    surface_kind,
                    surface_id,
                    section_id,
                    control,
                    render_generation,
                    cx,
                ),
            "slider" => self.render_native_plugin_slider_control(
                plugin_id,
                surface_kind,
                surface_id,
                section_id,
                control,
                render_generation,
                cx,
            ),
            "alert" => style.render_native_plugin_alert_control(control),
            "divider" => style.render_native_plugin_divider_control(),
            // Flexible filler for layout rows: pushes trailing controls to the
            // far edge without hardcoding host-side row arrangements.
            "spacer" => div().flex_1().min_w_0().into_any_element(),
            "readout" => style.render_native_plugin_readout_control(control),
            "markdown" => self.render_native_plugin_text_block_control(control, false, cx),
            "code" | "codeBlock" | "code-block" => {
                self.render_native_plugin_text_block_control(control, true, cx)
            }
            "statusBadge" | "status-badge" | "badge" => {
                style.render_native_plugin_status_badge(control)
            }
            "progress" => style.render_native_plugin_progress_control(control),
            "table" | "list" => {
                let context = native_plugin_ui_control_context(
                    plugin_id,
                    surface_kind,
                    surface_id,
                    section_id,
                    control,
                );

                let (key, state, rows, selected) = self.plugin_entity.update(cx, |entity, cx| {
                    entity.ui_state_mut().native_plugin_data_view(
                        context,
                        &self.schema,
                        control,
                        render_generation,
                        &self.tokens,
                        cx,
                    )
                });
                if control.kind == "table" {
                    let focus = key.and_then(|key| self.plugin_ui_state(cx).data_focus(key));
                    let owner = cx.weak_entity();
                    style.render_native_plugin_table_control(
                        control,
                        key,
                        state,
                        rows,
                        selected,
                        focus,
                        Rc::new(move |key, value, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.set_native_plugin_ui_control_value(key, value, cx)
                            });
                        }),
                    )
                } else {
                    style.render_native_plugin_list_control(control, state, rows)
                }
            }
            "emptyState" | "empty-state" => style.render_native_plugin_empty_state_control(control),
            "keyValue" | "key-value" | "keyValueRow" | "key-value-row" => {
                style.render_native_plugin_key_value_control(control)
            }
            _ => self.render_native_plugin_text_block_control(control, false, cx),
        };
        if surface_kind != "connectionForm"
            || !matches!(
                control.kind.as_str(),
                "text" | "number" | "password" | "textarea" | "checkbox" | "select"
            )
        {
            return element;
        }
        let Some(batch) = self
            .plugin_entity
            .read(cx)
            .connections
            .form
            .as_ref()
            .and_then(|f| f.batch.as_ref())
        else {
            return element;
        };
        let context = native_plugin_ui_control_context(
            plugin_id,
            surface_kind,
            surface_id,
            section_id,
            control,
        );
        let key = native_plugin_ui_control_key(&context);
        let changed = self.plugin_ui_state(cx).connection_changed(key);
        let clear = !control.disabled
            && matches!(control.kind.as_str(), "text" | "textarea")
            && batch
                .mixed
                .contains(&format!("{section_id}/{}", context.control_id))
            && !changed;
        if !changed && !clear {
            return element;
        }
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(div().flex_1().min_w_0().child(element))
            .child(
                div()
                    .cursor_pointer()
                    .text_color(rgb(self.tokens.ui.accent))
                    .child(if clear { "×" } else { "↶" })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.update_plugin_ui_state(cx, |ui| {
                                if clear {
                                    if let Some(s) = ui.controls.get_mut(&key) {
                                        s.explicit_assignment = true;
                                    }
                                } else {
                                    ui.controls.remove(&key);
                                    ui.text_areas.remove(&key);
                                    ui.clear_stale_focus();
                                }
                            });
                            this.host.refresh(cx);
                            cx.stop_propagation();
                        }),
                    ),
            )
            .into_any_element()
    }

    fn render_native_plugin_text_area(
        &self,
        context: NativePluginUiControlContext,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        generation: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = self.update_plugin_ui_state(cx, |ui| {
            ui.sync_control(context.clone(), control, generation)
        });
        let existing = self.plugin_ui_state(cx).text_area(key);
        let view = if let Some(view) = existing {
            view.update(cx, |area, cx| {
                area.update_definition(control, self.tokens, &self.i18n, cx)
            });
            view
        } else {
            let view = cx.new(|cx| PluginTextArea::new(control, self.tokens, &self.i18n, cx));
            // The editor and its subscription survive a window handoff. Keep only
            // the weak workspace bridge, never the previous window's render entity.
            let host = self.host.clone();
            let subscription = App::subscribe(cx, &view, move |_, event: &TextAreaChanged, cx| {
                host.dispatch(
                    context.clone(),
                    "input",
                    serde_json::Value::String(event.0.to_string()),
                    cx,
                );
            });
            self.update_plugin_ui_state(cx, |ui| {
                ui.retain_text_area(key, view.clone(), subscription);
            });
            view
        };
        let editor = div()
            .w_full()
            .capture_any_mouse_down(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                // The embedded editor owns IME; release any prior workspace field first.
                this.host.focus_editor(cx);
            }))
            .child(view);
        ControlStyle {
            tokens: self.tokens,
        }
        .render_native_plugin_form_field(control, editor)
    }

    fn render_native_plugin_button_control(
        &self,
        plugin_id: &str,
        surface_kind: &str,
        surface_id: &str,
        section_id: &str,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        full_width: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let actionable = plugin_host::native_plugin_declarative_control_is_actionable(control);
        let label = if control.loading {
            format!("{}…", native_plugin_control_label(control, ""))
        } else {
            native_plugin_control_label(control, "")
        };
        let context = native_plugin_ui_control_context(
            plugin_id,
            surface_kind,
            surface_id,
            section_id,
            control,
        );
        let value = control.value.clone().unwrap_or(serde_json::Value::Null);
        let icon_name = control.icon.as_deref().map(LucideIcon::from_plugin_name);
        if matches!(control.kind.as_str(), "iconButton" | "icon-button") {
            let tooltip = label;
            return self.host.icon_button(
                native_plugin_ui_control_key(&context),
                icon_name.unwrap_or(LucideIcon::Puzzle),
                oxideterm_gpui_ui::IconButtonOptions {
                    size: native_plugin_button_icon_size(&self.tokens, control.size.as_deref()),
                    disabled: !actionable,
                    loading: control.loading,
                    idle_opacity: 1.0,
                    ..oxideterm_gpui_ui::IconButtonOptions::compact(native_plugin_button_icon_size(
                        &self.tokens,
                        control.size.as_deref(),
                    ))
                },
                tooltip,
                Box::new(cx.listener(move |this, _event, _window, cx| {
                    this.host.blur(cx);
                    this.host
                        .dispatch(context.clone(), "click", value.clone(), cx);
                    cx.stop_propagation();
                })),
                cx,
            );
        }
        let icon = icon_name.map(|icon| {
            ControlStyle::render_lucide_icon(
                icon,
                self.tokens.metrics.ui_menu_icon_size,
                rgb(self.tokens.ui.text),
            )
        });
        let button = oxideterm_gpui_ui::toolbar_button(
            &self.tokens,
            label,
            icon,
            oxideterm_gpui_ui::ToolbarButtonOptions {
                button: native_plugin_button_options(control),
                has_background: true,
                loading: control.loading,
                ..oxideterm_gpui_ui::ToolbarButtonOptions::default()
            },
        )
        .when(full_width, |button| {
            button.w_full().min_w_0().justify_start().truncate()
        });

        if actionable {
            button
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, _window, cx| {
                        this.host.blur(cx);
                        // Button activation is delivered as data to the plugin
                        // runtime; plugin code never runs on the GPUI event stack.
                        this.host
                            .dispatch(context.clone(), "click", value.clone(), cx);
                        cx.stop_propagation();
                    }),
                )
                .into_any_element()
        } else {
            button.into_any_element()
        }
    }
    fn mixed_connection_field(&self, context: &NativePluginUiControlContext, cx: &App) -> bool {
        context.surface_kind == "connectionForm"
            && self
                .plugin_entity
                .read(cx)
                .connections
                .form
                .as_ref()
                .and_then(|form| form.batch.as_ref())
                .is_some_and(|batch| {
                    batch
                        .mixed
                        .contains(&format!("{}/{}", context.section_id, context.control_id))
                })
    }

    fn render_native_plugin_checkbox_control(
        &self,
        plugin_id: &str,
        surface_kind: &str,
        surface_id: &str,
        section_id: &str,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        render_generation: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let context = native_plugin_ui_control_context(
            plugin_id,
            surface_kind,
            surface_id,
            section_id,
            control,
        );
        let mixed = self.mixed_connection_field(&context, cx);
        let (key, checked) = self.update_plugin_ui_state(cx, |ui| {
            let key = ui.sync_control(context, control, render_generation);
            let checked = ui
                .value(key)
                .as_ref()
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            (key, checked)
        });
        let mixed = mixed && !self.plugin_ui_state(cx).connection_changed(key);
        let checkbox = oxideterm_gpui_ui::checkbox_with_state(
            &self.tokens,
            format!("plugin-checkbox-{key:?}"),
            native_plugin_control_label(control, ""),
            if mixed {
                oxideterm_gpui_ui::CheckboxState::Indeterminate
            } else if checked {
                oxideterm_gpui_ui::CheckboxState::Checked
            } else {
                oxideterm_gpui_ui::CheckboxState::Unchecked
            },
            oxideterm_gpui_ui::CheckboxOptions {
                focused: false,
                disabled: control.disabled,
            },
        );
        if control.disabled {
            checkbox.into_any_element()
        } else {
            checkbox
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, _window, cx| {
                        this.set_native_plugin_ui_control_value(
                            key,
                            serde_json::Value::Bool(!checked),
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                )
                .into_any_element()
        }
    }

    fn render_native_plugin_select_control(
        &self,
        plugin_id: &str,
        surface_kind: &str,
        surface_id: &str,
        section_id: &str,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        render_generation: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let context = native_plugin_ui_control_context(
            plugin_id,
            surface_kind,
            surface_id,
            section_id,
            control,
        );
        let mixed = self.mixed_connection_field(&context, cx);
        let (key, value, open) = self.update_plugin_ui_state(cx, |ui| {
            let key = ui.sync_select(context, control, render_generation, mixed);
            (key, ui.value(key), ui.open_select == Some(key))
        });
        let options = control.options.clone().unwrap_or_default();
        let selected_label = options
            .iter()
            .find(|option| Some(&option.value) == value.as_ref())
            .map(|option| option.label.clone());
        let trigger = oxideterm_gpui_ui::select::select_trigger_with_focus_visible(
            &self.tokens,
            selected_label
                .clone()
                .or_else(|| control.placeholder.clone())
                .unwrap_or_default(),
            selected_label.is_none(),
            control.disabled,
            open,
        );
        let trigger = if control.disabled {
            trigger
        } else {
            trigger.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, window, cx| {
                    this.host.blur(cx);
                    this.update_plugin_ui_state(cx, |ui| {
                        ui.toggle_select(window.window_handle().window_id(), key);
                    });
                    cx.stop_propagation();
                    this.host.refresh(cx);
                }),
            )
        };
        let panel = cx.weak_entity();
        let trigger = select_anchor_probe(
            SelectAnchorId::NativePluginControl(key),
            trigger,
            move |anchor, window, cx| {
                let window_id = window.window_handle().window_id();
                let _ = panel.update(cx, |this, cx| {
                    let changed = this.update_plugin_ui_state(cx, |ui| {
                        ui.set_select_anchor(window_id, key, anchor)
                    });
                    if changed {
                        this.host.refresh(cx);
                    }
                });
            },
        );
        ControlStyle {
            tokens: self.tokens,
        }
        .render_native_plugin_form_field(control, trigger)
    }

    fn render_native_plugin_radio_control(
        &self,
        plugin_id: &str,
        surface_kind: &str,
        surface_id: &str,
        section_id: &str,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        render_generation: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let context = native_plugin_ui_control_context(
            plugin_id,
            surface_kind,
            surface_id,
            section_id,
            control,
        );
        let (key, value) = self.update_plugin_ui_state(cx, |ui| {
            let key = ui.sync_control(context, control, render_generation);
            (key, ui.value(key).unwrap_or(serde_json::Value::Null))
        });
        let mut group = oxideterm_gpui_ui::radio_group::radio_group(&self.tokens);
        for (option_idx, option) in control
            .options
            .clone()
            .unwrap_or_default()
            .into_iter()
            .enumerate()
        {
            let selected = option.value == value;
            let option_value = option.value.clone();
            let row = div()
                .flex()
                .items_center()
                .gap(px(self.tokens.spacing.two))
                .child(oxideterm_gpui_ui::radio_group::radio_group_item_animated(
                    &self.tokens,
                    ("plugin-ui-radio", (key << 16) | option_idx as u64),
                    selected,
                    control.disabled,
                ))
                .child(option.label)
                .when(!control.disabled, |row| {
                    row.cursor_pointer().on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, _window, cx| {
                            this.set_native_plugin_ui_control_value(key, option_value.clone(), cx);
                            cx.stop_propagation();
                        }),
                    )
                });
            group = group.child(row);
        }
        ControlStyle {
            tokens: self.tokens,
        }
        .render_native_plugin_form_field(control, group)
    }

    fn render_native_plugin_segmented_control(
        &self,
        plugin_id: &str,
        surface_kind: &str,
        surface_id: &str,
        section_id: &str,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        render_generation: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let context = native_plugin_ui_control_context(
            plugin_id,
            surface_kind,
            surface_id,
            section_id,
            control,
        );
        let (key, value) = self.update_plugin_ui_state(cx, |ui| {
            let key = ui.sync_control(context, control, render_generation);
            (key, ui.value(key).unwrap_or(serde_json::Value::Null))
        });
        let options = control.options.clone().unwrap_or_default();
        let active_index = options
            .iter()
            .position(|option| option.value == value)
            .unwrap_or(0);
        let mut items = Vec::with_capacity(options.len());
        for (index, option) in options.into_iter().enumerate() {
            let option_value = option.value.clone();
            let item = oxideterm_gpui_ui::segmented_control_item(
                &self.tokens,
                option.label,
                index == active_index,
            );
            let item = if control.disabled {
                item.opacity(0.5)
            } else {
                item.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, _window, cx| {
                        this.set_native_plugin_ui_control_value(key, option_value.clone(), cx);
                        cx.stop_propagation();
                    }),
                )
            };
            items.push(item.into_any_element());
        }
        let segmented = oxideterm_gpui_ui::segmented_control(
            &self.tokens,
            ("native-plugin-segmented", key),
            oxideterm_gpui_ui::SegmentedControlOptions::new(
                active_index,
                active_index,
                items.len(),
            ),
            items,
        );
        ControlStyle {
            tokens: self.tokens,
        }
        .render_native_plugin_form_field(control, segmented)
    }

    fn render_native_plugin_slider_control(
        &self,
        plugin_id: &str,
        surface_kind: &str,
        surface_id: &str,
        section_id: &str,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        render_generation: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let context = native_plugin_ui_control_context(
            plugin_id,
            surface_kind,
            surface_id,
            section_id,
            control,
        );
        let key = self.update_plugin_ui_state(cx, |ui| {
            ui.sync_control(context, control, render_generation)
        });
        let min = control.min.unwrap_or(0.0) as f32;
        let max = control.max.unwrap_or(100.0).max(f64::from(min)) as f32;
        let step = control.step.unwrap_or(1.0).max(f64::EPSILON) as f32;
        let value = self
            .plugin_ui_state(cx)
            .value(key)
            .as_ref()
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(f64::from(min)) as f32;
        let bounds = Rc::new(Cell::new(None));
        let down = bounds.clone();
        let drag = bounds.clone();
        let slider = oxideterm_gpui_ui::slider::slider(
            &self.tokens,
            oxideterm_gpui_ui::slider::SliderView {
                min,
                max,
                value,
                disabled: control.disabled,
            },
        )
        .h(px(self.tokens.metrics.ui_control_height));
        let slider = if control.disabled {
            slider
        } else {
            slider
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                        this.set_native_plugin_slider_from_pointer(
                            key,
                            down.get(),
                            event.position.x,
                            min,
                            max,
                            step,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_move(
                    cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            this.set_native_plugin_slider_from_pointer(
                                key,
                                drag.get(),
                                event.position.x,
                                min,
                                max,
                                step,
                                cx,
                            );
                            cx.stop_propagation();
                        }
                    }),
                )
        };
        let anchored = oxideterm_gpui_ui::text_input::text_input_anchor_probe(
            TextInputAnchorId(key),
            slider,
            move |anchor, _, _| bounds.set(Some(anchor.bounds)),
        );
        ControlStyle {
            tokens: self.tokens,
        }
        .render_native_plugin_form_field(control, anchored)
    }

    fn set_native_plugin_ui_control_value(
        &self,
        key: u64,
        value: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        self.host.blur(cx);
        let context = self.update_plugin_ui_state(cx, |ui| ui.commit_change(key, &value));
        let Some(context) = context else {
            return;
        };
        self.host.dispatch(context, "change", value, cx);
        cx.notify();
    }

    fn set_native_plugin_slider_from_pointer(
        &self,
        key: u64,
        bounds: Option<Bounds<Pixels>>,
        pointer_x: Pixels,
        min: f32,
        max: f32,
        step: f32,
        cx: &mut Context<Self>,
    ) {
        let Some(bounds) = bounds else {
            return;
        };
        let width = f32::from(bounds.size.width).max(1.0);
        let fraction = oxideterm_gpui_ui::slider::slider_pointer_percent(
            f32::from(pointer_x - bounds.left()),
            width,
            oxideterm_gpui_ui::slider::slider_thumb_width(&self.tokens),
        );
        let raw = min + (max - min) * fraction;
        let value = min + ((raw - min) / step).round() * step;
        self.set_native_plugin_ui_control_value(
            key,
            serde_json::json!(f64::from(value.clamp(min, max))),
            cx,
        );
    }

    fn render_native_plugin_text_block_control(
        &self,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        code: bool,
        cx: &App,
    ) -> AnyElement {
        let text = native_plugin_control_text(control);
        if !code {
            let Some(mut options) = self.host.markdown_options(cx) else {
                return div().into_any_element();
            };
            // Plugin markdown may format supplied text but cannot use the host
            // renderer to read local files or trigger background image fetches.
            options.enable_async_images = false;
            options.allowed_image_schemes.clear();
            options.allowed_link_schemes = vec!["http", "https", "mailto"];
            return oxideterm_gpui_markdown::markdown_with_options(&self.tokens, &text, &options);
        }
        oxideterm_gpui_ui::semantic_surface(
            &self.tokens,
            oxideterm_gpui_ui::SurfaceOptions::new(oxideterm_gpui_ui::SurfaceKind::InsetGroup)
                .padding(oxideterm_gpui_ui::SurfacePadding::Compact),
        )
        .w_full()
        .text_size(px(self.tokens.metrics.ui_text_sm))
        .text_color(rgb(self.tokens.ui.text))
        .font_family(self.mono_font.clone())
        .child(text)
        .into_any_element()
    }
}

impl ControlStyle {
    pub fn select_overlay(
        &self,
        ui: &NativePluginUiState,
        window_id: WindowId,
        select: Rc<dyn Fn(u64, serde_json::Value, &mut App)>,
        dismiss: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Option<AnyElement> {
        use oxideterm_gpui_ui::{
            modal::{overlay_content_boundary, popover_backdrop},
            select::{
                select_option, select_option_action, select_panel_overlay_popup_with_max_height,
            },
        };
        let key = ui.open_select?;
        let anchor = ui.select_anchor(window_id, key)?;
        let options = ui.select_options(key)?.to_vec();
        let value = ui.value(key);
        let mut popup = select_panel_overlay_popup_with_max_height(
            &self.tokens,
            f32::from(anchor.bounds.size.width).max(self.tokens.metrics.ui_select_min_width),
            self.tokens.metrics.ui_select_max_height,
        );
        for option in options {
            let select = select.clone();
            let selected = value.as_ref() == Some(&option.value);
            popup = popup.child(select_option_action(
                select_option(&self.tokens, option.label, selected),
                false,
                false,
                move |_, _, cx| {
                    select(key, option.value.clone(), cx);
                    cx.stop_propagation();
                },
            ));
        }
        let dismiss = Rc::new(dismiss);
        Some(
            popover_backdrop()
                .on_mouse_down(MouseButton::Left, {
                    let dismiss = dismiss.clone();
                    move |event, window, cx| dismiss(event, window, cx)
                })
                .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                    dismiss(event, window, cx)
                })
                .child(
                    deferred(
                        anchored()
                            .anchor(Corner::TopLeft)
                            .position(anchor.bounds.bottom_left())
                            .offset(point(
                                px(0.0),
                                px(self.tokens.metrics.settings_select_popup_gap),
                            ))
                            .position_mode(AnchoredPositionMode::Window)
                            .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                                &self.tokens,
                                "native-plugin-select-popup",
                                div().child(overlay_content_boundary(popup)),
                                -4.0,
                                point(0.5, 0.0),
                            )),
                    )
                    .with_priority(oxideterm_gpui_ui::modal::TAURI_POPOVER_LAYER_PRIORITY),
                )
                .into_any_element(),
        )
    }
}
