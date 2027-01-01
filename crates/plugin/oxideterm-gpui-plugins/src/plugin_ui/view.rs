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
        in_horizontal: bool,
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

pub(super) struct ControlPanel(ControlSurface);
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
    pub(super) fn plugin_ui_state<'a>(&self, cx: &'a App) -> &'a NativePluginUiState {
        // IME and render adapters access the Entity-owned control state without
        // keeping a second workspace copy of secret-bearing drafts.
        self.plugin_entity.read(cx).ui_state()
    }

    pub(super) fn update_plugin_ui_state<R>(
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
            leaf: &mut |section_id, control, layout| {
                self.render_native_plugin_declarative_control(
                    plugin_id,
                    surface_kind,
                    surface_id,
                    section_id,
                    control,
                    render_generation,
                    layout,
                    cx,
                )
            },
        }
        .render(surface_kind, schema);

        self.update_plugin_ui_state(cx, |ui| {
            ui.finish_surface_render(plugin_id, surface_kind, surface_id, render_generation);
        });
        let split_drag_cursor = self.plugin_ui_state(cx).is_dragging_split();
        let active_menu = self.render_active_menu_overlay(cx);
        body.relative()
            .when_some(split_drag_cursor, |el, vertical| {
                el.cursor(if vertical {
                    CursorStyle::ResizeRow
                } else {
                    CursorStyle::ResizeColumn
                })
            })
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _window, cx| {
                if this
                    .update_plugin_ui_state(cx, |ui| ui.update_split_drag(event.position))
                    .is_some()
                {
                    this.host.refresh(cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    if let Some((ctx, size)) =
                        this.update_plugin_ui_state(cx, |ui| ui.finish_split_drag())
                    {
                        if let Some(ctx) = ctx {
                            this.host.dispatch(
                                ctx,
                                "resize",
                                serde_json::json!({ "size": size }),
                                cx,
                            );
                        }
                        this.host.refresh(cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.host.blur(cx);
                    this.update_plugin_ui_state(cx, |ui| {
                        ui.open_select = None;
                        ui.close_menu_overlay();
                    });
                    this.host.refresh(cx);
                }),
            )
            .children(active_menu)
            .into_any_element()
    }

    pub(super) fn render_nested_controls(
        &self,
        plugin_id: &str,
        surface_kind: &'static str,
        surface_id: &str,
        section_id: &str,
        controls: &[plugin_host::NativePluginDeclarativeUiControl],
        render_generation: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        SchemaLayout {
            tokens: self.tokens,
            leaf: &mut |section_id, control, layout| {
                self.render_native_plugin_declarative_control(
                    plugin_id,
                    surface_kind,
                    surface_id,
                    section_id,
                    control,
                    render_generation,
                    layout,
                    cx,
                )
            },
        }
        .render_controls(section_id, controls)
    }

    pub(super) fn render_nested_control(
        &self,
        plugin_id: &str,
        surface_kind: &'static str,
        surface_id: &str,
        section_id: &str,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        render_generation: u64,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        SchemaLayout {
            tokens: self.tokens,
            leaf: &mut |section_id, control, layout| {
                self.render_native_plugin_declarative_control(
                    plugin_id,
                    surface_kind,
                    surface_id,
                    section_id,
                    control,
                    render_generation,
                    layout,
                    cx,
                )
            },
        }
        .render_control(section_id, control, false)
    }

    fn render_native_plugin_declarative_control(
        &self,
        plugin_id: &str,
        surface_kind: &'static str,
        surface_id: &str,
        section_id: &str,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        render_generation: u64,
        layout: LeafLayout,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let style = ControlStyle {
            tokens: self.tokens,
        };
        let element = match control.kind.as_str() {
            "textarea" | "codeEditor" | "code-editor" => self.render_native_plugin_text_area(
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
            "split" => self.render_native_plugin_resizable_split(
                plugin_id,
                surface_kind,
                surface_id,
                section_id,
                control,
                render_generation,
                cx,
            ),
            "scroll" => self.render_native_plugin_scroll_container(
                plugin_id,
                surface_kind,
                surface_id,
                section_id,
                control,
                render_generation,
                cx,
            ),
            "menuButton" | "menu-button" => self.render_native_plugin_menu_button(
                plugin_id,
                surface_kind,
                surface_id,
                section_id,
                control,
                render_generation,
                cx,
            ),
            "contextMenu" | "context-menu" => self.render_native_plugin_context_menu(
                plugin_id,
                surface_kind,
                surface_id,
                section_id,
                control,
                render_generation,
                cx,
            ),
            "modal" => self.render_native_plugin_modal_or_drawer(
                plugin_id,
                surface_kind,
                surface_id,
                section_id,
                control,
                render_generation,
                false,
                cx,
            ),
            "drawer" => self.render_native_plugin_modal_or_drawer(
                plugin_id,
                surface_kind,
                surface_id,
                section_id,
                control,
                render_generation,
                true,
                cx,
            ),
            "chart" => self.render_native_plugin_chart(control),
            "button" | "iconButton" | "icon-button" => self.render_native_plugin_button_control(
                plugin_id,
                surface_kind,
                surface_id,
                section_id,
                control,
                layout.full_width,
                cx,
            ),
            "text" | "password" | "number" | "searchBar" | "search-bar" => {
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
                self.host.input(key, control, layout.in_horizontal, cx)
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
            "switch" => self.render_native_plugin_switch_control(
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
                layout.in_horizontal,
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
            "tabs" => self.render_native_plugin_tabs_control(
                plugin_id,
                surface_kind,
                surface_id,
                section_id,
                control,
                render_generation,
                cx,
            ),
            "collapsible" | "disclosure" => self.render_native_plugin_collapsible_control(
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
            "tree" => self.render_native_plugin_tree_control(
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
            "dataGrid" | "data-grid" => {
                let grid = self.data_grid(section_id, control, render_generation, cx);
                let fill = control.size.as_deref() == Some("fill")
                    && control.height.is_none()
                    && control.label.is_none()
                    && control.description.is_none();
                if fill {
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .capture_any_mouse_down(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                            this.host.focus_editor(cx);
                        }))
                        .child(grid)
                        .into_any_element()
                } else {
                    let field = div()
                        .w_full()
                        .min_w_0()
                        .capture_any_mouse_down(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                            this.host.focus_editor(cx);
                        }))
                        .child(grid);
                    style.render_native_plugin_form_field_in(control, field, layout.in_horizontal)
                }
            }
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
                        context.clone(),
                        &self.schema,
                        control,
                        render_generation,
                        &self.tokens,
                        cx,
                    )
                });
                let focus = key.and_then(|key| self.plugin_ui_state(cx).data_focus(key));
                let owner = cx.weak_entity();
                let on_select = Rc::new(move |key, value, cx: &mut App| {
                    let _ = owner.update(cx, |this, cx| {
                        this.set_native_plugin_ui_control_value(key, value, cx)
                    });
                });
                let activate_owner = cx.weak_entity();
                let activate_context = context.clone();
                let on_activate = Rc::new(move |value, cx: &mut App| {
                    let _ = activate_owner.update(cx, |this, cx| {
                        this.host
                            .dispatch(activate_context.clone(), "activate", value, cx);
                    });
                });
                let on_context_menu = control
                    .menu_items
                    .as_ref()
                    .filter(|items| !items.is_empty() && !control.disabled)
                    .zip(key)
                    .map(|(items, key)| {
                        let menu_owner = cx.weak_entity();
                        let menu_context = context;
                        let menu_items = items.clone();
                        Rc::new(
                            move |row_key: serde_json::Value,
                                  position: Point<Pixels>,
                                  cx: &mut App| {
                                let _ = menu_owner.update(cx, |this, cx| {
                                    this.update_plugin_ui_state(cx, |ui| {
                                        ui.open_menu_overlay(PluginOpenMenu {
                                            control_key: key,
                                            context: menu_context.clone(),
                                            event_name: "contextAction",
                                            row_key: Some(row_key),
                                            position,
                                            items: menu_items.clone(),
                                        });
                                    });
                                    this.host.refresh(cx);
                                });
                            },
                        )
                            as Rc<dyn Fn(serde_json::Value, Point<Pixels>, &mut App)>
                    });
                let callbacks = super::controls::PluginRowCallbacks {
                    on_select,
                    on_activate,
                    on_context_menu,
                };
                if control.kind == "table" {
                    style.render_native_plugin_table_control(
                        control, key, state, rows, selected, focus, callbacks,
                    )
                } else {
                    style.render_native_plugin_list_control(
                        control, key, state, rows, selected, focus, callbacks,
                    )
                }
            }
            "emptyState" | "empty-state" => style.render_native_plugin_empty_state_control(control),
            "keyValue" | "key-value" | "keyValueRow" | "key-value-row" => {
                style.render_native_plugin_key_value_control(control, layout.in_horizontal)
            }
            _ => self.render_native_plugin_text_block_control(control, false, cx),
        };
        if surface_kind != "connectionForm"
            || !matches!(
                control.kind.as_str(),
                "text"
                    | "number"
                    | "password"
                    | "textarea"
                    | "checkbox"
                    | "select"
                    | "codeEditor"
                    | "code-editor"
                    | "searchBar"
                    | "search-bar"
                    | "switch"
                    | "radioGroup"
                    | "radio-group"
                    | "segmentedControl"
                    | "segmented-control"
                    | "slider"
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
            && matches!(
                control.kind.as_str(),
                "text" | "textarea" | "codeEditor" | "code-editor" | "searchBar" | "search-bar"
            )
            && batch
                .mixed
                .contains(&format!("{section_id}/{}", context.control_id))
            && !changed;
        if !control.disabled
            && matches!(
                control.kind.as_str(),
                "text"
                    | "password"
                    | "number"
                    | "searchBar"
                    | "search-bar"
                    | "textarea"
                    | "codeEditor"
                    | "code-editor"
            )
        {
            self.plugin_entity.update(cx, |plugins, cx| {
                plugins
                    .ui_state_mut()
                    .batch_field_stop(key, render_generation, cx);
            });
        }
        if !changed && !clear {
            return element;
        }
        let focus = self.plugin_entity.update(cx, |plugins, cx| {
            plugins
                .ui_state_mut()
                .batch_action_handle(key, render_generation, cx)
        });
        let label = self
            .i18n
            .t(if clear {
                "sessionManager.batch.clear_field"
            } else {
                "sessionManager.batch.undo_field"
            })
            .replace(
                "{{field}}",
                &native_plugin_control_label(control, &context.control_id),
            );
        let tokens = self.tokens;
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(div().flex_1().min_w_0().child(element))
            .child(
                div()
                    .id(("batch-field-action", key))
                    .track_focus(&focus)
                    .tab_stop(true)
                    .role(gpui::Role::Button)
                    .aria_label(label.clone())
                    .tooltip(move |_, cx| {
                        oxideterm_gpui_ui::tooltip::tooltip_view(tokens, label.clone(), None, cx)
                    })
                    .focus_visible(|style| {
                        style.shadow(oxideterm_gpui_ui::button::tauri_focus_visible_ring(&tokens))
                    })
                    .cursor_pointer()
                    .text_color(rgb(self.tokens.ui.accent))
                    .child(if clear { "×" } else { "↶" })
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.update_plugin_ui_state(cx, |ui| ui.activate_batch_action(key));
                        this.host.refresh(cx);
                        cx.stop_propagation();
                    })),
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
    fn sync_choice(
        &self,
        context: NativePluginUiControlContext,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        generation: u64,
        cx: &mut Context<Self>,
    ) -> (u64, Option<serde_json::Value>) {
        self.plugin_entity.update(cx, |plugins, _| {
            plugins.sync_choice(context, control, generation)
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
        let (key, value) = self.sync_choice(context, control, render_generation, cx);
        let mixed = value.is_none();
        let checked = value
            .as_ref()
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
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

    fn render_native_plugin_switch_control(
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
        let (key, value) = self.sync_choice(context, control, render_generation, cx);
        let checked = value
            .as_ref()
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let id = format!("plugin-switch-{key:?}");
        let label = native_plugin_control_label(control, "");
        let toggle = if value.is_none() {
            oxideterm_gpui_ui::checkbox_with_state(
                &self.tokens,
                id,
                label,
                oxideterm_gpui_ui::CheckboxState::Indeterminate,
                oxideterm_gpui_ui::CheckboxOptions {
                    focused: false,
                    disabled: control.disabled,
                },
            )
        } else {
            oxideterm_gpui_ui::switch::switch_with(
                &self.tokens,
                id,
                label,
                checked,
                oxideterm_gpui_ui::switch::SwitchOptions::default().disabled(control.disabled),
            )
        };
        let toggle = if control.disabled {
            toggle.into_any_element()
        } else {
            toggle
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
        };
        if let Some(description) = control.description.clone() {
            div()
                .flex()
                .flex_col()
                .gap(px(self.tokens.spacing.one))
                .child(toggle)
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(description),
                )
                .into_any_element()
        } else {
            toggle
        }
    }

    fn render_native_plugin_tabs_control(
        &self,
        plugin_id: &str,
        surface_kind: &'static str,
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
        let mut bar = oxideterm_gpui_ui::tabs::tabs_list(&self.tokens);
        for (index, option) in options.iter().enumerate() {
            let selected = index == active_index;
            let option_value = option.value.clone();
            let trigger =
                oxideterm_gpui_ui::tabs::tabs_trigger(&self.tokens, option.label.clone(), selected);
            let trigger = if control.disabled {
                trigger.opacity(0.5)
            } else {
                trigger.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, _window, cx| {
                        this.set_native_plugin_ui_control_value(key, option_value.clone(), cx);
                        cx.stop_propagation();
                    }),
                )
            };
            bar = bar.child(trigger);
        }
        if control.children.is_empty() {
            return bar.into_any_element();
        }
        let active_value = options
            .get(active_index)
            .and_then(|option| option.value.as_str());
        let active_child = active_value
            .and_then(|id| {
                control
                    .children
                    .iter()
                    .find(|child| child.id.as_deref() == Some(id))
            })
            .or_else(|| control.children.get(active_index));
        let mut container = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.two))
            .child(bar);
        if let Some(child) = active_child {
            container = container.child(self.render_nested_control(
                plugin_id,
                surface_kind,
                surface_id,
                section_id,
                child,
                render_generation,
                cx,
            ));
        }
        container.into_any_element()
    }

    fn render_native_plugin_collapsible_control(
        &self,
        plugin_id: &str,
        surface_kind: &'static str,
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
        let default_collapsed = control.collapsed;
        let (key, collapsed) = self.update_plugin_ui_state(cx, |ui| {
            let key = ui.sync_control(context.clone(), control, render_generation);
            let collapsed = ui.is_collapsed(key, default_collapsed);
            (key, collapsed)
        });
        let theme = self.tokens.ui;
        let chevron = if collapsed {
            LucideIcon::ChevronRight
        } else {
            LucideIcon::ChevronDown
        };
        let header = div()
            .id(("plugin-collapsible", key))
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.0))
            .cursor_pointer()
            .child(ControlStyle::render_lucide_icon(
                chevron,
                14.0,
                rgb(theme.text_muted),
            ))
            .when_some(
                control.icon.as_deref().map(LucideIcon::from_plugin_name),
                |row, icon| {
                    row.child(ControlStyle::render_lucide_icon(
                        icon,
                        14.0,
                        rgb(theme.text_muted),
                    ))
                },
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme.text_heading))
                            .child(native_plugin_control_label(control, "")),
                    )
                    .when_some(control.description.clone(), |col, desc| {
                        col.child(
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child(desc),
                        )
                    }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    let next_collapsed = this.update_plugin_ui_state(cx, |ui| {
                        ui.toggle_collapsed(key, default_collapsed)
                    });
                    this.host.dispatch(
                        context.clone(),
                        "toggle",
                        serde_json::json!({ "collapsed": next_collapsed }),
                        cx,
                    );
                    this.host.refresh(cx);
                    cx.stop_propagation();
                }),
            );
        let mut surface = oxideterm_gpui_ui::semantic_surface(
            &self.tokens,
            oxideterm_gpui_ui::SurfaceOptions::new(oxideterm_gpui_ui::SurfaceKind::InsetGroup)
                .padding(oxideterm_gpui_ui::SurfacePadding::Compact),
        )
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(self.tokens.spacing.two))
        .child(header);
        if !collapsed && !control.children.is_empty() {
            surface = surface.child(self.render_nested_controls(
                plugin_id,
                surface_kind,
                surface_id,
                section_id,
                &control.children,
                render_generation,
                cx,
            ));
        }
        surface.into_any_element()
    }

    fn render_native_plugin_tree_control(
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
        let (key, expanded, selected) = self.update_plugin_ui_state(cx, |ui| {
            let key = ui.sync_control(context.clone(), control, render_generation);
            let expanded = ui.tree_expanded_nodes(key, control.nodes.as_deref());
            let selected = ui.value(key).unwrap_or(serde_json::Value::Null);
            (key, expanded, selected)
        });
        let selected_id = selected.as_str().map(ToOwned::to_owned);
        let owner_select = cx.weak_entity();
        let owner_toggle = cx.weak_entity();
        let toggle_context = context;
        ControlStyle {
            tokens: self.tokens,
        }
        .render_native_plugin_tree_control(
            control,
            &expanded,
            selected_id.as_deref(),
            Rc::new(move |node_id, cx| {
                let _ = owner_select.update(cx, |this, cx| {
                    this.set_native_plugin_ui_control_value(
                        key,
                        serde_json::Value::String(node_id),
                        cx,
                    );
                });
            }),
            Rc::new(move |node_id, cx| {
                let _ = owner_toggle.update(cx, |this, cx| {
                    let is_expanded =
                        this.update_plugin_ui_state(cx, |ui| ui.toggle_tree_node(key, &node_id));
                    this.host.dispatch(
                        toggle_context.clone(),
                        "toggle",
                        serde_json::json!({ "nodeId": node_id, "expanded": is_expanded }),
                        cx,
                    );
                    this.host.refresh(cx);
                });
            }),
        )
    }

    fn render_native_plugin_select_control(
        &self,
        plugin_id: &str,
        surface_kind: &str,
        surface_id: &str,
        section_id: &str,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        render_generation: u64,
        in_horizontal: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let context = native_plugin_ui_control_context(
            plugin_id,
            surface_kind,
            surface_id,
            section_id,
            control,
        );
        let (key, value) = self.sync_choice(context, control, render_generation, cx);
        let open = self.plugin_ui_state(cx).open_select == Some(key);
        let options = control.options.clone().unwrap_or_default();
        let effectively_disabled = control.disabled || options.is_empty();
        let selected_label = options
            .iter()
            .find(|option| Some(&option.value) == value.as_ref())
            .map(|option| option.label.clone());
        let trigger = oxideterm_gpui_ui::select::select_trigger_with_focus_visible(
            &self.tokens,
            selected_label
                .clone()
                .or_else(|| control.placeholder.clone())
                .unwrap_or_else(|| "—".into()),
            selected_label.is_none(),
            effectively_disabled,
            open,
        );
        let trigger = if effectively_disabled {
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
        .render_native_plugin_form_field_in(control, trigger, in_horizontal)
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
        let (key, value) = self.sync_choice(context, control, render_generation, cx);
        let mut group = oxideterm_gpui_ui::radio_group::radio_group(&self.tokens);
        for (option_idx, option) in control
            .options
            .clone()
            .unwrap_or_default()
            .into_iter()
            .enumerate()
        {
            let selected = value.as_ref() == Some(&option.value);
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
        let (key, value) = self.sync_choice(context, control, render_generation, cx);
        let options = control.options.clone().unwrap_or_default();
        let active_index = value.as_ref().map(|value| {
            options
                .iter()
                .position(|option| &option.value == value)
                .unwrap_or(0)
        });
        let mut items = Vec::with_capacity(options.len());
        for (index, option) in options.into_iter().enumerate() {
            let option_value = option.value.clone();
            let item = oxideterm_gpui_ui::segmented_control_item(
                &self.tokens,
                option.label,
                Some(index) == active_index,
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
        let segmented = if let Some(active_index) = active_index {
            oxideterm_gpui_ui::segmented_control(
                &self.tokens,
                ("native-plugin-segmented", key),
                oxideterm_gpui_ui::SegmentedControlOptions::new(
                    active_index,
                    active_index,
                    items.len(),
                ),
                items,
            )
        } else {
            // The animated control always paints a selection pill, even for an invalid index.
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .text_size(px(self.tokens.metrics.ui_text_sm))
                        .child(self.i18n.t("sessionManager.batch.mixed")),
                )
                .child(oxideterm_gpui_ui::segmented_tabs(&self.tokens).children(items))
        };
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
        let (key, value) = self.sync_choice(context, control, render_generation, cx);
        let min = control.min.unwrap_or(0.0) as f32;
        let max = control.max.unwrap_or(100.0).max(f64::from(min)) as f32;
        let step = control.step.unwrap_or(1.0).max(f64::EPSILON) as f32;
        let bounds = Rc::new(Cell::new(None));
        let down = bounds.clone();
        let drag = bounds.clone();
        let slider = if let Some(value) = value {
            let value = value.as_f64().unwrap_or(f64::from(min)) as f32;
            oxideterm_gpui_ui::slider::slider(
                &self.tokens,
                oxideterm_gpui_ui::slider::SliderView {
                    min,
                    max,
                    value,
                    disabled: control.disabled,
                },
            )
        } else {
            // Keep the same pointer hit area without suggesting a minimum value.
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(self.tokens.radii.md))
                .bg(oxideterm_gpui_ui::control_soft_fill_color(&self.tokens))
                .text_size(px(self.tokens.metrics.ui_text_sm))
                .text_color(rgb(self.tokens.ui.text_muted))
                .child(self.i18n.t("sessionManager.batch.mixed"))
        }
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
