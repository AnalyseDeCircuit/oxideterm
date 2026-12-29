// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_gpui_plugins::plugin_ui::{
    ControlStyle, NativePluginUiState, native_plugin_password_event_value,
    native_plugin_ui_control_context,
    view::{ButtonListener, ControlHost, ControlSurface},
};
pub(super) use oxideterm_gpui_plugins::plugin_ui::{
    NativePluginSidebarPanelSelection, NativePluginUiControlContext, localize_native_plugin_schema,
    native_plugin_locale_tag,
};
use oxideterm_gpui_ui::scroll::ScrollableElement;
use zeroize::Zeroizing;

struct WorkspaceControlHost(gpui::WeakEntity<WorkspaceApp>);
impl ControlHost for WorkspaceControlHost {
    fn dispatch(
        &self,
        context: NativePluginUiControlContext,
        event: &str,
        value: serde_json::Value,
        cx: &mut App,
    ) {
        let _ = self.0.update(cx, |this, cx| {
            this.dispatch_native_plugin_ui_control_event(context, event, value, cx)
        });
    }
    fn blur(&self, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            if this.plugin_ui_state(cx).focused_input.is_some() {
                this.blur_native_plugin_ui_input(cx);
                cx.notify();
            }
        });
    }
    fn refresh(&self, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            if this.plugin_entity.read(cx).connections.form.is_some() {
                this.connections.notify_form_input(cx);
            }
            cx.notify();
        });
    }
    fn focus_editor(&self, cx: &mut App) {
        let _ = self.0.update(cx, |this, cx| {
            this.blur_text_inputs(cx);
            this.blur_native_plugin_ui_input(cx);
            this.close_native_plugin_select(cx);
        });
    }
    fn input(
        &self,
        key: u64,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        in_horizontal: bool,
        cx: &mut App,
    ) -> AnyElement {
        self.0
            .update(cx, |this, cx| {
                this.render_native_plugin_input_control(key, control, in_horizontal, cx)
            })
            .unwrap_or_else(|_| div().into_any_element())
    }
    fn icon_button(
        &self,
        key: u64,
        icon: LucideIcon,
        options: oxideterm_gpui_ui::IconButtonOptions,
        label: String,
        listener: ButtonListener,
        cx: &App,
    ) -> AnyElement {
        let Some(owner) = self.0.upgrade() else {
            return div().into_any_element();
        };
        let app = owner.read(cx);
        app.workspace_tooltip_icon_button(
            icon,
            app.tokens.metrics.ui_menu_icon_size,
            rgb(app.tokens.ui.text),
            options,
            label,
            ("native-plugin-icon-button", key),
            false,
            listener,
            owner.clone(),
        )
    }
    fn markdown_options(&self, cx: &App) -> Option<MarkdownOptions> {
        Some(self.0.upgrade()?.read(cx).localized_markdown_options())
    }
}

