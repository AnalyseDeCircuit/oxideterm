use super::*;

impl WorkspaceApp {
    pub(in crate::workspace) fn settings_select_control(
        &self,
        select_id: SettingsSelect,
        value: String,
        disabled: bool,
        width: Option<f32>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.settings_controls_for(cx.entity(), cx)
            .settings_select_control(select_id, value, disabled, width, cx)
    }
    pub(in crate::workspace) fn settings_components(
        &self,
    ) -> oxideterm_gpui_settings_view::components::SettingsComponents<'_> {
        oxideterm_gpui_settings_view::components::SettingsComponents {
            tokens: &self.tokens,
            i18n: &self.i18n,
            settings: self.settings_store.settings(),
            has_background: self.settings_background_active(),
        }
    }

    pub(in crate::workspace) fn card_separator(&self) -> AnyElement {
        self.settings_components().card_separator()
    }

    pub(in crate::workspace) fn settings_background_active(&self) -> bool {
        self.background_surface_active("settings")
    }

    pub(in crate::workspace) fn settings_panel_background(&self, color: u32) -> Rgba {
        self.settings_components().settings_panel_background(color)
    }

    pub(in crate::workspace) fn text_badge(&self, label: String, color: u32) -> AnyElement {
        self.settings_components().text_badge(label, color)
    }

    pub(in crate::workspace) fn standard_footer_action_button(
        &self,
        label: String,
        variant: ButtonVariant,
        action: ConfirmDialogAction,
        disabled: bool,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        // Tauri DialogFooter buttons are normal shadcn Buttons, but their
        // focus-visible ring is owned by keyboard navigation rather than mouse
        // hover. Route activation through the workspace Button guard so
        // disabled/loading footers cannot dispatch while preserving that ring.
        self.workspace_confirm_footer_action_button(
            label,
            variant,
            action,
            disabled,
            self.standard_confirm_focus(),
            move |this, event, window, cx| {
                this.clear_standard_confirm_focus();
                listener(this, event, window, cx);
                cx.stop_propagation();
            },
            cx,
        )
    }

    pub(in crate::workspace) fn update_settings_slider_drag(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) {
        if let Some(slider) = self.settings_workspace.read(cx).slider_drag() {
            self.apply_settings_slider_from_position(slider, f32::from(event.position.x), cx);
        }
    }

    pub(in crate::workspace) fn apply_settings_slider_from_position(
        &mut self,
        slider: SettingsSlider,
        x: f32,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_gpui_settings_view::slider::SliderEdit;
        let Some(anchor) = self
            .select_anchors
            .get(&settings_slider_anchor_id(slider))
            .copied()
        else {
            return;
        };
        let edit = self.settings_workspace.update(cx, |entity, cx| {
            entity.update_slider(
                slider,
                x,
                anchor,
                self.settings_store.settings(),
                &self.tokens,
                cx,
            )
        });
        match edit {
            Some(SliderEdit::Settings(edit)) => self.edit_settings(edit, cx),
            Some(SliderEdit::WindowOpacity(value)) => {
                self.edit_settings(|settings| settings.appearance.window_opacity = value, cx);
                // Detached windows also consume this setting.
                cx.refresh_windows();
            }
            Some(SliderEdit::Background(edit)) => self.edit_background_style(edit, cx),
            None => {}
        }
    }

    pub(in crate::workspace) fn finish_settings_slider_drag(&mut self, cx: &mut Context<Self>) {
        if self
            .settings_workspace
            .update(cx, |settings, cx| settings.finish_slider_drag(cx))
        {
            cx.notify();
        }
    }

    pub(in crate::workspace) fn close_settings_select(&mut self) {
        browser_behavior::close_browser_trigger_select(
            &mut self.open_settings_select,
            &mut self.settings_select_focus_origin,
        );
        self.open_settings_select_owner_window_id = None;
    }

    pub(in crate::workspace) fn release_settings_select_window(
        &mut self,
        window_id: gpui::WindowId,
    ) -> bool {
        self.settings_select_anchors
            .retain(|(anchor_window_id, _), _| *anchor_window_id != window_id);
        if self.open_settings_select_owner_window_id == Some(window_id) {
            self.close_settings_select();
            return true;
        }
        false
    }

    pub(in crate::workspace) fn apply_settings_input_draft(
        &mut self,
        input: SettingsInput,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_gpui_settings_view::desktop_edits::{
            DraftTarget, ManagerField, draft_target,
        };
        match draft_target(
            self.settings_workspace.read(cx),
            || {
                oxideterm_gpui_ai::knowledge::page::KnowledgePage::owns_settings_input(input)
                    || cloud_sync_form_input_value_ref(&self.cloud_sync.read(cx).view.form, input)
                        .is_some()
            },
            input,
            &self.settings_input_draft,
            self.settings_store.settings(),
            &self.local_shells,
        ) {
            DraftTarget::Background(background) => {
                self.edit_background_style(move |style| *style = background, cx);
                return;
            }
            DraftTarget::Settings(next) => {
                self.edit_settings(move |settings| *settings = next, cx);
                return;
            }
            DraftTarget::Invalid => {
                self.settings_views.surface.update(cx, |_, cx| cx.notify());
                self.notify_onboarding_view(cx);
                return;
            }
            DraftTarget::Shell {
                id,
                path,
                clear_focus,
            } => {
                self.set_local_shell_path(&id, path, cx);
                if clear_focus {
                    self.focused_settings_input = None;
                    self.clear_settings_input_draft(input);
                    self.clear_ime_selection();
                }
            }
            DraftTarget::PublicMcpPort => self
                .public_mcp
                .set_port_draft(self.settings_input_draft.clone()),
            DraftTarget::Manager(field, value) => {
                self.update_plugin_manager_state(cx, |manager| match field {
                    ManagerField::InstallUrl => manager.install_url_draft = value,
                    ManagerField::Checksum => manager.install_checksum_draft = value,
                    ManagerField::Registry => manager.registry_url_draft = value,
                    ManagerField::Search => manager.marketplace_search_draft = value,
                })
            }
            DraftTarget::Plugin(index) => {
                if let Some(setting) = self
                    .plugin_entity
                    .read(cx)
                    .registry()
                    .contributions()
                    .settings
                    .get(index)
                    .cloned()
                {
                    let result = plugin_setting_draft_to_value(
                        &setting.definition.setting_type,
                        &self.settings_input_draft,
                    )
                    .and_then(|value| {
                        self.set_native_plugin_setting_value_and_emit(
                            &setting.plugin_id,
                            &setting.definition.id,
                            value,
                            cx,
                        )
                    });
                    if let Err(error) = result {
                        self.plugin_entity.update(cx, |plugins, _| {
                            plugins
                                .registry_mut()
                                .record_manager_error(setting.plugin_id, error)
                        });
                    }
                }
            }
            DraftTarget::Retain => return,
            DraftTarget::External => {}
        }
        cx.notify();
    }
}
