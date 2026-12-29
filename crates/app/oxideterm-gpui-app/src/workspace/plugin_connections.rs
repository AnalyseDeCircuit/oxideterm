use super::*;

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
            saved.clone(),
        ) else {
            return;
        };
        let keep_studio_open = saved.is_none() && self.connection_form_state(cx).form.is_some();
        self.prepare_modal_interaction_boundary(cx);
        self.ssh_tunnels.form = None;
        self.close_plugin_connection_form(cx);
        if !keep_studio_open {
            // Mount the shared Studio connection modal shell so plugin forms reuse
            // the same backdrop, protocol rail, header, scroll frame, and footer.
            self.update_connection_form_state(cx, |state| {
                state.replace_with_new_form(NewConnectionForm::default());
            });
        } else {
            self.update_connection_form_state(cx, |state| {
                if let Some(form) = state.form.as_mut() {
                    form.field_focused = false;
                }
            });
        }
        self.plugin_entity.update(cx, |plugins, _| {
            plugins.connections.form = Some(form);
        });
        window.focus(&self.focus_handle, cx);
        self.needs_active_pane_focus = false;
        self.connections.notify_form_input(cx);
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
            self.close_plugin_connection_modal(window, cx);
        } else {
            self.connections.notify_form_input(cx);
            cx.notify();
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
        self.connections.notify_form_input(cx);
        cx.notify();
    }

    pub(in crate::workspace) fn close_plugin_connection_modal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_plugin_connection_form(cx);
        self.update_connection_form_state(cx, new_connection::ConnectionFormState::clear);
        self.focus_active_pane(window, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn update_plugin_connection_form_value(
        &mut self,
        context: &plugin_ui::NativePluginUiControlContext,
        value: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        self.update_plugin_ui_state(cx, |ui| ui.set_context_value(context, value));
        self.connections.notify_form_input(cx);
        cx.notify();
    }

    pub(in crate::workspace) fn save_plugin_connection_form(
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
                    self.close_plugin_connection_modal(window, cx);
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
            self.connections.notify_form_input(cx);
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
            self.connections.notify_form_input(cx);
            cx.notify();
            return;
        }
        self.close_plugin_connection_modal(window, cx);
        if connect {
            self.open_plugin_connection(&id, cx);
        }
        self.queue_cloud_sync_dirty_refresh(cx);
        cx.notify();
    }

    pub(in crate::workspace) fn render_plugin_connection_form_body(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let form = self.plugin_entity.read(cx).connections.form.clone()?;
        let schema = form.schema(&self.i18n, &self.connection_store)?;
        Some(self.render_native_plugin_declarative_schema(
            &form.profile.plugin_id,
            "connectionForm",
            &form.profile.id,
            schema,
            cx,
        ))
    }

    pub(in crate::workspace) fn render_plugin_connection_surface(
        &mut self,
        instance: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let locale = self.i18n.locale();
        let Some((
            plugin,
            profile_id,
            definition,
            schema,
            status,
            is_live,
            supports_reconnect,
            summary,
            error_message,
        )) = self
            .plugin_entity
            .read(cx)
            .connections
            .sessions
            .get(instance)
            .map(|session| {
                let schema = session
                    .is_live()
                    .then(|| session.localized_schema(locale))
                    .flatten();
                (
                    session.plugin_id.clone(),
                    session.profile_id.clone(),
                    session.definition.clone(),
                    schema,
                    session.status,
                    session.is_live(),
                    session.supports_reconnect(),
                    session.summary.clone(),
                    session.error_message.clone(),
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
            "degraded" => oxideterm_gpui_ui::StatusTone::Warning,
            "connecting" | "authenticating" | "reconnecting" => oxideterm_gpui_ui::StatusTone::Info,
            "failed" => oxideterm_gpui_ui::StatusTone::Error,
            _ => oxideterm_gpui_ui::StatusTone::Neutral,
        };
        let status_label = self.i18n.t(&format!("plugin.connections.{status}"));
        let disconnect_id = instance.to_string();
        let reconnect_id = instance.to_string();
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
                    })
                    .when_some(summary.clone(), |row, text| {
                        row.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child(text),
                        )
                    }),
            )
            .when(is_live, |row| {
                row.child(
                    oxideterm_gpui_ui::button::button(
                        &self.tokens,
                        self.i18n.t("plugin.connections.disconnect"),
                        oxideterm_gpui_ui::button::ButtonTone::Secondary,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.disconnect_plugin_connection(&disconnect_id, cx);
                            cx.stop_propagation();
                        }),
                    ),
                )
            })
            .when(!is_live && supports_reconnect, |row| {
                row.child(
                    oxideterm_gpui_ui::button::button(
                        &self.tokens,
                        self.i18n.t("sessions.actions.reconnect"),
                        oxideterm_gpui_ui::button::ButtonTone::Primary,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.reconnect_plugin_connection(&reconnect_id, cx);
                            cx.stop_propagation();
                        }),
                    ),
                )
            });

        let body: AnyElement = if let Some(schema) = schema {
            if schema.kind == "workbench" {
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .child(self.render_native_plugin_declarative_schema(
                        &plugin, "tab", instance, schema, cx,
                    ))
                    .into_any_element()
            } else {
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
            }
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
                    error_message.or(summary),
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
