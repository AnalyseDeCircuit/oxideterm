use super::*;
use oxideterm_gpui_ui::{
    modal::{modal_backdrop, overlay_content_boundary},
    scroll::ScrollableElement,
};

mod runtime;

impl WorkspaceApp {
    pub(in crate::workspace) fn plugin_connection_types(
        &self,
        cx: &App,
    ) -> Vec<(String, plugin_host::NativePluginConnectionDef)> {
        self.plugin_entity.read(cx).connection_types()
    }

    pub(in crate::workspace) fn open_plugin_connection_form(
        &mut self,
        plugin_id: &str,
        type_id: &str,
        saved: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.plugin_entity.read(cx).connection_form(
            &self.connection_store,
            plugin_id,
            type_id,
            saved,
        ) else {
            return;
        };
        self.prepare_modal_interaction_boundary(cx);
        self.close_plugin_connection_form(cx);
        self.update_connection_form_state(cx, |state| state.form = None);
        self.plugin_entity.update(cx, |plugins, _| {
            plugins.connections.form = Some(form);
        });
        window.focus(&self.focus_handle, cx);
        self.needs_active_pane_focus = false;
        cx.notify();
    }

    pub(in crate::workspace) fn edit_plugin_connection(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(profile) = self
            .connection_store
            .plugin_profiles()
            .iter()
            .find(|p| p.id == id)
            .cloned()
        {
            self.open_plugin_connection_form(
                &profile.plugin_id,
                &profile.type_id,
                Some(profile.id),
                window,
                cx,
            );
        }
    }

    pub(in crate::workspace) fn close_plugin_connection_form(&mut self, cx: &mut Context<Self>) {
        self.plugin_entity
            .update(cx, |plugins, _| plugins.close_connection_form());
        self.clear_ime_selection();
        cx.notify();
    }

    pub(in crate::workspace) fn update_plugin_connection_form_value(
        &mut self,
        context: &plugin_ui::NativePluginUiControlContext,
        value: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        self.update_plugin_ui_state(cx, |ui| ui.set_context_value(context, value));
    }

    fn save_plugin_connection_form(&mut self, connect: bool, cx: &mut Context<Self>) {
        let Some((profile, secrets)) = self.plugin_entity.read(cx).connection_draft() else {
            return;
        };
        let id = profile.id.clone();
        if self
            .connection_store
            .save_plugin_profile_credentials(profile, secrets)
            .is_err()
        {
            self.plugin_entity.update(cx, |plugins, _| {
                if let Some(form) = &mut plugins.connections.form {
                    form.error = true;
                }
            });
            cx.notify();
            return;
        }
        self.close_plugin_connection_form(cx);
        if connect {
            self.open_plugin_connection(&id, cx);
        }
        self.queue_cloud_sync_dirty_refresh(cx);
        cx.notify();
    }

