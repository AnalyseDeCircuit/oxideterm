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

    pub(in crate::workspace) fn edit_plugin_selection(
        &mut self,
        targets: Vec<oxideterm_gpui_connections::session_manager::SessionManagerOpenTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_gpui_connections::session_manager::SessionManagerOpenTarget::Plugin;
        let Some(ids) = targets
            .into_iter()
            .map(|t| if let Plugin(id) = t { Some(id) } else { None })
            .collect::<Option<Vec<_>>>()
        else {
            return;
        };
        let Some(first) = ids.first() else { return };
        self.edit_plugin_connection(first, window, cx);
        let opened = self.plugin_entity.update(cx, |plugins, _| {
            plugins.connections.form.as_mut().is_some_and(|form| {
                &form.profile.id == first && form.begin_batch(&self.connection_store, &ids)
            })
        });
        if !opened {
            self.close_plugin_connection_form(cx);
        }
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
        // The workspace owns the Save button outside the plugin's control panel.
        cx.notify();
    }

    fn save_plugin_connection_form(
        &mut self,
        connect: bool,
        confirmed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(batch) = self
            .plugin_entity
            .read(cx)
            .connections
            .form
            .as_ref()
            .and_then(|f| f.batch.clone())
        {
            match self
                .plugin_entity
                .read(cx)
                .save_plugin_batch(&mut self.connection_store, confirmed)
            {
                Ok(Some(edit)) => {
                    self.close_plugin_connection_form(cx);
                    if edit != oxideterm_connections::ProfileEdit::Unchanged {
                        self.queue_cloud_sync_dirty_refresh(cx);
                    }
                    if edit == oxideterm_connections::ProfileEdit::DirectorySyncFailed {
                        self.push_command_palette_toast(
                            self.i18n.t("sessionManager.batch.sync_warning"),
                            None,
                            TerminalNoticeVariant::Warning,
                            cx,
                        );
                    }
                }
                Ok(None) => {
                    let title = self.i18n.t("sessionManager.batch.confirm");
                    let details = self.i18n.t("sessionManager.batch.remove_credential");
                    let cancel = self.i18n.t("common.actions.cancel");
                    let save = self.i18n.t("sessionManager.edit_properties.save");
                    let prompt = window.prompt(
                        gpui::PromptLevel::Warning,
                        &title,
                        Some(&details),
                        &[cancel.as_str(), save.as_str()],
                        cx,
                    );
                    cx.spawn_in(window, async move |workspace, cx| {
                        if let Ok(1) = prompt.await {
                            let _ = workspace.update_in(cx, |this, window, cx| {
                                if this
                                    .plugin_entity
                                    .read(cx)
                                    .connections
                                    .form
                                    .as_ref()
                                    .and_then(|f| f.batch.as_ref())
                                    .is_some_and(|b| std::sync::Arc::ptr_eq(b, &batch))
                                {
                                    this.save_plugin_connection_form(false, true, window, cx);
                                }
                            });
                        }
                    })
                    .detach();
                }
                Err(name) => {
                    self.plugin_entity.update(cx, |plugins, _| {
                        if let Some(f) = plugins.connections.form.as_mut() {
                            f.error = true;
                            f.failed_target = Some(name);
                        }
                    });
                }
            }
            cx.notify();
            return;
        }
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
        let count = form.batch.as_ref().map(|b| b.originals.len().to_string());
        let dirty = count.is_none() || self.plugin_entity.read(cx).batch_dirty();
        let mut footer = oxideterm_gpui_ui::modal::modal_footer(&self.tokens);
        for (key, action) in [("cancel", 0), ("save", 1), ("save_connect", 2)] {
            if action == 2 && (!available || count.is_some()) {
                continue;
            }
            footer = footer.child(
                oxideterm_gpui_ui::button::button(
                    &self.tokens,
                    if let Some(n) = count.as_deref().filter(|_| action == 1) {
                        self.i18n
                            .t("sessionManager.batch.save")
                            .replace("{{count}}", n)
                    } else {
                        self.i18n.t(&format!("plugin.connections.{key}"))
                    },
                    if action == 2 || (action == 1 && (!available || count.is_some())) {
                        oxideterm_gpui_ui::button::ButtonTone::Primary
                    } else {
                        oxideterm_gpui_ui::button::ButtonTone::Secondary
                    },
                )
                .when(action == 1 && !dirty, |button| button.opacity(0.5))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        if action == 0 {
                            this.close_plugin_connection_form(cx);
                        } else if dirty {
                            this.save_plugin_connection_form(action == 2, false, window, cx);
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
                if let Some(n) = count.as_deref() {
                    self.i18n
                        .t("sessionManager.batch.edit_title")
                        .replace("{{count}}", n)
                } else {
                    form.definition
                        .as_ref()
                        .map(|d| d.title.clone())
                        .unwrap_or_else(|| form.profile.name.clone())
                },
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
                        .children(form.failed_target.clone())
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
        let Some((plugin, schema, status)) = self
            .plugin_entity
            .read(cx)
            .connections
            .sessions
            .get(instance)
            .map(|session| {
                let schema = (session.status == "connected")
                    .then(|| session.localized_schema(locale))
                    .flatten();
                (session.plugin_id.clone(), schema, session.status)
            })
        else {
            return div().into_any_element();
        };
        let instance_id = instance.to_string();
        let mut surface = div().size_full().flex().flex_col().p_3().gap_2();
        if matches!(status, "connecting" | "connected") {
            surface = surface.child(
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
            );
        }
        if let Some(schema) = schema {
            surface = surface.child(div().flex_1().min_h_0().overflow_y_scrollbar().child(
                self.render_native_plugin_declarative_schema(&plugin, "tab", instance, schema, cx),
            ));
        } else {
            surface = surface.child(self.i18n.t(&format!("plugin.connections.{status}")));
        }
        surface.into_any_element()
    }
}
