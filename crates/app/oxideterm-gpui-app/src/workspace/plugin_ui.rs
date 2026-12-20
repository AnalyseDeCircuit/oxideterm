use super::*;
use gpui::point;
use oxideterm_gpui_plugins::plugin_ui::{
    ControlStyle, NativePluginUiState, PluginTextArea, PluginTextWorkbench, SchemaLayout,
    TextAreaChanged, native_plugin_button_icon_size, native_plugin_button_options,
    native_plugin_control_label, native_plugin_control_text, native_plugin_password_event_value,
    native_plugin_ui_control_context,
};
pub(super) use oxideterm_gpui_plugins::plugin_ui::{
    NativePluginSidebarPanelSelection, NativePluginUiControlContext, localize_native_plugin_schema,
    native_plugin_locale_tag,
};
use oxideterm_gpui_ui::scroll::ScrollableElement;
use oxideterm_gpui_ui::{
    modal::overlay_content_boundary,
    select::{select_option, select_option_action, select_panel_overlay_popup_with_max_height},
};
use zeroize::Zeroizing;
impl WorkspaceApp {
    fn native_plugin_text_workbench(
        &mut self,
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

    pub(super) fn open_native_plugin_text_workbench(
        &mut self,
        plugin_id: &str,
        tab_id: &str,
        control_id: &str,
        text: Zeroizing<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(mut view) = self
            .plugin_entity
            .read(cx)
            .registry()
            .contributions()
            .runtime_tab_view(plugin_id, tab_id)
        else {
            return;
        };
        localize_native_plugin_schema(&mut view.schema, self.i18n.locale());
        // The input target is declared by the owning plugin, never resolved from the active pane.
        let mut candidates = vec![("root", view.schema.controls.as_slice())];
        candidates.extend(
            view.schema
                .sections
                .iter()
                .map(|section| (section.id.as_str(), section.controls.as_slice())),
        );
        fn find<'a>(
            controls: &'a [plugin_host::NativePluginDeclarativeUiControl],
            id: &str,
        ) -> Option<&'a plugin_host::NativePluginDeclarativeUiControl> {
            for control in controls {
                if control.kind == "textWorkbench" && control.id.as_deref() == Some(id) {
                    return Some(control);
                }
                if let Some(found) = find(&control.children, id) {
                    return Some(found);
                }
            }
            None
        }
        let Some((section, control)) = candidates.iter().find_map(|(section, controls)| {
            find(controls, control_id).map(|control| (*section, control.clone()))
        }) else {
            return;
        };
        let generation = self.update_plugin_ui_state(cx, NativePluginUiState::begin_surface_render);
        let Some(editor) = self.native_plugin_text_workbench(
            plugin_id, "tab", tab_id, section, &control, generation, cx,
        ) else {
            return;
        };
        editor.update(cx, |editor, cx| editor.set_input(text, cx));
        let _ = self.open_native_plugin_tab(plugin_id, tab_id, cx);
    }

    pub(in crate::workspace) fn plugin_ui_state<'a>(&self, cx: &'a App) -> &'a NativePluginUiState {
        // IME and render adapters access the Entity-owned control state without
        // keeping a second workspace copy of secret-bearing drafts.
        self.plugin_entity.read(cx).ui_state()
    }

    pub(in crate::workspace) fn update_plugin_ui_state<R>(
        &self,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut NativePluginUiState) -> R,
    ) -> R {
        self.plugin_entity
            .update(cx, |plugins, _cx| update(plugins.ui_state_mut()))
    }

    pub(super) fn open_native_plugin_tab(
        &mut self,
        plugin_id: &str,
        tab_id: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        self.bootstrap_native_plugin_runtime(cx);
        let contribution = self
            .plugin_entity
            .read(cx)
            .registry()
            .contributions()
            .tab_contribution(plugin_id, tab_id)
            .ok_or_else(|| format!("Plugin tab \"{plugin_id}:{tab_id}\" is not declared"))?;
        let existing_tab_id = self.tabs(cx).iter().find_map(|tab| match &tab.kind {
            TabKind::Plugin {
                plugin_id: existing_plugin_id,
                tab_id: existing_tab_id,
            } if existing_plugin_id == plugin_id && existing_tab_id == tab_id => Some(tab.id),
            _ => None,
        });
        let tab_id_value = if let Some(existing_tab_id) = existing_tab_id {
            existing_tab_id
        } else {
            let tab_id_value = self.alloc_tab_id(cx);
            self.insert_tab(
                Tab {
                    id: tab_id_value,
                    kind: TabKind::Plugin {
                        plugin_id: plugin_id.to_string(),
                        tab_id: tab_id.to_string(),
                    },
                    title: contribution.definition.title,
                    title_source: TabTitleSource::Static,
                    root_pane: None,
                    active_pane_id: None,
                },
                cx,
            );
            tab_id_value
        };
        if self.focus_detached_tab_window(tab_id_value, cx) {
            return Ok(());
        }
        self.set_main_window_active_tab(Some(tab_id_value), cx);
        self.active_surface = ActiveSurface::Terminal;
        self.needs_active_pane_focus = false;
        self.persist_sidebar_settings(cx);
        cx.notify();
        Ok(())
    }

    pub(super) fn render_native_plugin_tab_surface(
        &mut self,
        plugin_id: &str,
        tab_id: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self
            .plugin_entity
            .read(cx)
            .connections
            .sessions
            .contains_key(tab_id)
        {
            return self.render_plugin_connection_surface(tab_id, cx);
        }
        self.bootstrap_native_plugin_runtime(cx);
        let theme = self.tokens.ui;
        let contribution = self
            .plugin_entity
            .read(cx)
            .registry()
            .contributions()
            .tab_contribution(plugin_id, tab_id);
        let mut runtime_view = self
            .plugin_entity
            .read(cx)
            .registry()
            .contributions()
            .runtime_tab_view(plugin_id, tab_id);
        if let Some(view) = &mut runtime_view {
            localize_native_plugin_schema(&mut view.schema, self.i18n.locale());
        }
        let title = runtime_view
            .as_ref()
            .map(|view| {
                view.schema
                    .title
                    .clone()
                    .unwrap_or_else(|| view.title.clone())
            })
            .or_else(|| {
                contribution
                    .as_ref()
                    .map(|entry| entry.definition.title.clone())
            })
            .unwrap_or_else(|| tab_id.to_string());

        let description = runtime_view
            .as_ref()
            .and_then(|view| view.schema.description.clone());
        let body = match runtime_view {
            Some(view) => self.render_native_plugin_declarative_schema(
                plugin_id,
                "tab",
                &view.tab_id,
                &view.schema,
                cx,
            ),
            None => self.render_native_plugin_missing_view(
                "Register a declarative tab schema before opening this plugin tab.",
            ),
        };
        div()
            .size_full()
            .min_h_0()
            // The enclosing `tab_canvas_surface` owns the base tint when a
            // background is active so declarative plugin cards retain their
            // panel vibrancy step.
            .bg(if self.background_surface_active("plugin") {
                rgba(0x00000000)
            } else {
                rgb(theme.bg)
            })
            .text_color(rgb(theme.text))
            .child(
                div()
                    .id("native-plugin-tab-scroll")
                    .size_full()
                    .min_w_0()
                    .overflow_y_scrollbar()
                    .on_scroll(cx.listener(|this, _event, _window, cx| {
                        this.close_native_plugin_select(cx);
                    }))
                    .child(
                        // Scrollable moves its own styles onto the viewport; page
                        // spacing belongs to a content child inside that viewport.
                        div()
                            .w_full()
                            .min_w_0()
                            .p(px(self.tokens.metrics.settings_content_padding))
                            .flex()
                            .flex_col()
                            .gap(px(self.tokens.metrics.settings_page_gap))
                            .child(oxideterm_gpui_ui::page_header(
                                &self.tokens,
                                title,
                                description,
                                None,
                            ))
                            .child(div().w_full().h(px(1.0)).flex_none().bg(rgb(theme.border)))
                            .child(body),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_native_plugin_sidebar_content(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.bootstrap_native_plugin_runtime(cx);
        let theme = self.tokens.ui;
        let Some(selection) = self.plugin_manager_state(cx).active_sidebar_panel.clone() else {
            return self.render_plugin_sidebar_placeholder();
        };
        let panels = self
            .plugin_entity
            .read(cx)
            .registry()
            .contributions()
            .runtime_sidebar_panels();
        let Some(panel) = panels.iter().find(|panel| {
            panel.plugin_id == selection.plugin_id && panel.panel_id == selection.panel_id
        }) else {
            return self.render_plugin_sidebar_placeholder();
        };

        let scrollbar_right_inset = if self.settings_store.settings().sidebar_ui.swap_sidebars {
            0.0
        } else {
            oxideterm_gpui_ui::separator::SIDEBAR_RESIZE_HOTZONE_WIDTH
        };
        // Tauri renders exactly the selected plugin panel component under
        // `sidebarActiveSection === "plugin:<pluginId>:<panelId>"`. Do not add
        // a native panel header here; the plugin-provided schema owns its body.
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scrollbar()
            .vertical_scrollbar_right_inset(scrollbar_right_inset)
            .on_scroll(cx.listener(|this, _event, _window, cx| {
                this.close_native_plugin_select(cx);
            }))
            .px_2()
            .py_2()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .bg(rgb(theme.bg_panel))
            .child(self.render_native_plugin_declarative_schema(
                &panel.plugin_id,
                "sidebarPanel",
                &panel.panel_id,
                &panel.schema,
                cx,
            ))
            .into_any_element()
    }

    fn render_native_plugin_missing_view(&self, message: &str) -> AnyElement {
        let theme = self.tokens.ui;
        div()
            .w_full()
            .min_h(px(180.0))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .text_center()
            .text_color(rgb(theme.text_muted))
            .child(Self::render_lucide_icon(
                LucideIcon::Puzzle,
                28.0,
                rgb(theme.text_muted),
            ))
            .child(
                div()
                    .max_w(px(420.0))
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .child(message.to_string()),
            )
            .into_any_element()
    }

    pub(in crate::workspace) fn render_native_plugin_declarative_schema(
        &mut self,
        plugin_id: &str,
        surface_kind: &str,
        surface_id: &str,
        schema: &plugin_host::NativePluginDeclarativeUiSchema,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
                this.blur_native_plugin_ui_input(cx);
                this.update_plugin_ui_state(cx, |ui| ui.open_select = None);
                cx.notify();
            }),
        )
        .into_any_element()
    }

    fn render_native_plugin_declarative_control(
        &mut self,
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
        match control.kind.as_str() {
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
            "text" | "password" | "number" => self.render_native_plugin_input_control(
                plugin_id,
                surface_kind,
                surface_id,
                section_id,
                control,
                render_generation,
                cx,
            ),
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
            "markdown" => self.render_native_plugin_text_block_control(control, false),
            "code" | "codeBlock" | "code-block" => {
                self.render_native_plugin_text_block_control(control, true)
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
            _ => self.render_native_plugin_text_block_control(control, false),
        }
    }

    fn render_native_plugin_text_area(
        &mut self,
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
            let subscription = cx.subscribe(&view, move |this, _, event: &TextAreaChanged, cx| {
                this.dispatch_native_plugin_ui_control_event(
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
                this.blur_text_inputs(cx);
                this.blur_native_plugin_ui_input(cx);
                this.close_native_plugin_select(cx);
            }))
            .child(view);
        ControlStyle {
            tokens: self.tokens,
        }
        .render_native_plugin_form_field(control, editor)
    }

    fn render_native_plugin_button_control(
        &mut self,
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
            return self.workspace_tooltip_icon_button(
                icon_name.unwrap_or(LucideIcon::Puzzle),
                self.tokens.metrics.ui_menu_icon_size,
                rgb(self.tokens.ui.text),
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
                "native-plugin-icon-button",
                false,
                cx.listener(move |this, _event, _window, cx| {
                    this.blur_native_plugin_ui_input(cx);
                    this.dispatch_native_plugin_ui_control_event(
                        context.clone(),
                        "click",
                        value.clone(),
                        cx,
                    );
                    cx.stop_propagation();
                }),
                cx.entity(),
            );
        }
        let icon = icon_name.map(|icon| {
            Self::render_lucide_icon(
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
                        this.blur_native_plugin_ui_input(cx);
                        // Button activation is delivered as data to the plugin
                        // runtime; plugin code never runs on the GPUI event stack.
                        this.dispatch_native_plugin_ui_control_event(
                            context.clone(),
                            "click",
                            value.clone(),
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                )
                .into_any_element()
        } else {
            button.into_any_element()
        }
    }

    fn render_native_plugin_input_control(
        &mut self,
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
        let (key, value, focused) = self.update_plugin_ui_state(cx, |ui| {
            let key = ui.sync_control(context, control, render_generation);
            let value = Zeroizing::new(ui.text(key).unwrap_or_default().to_string());
            (key, value, ui.focused_input == Some(key))
        });
        let target = WorkspaceImeTarget::PluginControl {
            key,
            secret: control.kind == "password",
        };
        let marked = self.marked_text_for_target(target, cx);
        let selected_range = self.ime_selected_range_for_target(target, cx);
        let input = self
            .workspace_text_input(
                target,
                oxideterm_gpui_ui::text_input::TextInputView {
                    value: value.as_str(),
                    placeholder: control.placeholder.clone().unwrap_or_default(),
                    focused: focused && !control.disabled,
                    caret_visible: self.input_caret.visible(),
                    secret: control.kind == "password",
                    selected_all: self.selected_ime_target == Some(target),
                    selected_range,
                    marked_text: marked,
                },
            )
            .when(control.disabled, |input| {
                input
                    .opacity(0.5)
                    .cursor(gpui::CursorStyle::OperationNotAllowed)
            })
            .id(("native-plugin-input", key));
        let input = if control.disabled {
            input
        } else {
            input
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        this.update_plugin_ui_state(cx, |ui| {
                            ui.focused_input = Some(key);
                            ui.open_select = None;
                        });
                        this.begin_ime_selection_from_mouse_down(target, event, window, cx);
                        this.show_active_input_caret(cx);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .on_mouse_move(
                    cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                        if this.plugin_ui_state(cx).focused_input == Some(key) {
                            this.update_ime_selection_drag_from_mouse_move(event, window, cx);
                        }
                    }),
                )
        };
        let view = cx.entity();
        let anchored = oxideterm_gpui_ui::text_input::text_input_anchor_probe(
            target.anchor_id(),
            input,
            move |anchor, _window, cx| {
                let _ = view.update(cx, |this, cx| this.update_text_input_anchor(anchor, cx));
            },
        );
        ControlStyle {
            tokens: self.tokens,
        }
        .render_native_plugin_form_field(control, anchored)
    }

    fn render_native_plugin_checkbox_control(
        &mut self,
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
        let (key, checked) = self.update_plugin_ui_state(cx, |ui| {
            let key = ui.sync_control(context, control, render_generation);
            let checked = ui
                .value(key)
                .as_ref()
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            (key, checked)
        });
        let checkbox = oxideterm_gpui_ui::checkbox_with(
            &self.tokens,
            format!("plugin-checkbox-{key:?}"),
            native_plugin_control_label(control, ""),
            checked,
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
        &mut self,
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
        let (key, value, open) = self.update_plugin_ui_state(cx, |ui| {
            let key = ui.sync_control(context, control, render_generation);
            (
                key,
                ui.value(key).unwrap_or(serde_json::Value::Null),
                ui.open_select == Some(key),
            )
        });
        let options = control.options.clone().unwrap_or_default();
        let selected_label = options
            .iter()
            .find(|option| option.value == value)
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
                    this.blur_native_plugin_ui_input(cx);
                    this.update_plugin_ui_state(cx, |ui| {
                        ui.toggle_select(window.window_handle().window_id(), key);
                    });
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
        };
        let workspace = cx.entity();
        let trigger = select_anchor_probe(
            SelectAnchorId::NativePluginControl(key),
            trigger,
            move |anchor, window, cx| {
                let window_id = window.window_handle().window_id();
                let _ = workspace.update(cx, |this, cx| {
                    let changed = this.update_plugin_ui_state(cx, |ui| {
                        ui.set_select_anchor(window_id, key, anchor)
                    });
                    if changed {
                        cx.notify();
                    }
                });
            },
        );
        ControlStyle {
            tokens: self.tokens,
        }
        .render_native_plugin_form_field(control, trigger)
    }

    pub(in crate::workspace) fn close_native_plugin_select(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let changed = self.update_plugin_ui_state(cx, |ui| ui.open_select.take().is_some());
        if changed {
            cx.notify();
        }
        changed
    }

    pub(in crate::workspace) fn render_native_plugin_select_overlay(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let window_id = window.window_handle().window_id();
        let (key, anchor, options, value) = {
            let ui = self.plugin_ui_state(cx);
            let key = ui.open_select?;
            let anchor = ui.select_anchor(window_id, key)?;
            let options = ui.select_options(key)?.to_vec();
            (key, anchor, options, ui.value(key))
        };
        let mut popup = select_panel_overlay_popup_with_max_height(
            &self.tokens,
            f32::from(anchor.bounds.size.width).max(self.tokens.metrics.ui_select_min_width),
            self.tokens.metrics.ui_select_max_height,
        );
        for option in options {
            let selected = value.as_ref() == Some(&option.value);
            popup = popup.child(select_option_action(
                select_option(&self.tokens, option.label, selected),
                false,
                false,
                cx.listener(move |this, _event, _window, cx| {
                    this.close_native_plugin_select(cx);
                    this.set_native_plugin_ui_control_value(key, option.value.clone(), cx);
                    cx.stop_propagation();
                }),
            ));
        }
        Some(
            popover_backdrop()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, window, cx| {
                        this.dismiss_transient_workspace_overlays_from_outside_pointer(window, cx);
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _event, window, cx| {
                        this.dismiss_transient_workspace_overlays_from_outside_pointer(window, cx);
                        cx.stop_propagation();
                    }),
                )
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

    fn render_native_plugin_radio_control(
        &mut self,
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
        for option in control.options.clone().unwrap_or_default() {
            let selected = option.value == value;
            let option_value = option.value.clone();
            let row = div()
                .flex()
                .items_center()
                .gap(px(self.tokens.spacing.two))
                .child(oxideterm_gpui_ui::radio_group::radio_group_item(
                    &self.tokens,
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
        &mut self,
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
        &mut self,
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
        let target = WorkspaceImeTarget::PluginControl { key, secret: false };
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
                            target,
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
                                target,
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
        let view = cx.entity();
        let anchored = oxideterm_gpui_ui::text_input::text_input_anchor_probe(
            target.anchor_id(),
            slider,
            move |anchor, _window, cx| {
                let _ = view.update(cx, |this, cx| this.update_text_input_anchor(anchor, cx));
            },
        );
        ControlStyle {
            tokens: self.tokens,
        }
        .render_native_plugin_form_field(control, anchored)
    }

    fn set_native_plugin_ui_control_value(
        &mut self,
        key: u64,
        value: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        self.blur_native_plugin_ui_input(cx);
        let context = self.update_plugin_ui_state(cx, |ui| {
            let context = ui.context(key).cloned()?;
            ui.set_value(key, value.clone()).then_some(context)
        });
        let Some(context) = context else {
            return;
        };
        self.dispatch_native_plugin_ui_control_event(context, "change", value, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn blur_native_plugin_ui_input(&mut self, cx: &mut Context<Self>) {
        let was_focused = self.update_plugin_ui_state(cx, |ui| ui.focused_input.take().is_some());
        if was_focused {
            self.clear_ime_selection();
        }
    }

    pub(super) fn dispatch_native_plugin_ui_input_event(
        &mut self,
        key: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(context) = self.plugin_ui_state(cx).context(key).cloned() else {
            return;
        };
        if context.surface_kind == "connectionForm" {
            return;
        }
        let value = if context.control_kind == "password" {
            let approved = self.native_plugin_ui_secret_event_is_approved(&context.plugin_id, cx);
            let Some(password) = self.plugin_ui_state(cx).text(key) else {
                return;
            };
            native_plugin_password_event_value(password, approved)
        } else {
            let Some(value) = self.plugin_ui_state(cx).value(key) else {
                return;
            };
            value
        };
        // The event is sent only to the plugin that owns this explicitly
        // focused surface; host-owned password drafts remain zeroizing.
        self.dispatch_native_plugin_ui_control_event(context, "input", value, cx);
    }

    fn native_plugin_ui_secret_event_is_approved(
        &self,
        plugin_id: &str,
        cx: &Context<Self>,
    ) -> bool {
        self.plugin_entity
            .read(cx)
            .registry()
            .plugins()
            .iter()
            .find(|plugin| plugin.manifest.id == plugin_id)
            .is_some_and(|plugin| {
                plugin
                    .config
                    .approved_capabilities
                    .iter()
                    .any(|capability| {
                        capability
                            == oxideterm_plugin_host_api::capabilities::NATIVE_PLUGIN_CAPABILITY_CREDENTIALS_RAW_READ
                    })
            })
    }

    pub(super) fn native_plugin_ui_control_is_visible(&self, key: u64, cx: &App) -> bool {
        let Some(context) = self.plugin_ui_state(cx).context(key).cloned() else {
            return false;
        };
        match context.surface_kind.as_str() {
            "connectionForm" => self
                .plugin_entity
                .read(cx)
                .connections
                .form
                .as_ref()
                .is_some_and(|form| form.profile.id == context.surface_id),
            "tab" => self.active_content_tab(cx).is_some_and(|tab| {
                matches!(
                    &tab.kind,
                    TabKind::Plugin { plugin_id, tab_id }
                        if plugin_id == &context.plugin_id && tab_id == &context.surface_id
                )
            }),
            "sidebarPanel" => {
                self.effective_sidebar_panel_section() == SidebarSection::Extensions
                    && self
                        .plugin_manager_state(cx)
                        .active_sidebar_panel
                        .as_ref()
                        .is_some_and(|selection| {
                            selection.plugin_id == context.plugin_id
                                && selection.panel_id == context.surface_id
                        })
            }
            _ => false,
        }
    }

    fn dispatch_native_plugin_ui_control_event(
        &mut self,
        context: NativePluginUiControlContext,
        event_type: &str,
        value: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        if context.surface_kind == "connectionForm" {
            self.update_plugin_connection_form_value(&context, value, cx);
            return;
        }
        self.dispatch_native_plugin_event(
            context.plugin_id,
            plugin_host::NATIVE_PLUGIN_UI_EVENT,
            serde_json::json!({
                "type": event_type,
                "componentKind": context.control_kind,
                "surfaceKind": context.surface_kind,
                "surfaceId": context.surface_id,
                "sectionId": context.section_id,
                "controlId": context.control_id,
                "value": value,
            }),
            cx,
        );
    }

    fn set_native_plugin_slider_from_pointer(
        &mut self,
        key: u64,
        target: WorkspaceImeTarget,
        pointer_x: Pixels,
        min: f32,
        max: f32,
        step: f32,
        cx: &mut Context<Self>,
    ) {
        let Some(anchor) = self.text_input_anchors.get(target.anchor_id()) else {
            return;
        };
        let width = f32::from(anchor.bounds.size.width).max(1.0);
        let fraction = (f32::from(pointer_x - anchor.bounds.left()) / width).clamp(0.0, 1.0);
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
    ) -> AnyElement {
        let text = native_plugin_control_text(control);
        if !code {
            let mut options = self.localized_markdown_options();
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
        .font_family(settings_mono_font_family(self.settings_store.settings()))
        .child(text)
        .into_any_element()
    }
}