    pub(in crate::workspace) fn render_plugin_connection_form(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let form = self.plugin_entity.read(cx).connections.form.clone()?;
        let available = self
            .plugin_entity
            .read(cx)
            .connection_type_available(&form.profile.plugin_id, &form.profile.type_id);
        let schema = form.schema(&self.i18n)?;
        let body = self.render_native_plugin_declarative_schema(
            &form.profile.plugin_id,
            "connectionForm",
            &form.profile.id,
            schema,
            cx,
        );
        let mut footer = oxideterm_gpui_ui::modal::modal_footer(&self.tokens);
        for (key, action) in [("cancel", 0), ("save", 1), ("save_connect", 2)] {
            if action == 2 && !available {
                continue;
            }
            footer = footer.child(
                oxideterm_gpui_ui::button::button(
                    &self.tokens,
                    self.i18n.t(&format!("plugin.connections.{key}")),
                    if action == 2 || (action == 1 && !available) {
                        oxideterm_gpui_ui::button::ButtonTone::Primary
                    } else {
                        oxideterm_gpui_ui::button::ButtonTone::Secondary
                    },
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if action == 0 {
                            this.close_plugin_connection_form(cx);
                        } else {
                            this.save_plugin_connection_form(action == 2, cx);
                        }
                        cx.stop_propagation();
                    }),
                ),
            );
        }
        let panel = oxideterm_gpui_ui::modal::modal_container(&self.tokens)
            .flex()
            .flex_col()
            .w(px(
                640.0_f32.min(f32::from(window.viewport_size().width) - 32.0)
            ))
            .max_h(px(
                700.0_f32.min(f32::from(window.viewport_size().height) - 32.0)
            ))
            .child(oxideterm_gpui_ui::modal::modal_header(
                &self.tokens,
                form.definition
                    .as_ref()
                    .map(|d| d.title.clone())
                    .unwrap_or_else(|| form.profile.name.clone()),
                form.profile.plugin_id.clone(),
            ))
            .child(
                oxideterm_gpui_ui::modal::modal_body(&self.tokens)
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(body),
            )
            .when(!available, |panel| {
                panel.child(
                    div()
                        .px_4()
                        .child(self.i18n.t("plugin.connections.unavailable")),
                )
            })
            .when(form.error, |panel| {
                panel.child(
                    div()
                        .text_color(rgb(self.tokens.ui.error))
                        .child(self.i18n.t("plugin.connections.failed")),
                )
            })
            .child(footer);
        Some(
            modal_backdrop(oxideterm_gpui_ui::modal::backdrop_color(
                oxideterm_gpui_ui::modal::TauriBackdropRole::Dialog,
            ))
            .child(oxideterm_gpui_ui::modal::dialog_enter(
                &self.tokens,
                "plugin-connection-form-dialog",
                overlay_content_boundary(panel),
            ))
            .into_any_element(),
        )
    }

    pub(in crate::workspace) fn render_plugin_connection_surface(
        &mut self,
        instance: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = self.i18n.locale();
        let Some((plugin, profile_id, definition, schema, status)) = self
            .plugin_entity
            .read(cx)
            .connections
            .sessions
            .get(instance)
            .map(|session| {
                let schema = (session.status == "connected")
                    .then(|| session.localized_schema(locale))
                    .flatten();
                (
                    session.plugin_id.clone(),
                    session.profile_id.clone(),
                    session.definition.clone(),
                    schema,
                    session.status,
                )
            })
        else {
            return div().into_any_element();
        };
        let theme = self.tokens.ui;
        let profile_name = self
            .connection_store
            .plugin_profiles()
            .iter()
            .find(|profile| profile.id == profile_id)
            .map(|profile| profile.name.clone())
            .filter(|name| !name.is_empty())
            .or_else(|| definition.as_ref().map(|def| def.title.clone()))
            .or_else(|| schema.as_ref().and_then(|s| s.title.clone()))
            .unwrap_or_else(|| plugin.clone());
        let icon = definition
            .as_ref()
            .map(|def| LucideIcon::from_plugin_name(&def.icon))
            .unwrap_or(LucideIcon::Puzzle);
        let status_tone = match status {
            "connected" => oxideterm_gpui_ui::StatusTone::Success,
            "connecting" => oxideterm_gpui_ui::StatusTone::Warning,
            "failed" => oxideterm_gpui_ui::StatusTone::Error,
            _ => oxideterm_gpui_ui::StatusTone::Neutral,
        };
        let status_label = self.i18n.t(&format!("plugin.connections.{status}"));
        let instance_id = instance.to_string();
        let header = div()
            .w_full()
            .flex_none()
            .px_4()
            .py(px(10.0))
            .border_b_1()
            .border_color(oxideterm_gpui_ui::surface::control_border_color(
                &self.tokens,
            ))
            .bg(if self.background_surface_active("plugin") {
                rgba(0x00000000)
            } else {
                rgb(theme.bg_panel)
            })
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        svg()
                            .path(icon.path())
                            .size(px(15.0))
                            .flex_none()
                            .text_color(rgb(theme.accent)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.text_heading))
                            .child(profile_name),
                    )
                    .when(status != "connected", |row| {
                        row.child(oxideterm_gpui_ui::status_pill(
                            &self.tokens,
                            status_label.clone(),
                            oxideterm_gpui_ui::StatusPillOptions::new(status_tone).compact(),
                        ))
                    }),
            )
            .when(matches!(status, "connecting" | "connected"), |row| {
                row.child(
                    oxideterm_gpui_ui::button::button(
                        &self.tokens,
                        self.i18n.t("plugin.connections.disconnect"),
                        oxideterm_gpui_ui::button::ButtonTone::Secondary,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.disconnect_plugin_connection(&instance_id, cx);
                            cx.stop_propagation();
                        }),
                    ),
                )
            });

        let body: AnyElement = if let Some(schema) = schema {
            div()
                .id(gpui::ElementId::Name(
                    format!("plugin-connection-scroll-{instance}").into(),
                ))
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scrollbar()
                .on_scroll(cx.listener(|this, _event, _window, cx| {
                    this.close_native_plugin_select(cx);
                }))
                .child(div().w_full().min_w_0().p_4().child(
                    self.render_native_plugin_declarative_schema(
                        &plugin, "tab", instance, schema, cx,
                    ),
                ))
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .p_6()
                .child(oxideterm_gpui_ui::empty_state(
                    &self.tokens,
                    svg()
                        .path(icon.path())
                        .size(px(self.tokens.metrics.activity_icon_glyph_size))
                        .text_color(rgb(theme.accent))
                        .into_any_element(),
                    status_label,
                    None,
                    None,
                ))
                .into_any_element()
        };

        div()
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(if self.background_surface_active("plugin") {
                rgba(0x00000000)
            } else {
                rgb(theme.bg)
            })
            .text_color(rgb(theme.text))
            .child(header)
            .child(body)
            .into_any_element()
    }
}