impl WorkspaceApp {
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
        let context = native_plugin_ui_control_context(plugin_id, "tab", tab_id, section, &control);
        let Some(editor) = self.plugin_entity.update(cx, |plugins, cx| {
            plugins.workbench(context, &control, generation, self.tokens, &self.i18n, cx)
        }) else {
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
                view.schema,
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
        let Some(panel) = panels.into_iter().find(|panel| {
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
                panel.schema,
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
        surface_kind: &'static str,
        surface_id: &str,
        schema: impl Into<Arc<plugin_host::NativePluginDeclarativeUiSchema>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        ControlSurface {
            plugin_entity: self.plugin_entity.clone(),
            host: Rc::new(WorkspaceControlHost(cx.weak_entity())),
            tokens: self.tokens,
            i18n: self.i18n.clone(),
            mono_font: settings_mono_font_family(self.settings_store.settings()),
            plugin_id: plugin_id.to_owned(),
            surface_kind,
            surface_id: surface_id.to_owned(),
            schema: schema.into(),
        }
        .into_any_element()
    }
    fn render_native_plugin_input_control(
        &mut self,
        key: u64,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        in_horizontal: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.plugin_ui_state(cx);
        let value = ui.text(key).unwrap_or_default();
        let has_value = !value.is_empty();
        let focused = ui.focused_input == Some(key);
        let is_search = matches!(control.kind.as_str(), "searchBar" | "search-bar");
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
                    value,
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
        let field_body: AnyElement = if is_search {
            let theme = self.tokens.ui;
            div()
                .w_full()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    svg()
                        .path(LucideIcon::Search.path())
                        .size(px(13.0))
                        .flex_none()
                        .text_color(rgb(theme.text_muted)),
                )
                .child(div().flex_1().min_w_0().child(anchored))
                .when(has_value && !control.disabled, |row| {
                    row.child(
                        div()
                            .id(("native-plugin-search-clear", key))
                            .w(px(20.0))
                            .h(px(20.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(self.tokens.radii.sm))
                            .cursor_pointer()
                            .hover(|style| style.bg(rgb(theme.bg_hover)))
                            .child(
                                svg()
                                    .path(LucideIcon::X.path())
                                    .size(px(12.0))
                                    .text_color(rgb(theme.text_muted)),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    let context = this.update_plugin_ui_state(cx, |ui| {
                                        if let Some(text) = ui.text_mut(key) {
                                            text.clear();
                                        }
                                        ui.context(key).cloned()
                                    });
                                    if let Some(context) = context {
                                        this.dispatch_native_plugin_ui_control_event(
                                            context,
                                            "input",
                                            serde_json::Value::String(String::new()),
                                            cx,
                                        );
                                    }
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            ),
                    )
                })
                .into_any_element()
        } else {
            anchored.into_any_element()
        };
        ControlStyle {
            tokens: self.tokens,
        }
        .render_native_plugin_form_field_in(control, field_body, in_horizontal)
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
        let owner = cx.weak_entity();
        ControlStyle {
            tokens: self.tokens,
        }
        .select_overlay(
            self.plugin_ui_state(cx),
            window.window_handle().window_id(),
            Rc::new(move |key, value, cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.close_native_plugin_select(cx);
                    this.blur_native_plugin_ui_input(cx);
                    if let Some(context) =
                        this.update_plugin_ui_state(cx, |ui| ui.commit_change(key, &value))
                    {
                        this.dispatch_native_plugin_ui_control_event(context, "change", value, cx);
                        cx.notify();
                    }
                });
            }),
            cx.listener(|this, _event, window, cx| {
                this.dismiss_transient_workspace_overlays_from_outside_pointer(window, cx);
                cx.stop_propagation();
            }),
        )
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::session_manager::tests::isolated_workspace_fixture;

    #[gpui::test]
    fn plugin_icon_buttons_with_identical_labels_have_distinct_accessible_nodes(
        cx: &mut gpui::TestAppContext,
    ) {
        let Some(_dir) = isolated_workspace_fixture(cx, "OXIDETERM_PLUGIN_ICONS_DIR") else {
            return;
        };
        cx.executor().allow_parking();
        struct PluginPage(gpui::Entity<WorkspaceApp>);
        impl gpui::Render for PluginPage {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let icon = |id: &str| {
                    serde_json::json!({
                        "kind": "iconButton", "id": id, "label": "Refresh", "icon": "refresh-cw"
                    })
                };
                let schema: plugin_host::NativePluginDeclarativeUiSchema =
                    serde_json::from_value(serde_json::json!({
                        "controls": [icon("first"), icon("second")],
                        "sections": [{"id": "results", "controls": [icon("first")]}]
                    }))
                    .unwrap();
                self.0.update(cx, |app, cx| {
                    app.render_native_plugin_declarative_schema(
                        "com.example.refresh",
                        "tab",
                        "page",
                        schema,
                        cx,
                    )
                })
            }
        }

        let (_page, window) = cx.add_window_view(|window, cx| {
            PluginPage(cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap()))
        });
        window.simulate_accessibility_activation();
        window.run_until_parked();
        let json = window.update(|window, _| window.debug_a11y_tree_json().unwrap());
        let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
        let ids = tree["nodes"]
            .as_object()
            .unwrap()
            .values()
            .filter(|node| node["aria"]["role"] == "Button" && node["aria"]["label"] == "Refresh")
            .map(|node| node["accesskit_id"].as_str().unwrap())
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(
            ids.len(),
            3,
            "each control must remain reachable by its own ID"
        );
    }
}
