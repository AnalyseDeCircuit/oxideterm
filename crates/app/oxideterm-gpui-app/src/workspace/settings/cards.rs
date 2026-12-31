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
            || self.native_vibrancy_active()
            || (cfg!(target_os = "macos") && oxideterm_gpui_ui::in_app_frosted_glass_enabled())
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_workspace.read(cx).slider_drag().is_none() {
            return;
        }
        if self.settings_workspace.update(cx, |state, _| {
            state
                .pending_slider_position
                .replace(f32::from(event.position.x))
                .is_none()
        }) {
            // on_next_frame wakes the platform without requiring a rendering view.
            let workspace = cx.weak_entity();
            window.on_next_frame(move |_, cx| {
                let _ = workspace.update(cx, |app, cx| app.flush_slider_position(cx));
            });
        }
    }

    fn flush_slider_position(&mut self, cx: &mut Context<Self>) {
        if self
            .settings_workspace
            .read(cx)
            .pending_slider_position
            .is_some()
            && let Some((slider, x)) = self.settings_workspace.update(cx, |state, _| {
                state
                    .slider_drag()
                    .zip(state.pending_slider_position.take())
            })
        {
            self.apply_settings_slider_from_position(slider, x, cx);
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
            Some(SliderEdit::Settings(edit)) => self.preview_settings_slider(edit, cx),
            Some(SliderEdit::WindowOpacity(value)) => {
                self.preview_settings_slider(
                    |settings| settings.appearance.window_opacity = value,
                    cx,
                );
                // Detached windows also consume this setting.
                cx.refresh_windows();
            }
            Some(SliderEdit::Background(edit)) => {
                if self.settings_workspace.read(cx).theme_editor().is_some() {
                    self.edit_background_style(edit, cx);
                } else {
                    let dark = self.appearance_edit_scheme(cx);
                    let mut style = self
                        .settings_store
                        .settings()
                        .terminal
                        .background_for_scheme(dark);
                    let previous = style.clone();
                    edit(&mut style);
                    if style != previous {
                        self.preview_settings_slider(
                            move |settings| {
                                settings.terminal.set_background_for_scheme(dark, style)
                            },
                            cx,
                        );
                    }
                }
            }
            None => {}
        }
    }

    fn preview_settings_slider(
        &mut self,
        edit: impl FnOnce(&mut PersistedSettings),
        cx: &mut Context<Self>,
    ) {
        let state = self.settings_workspace.read(cx);
        if state.slider_drag().is_none() {
            self.edit_settings(edit, cx);
            return;
        }
        let chrome_only = matches!(
            state.slider_drag(),
            Some(
                SettingsSlider::AppearanceWindowOpacity
                    | SettingsSlider::AppearanceFrostedGlassOpacity
                    | SettingsSlider::AppearanceFrostedGlassBlurStrength
            )
        );
        if state.slider_baseline.is_none() {
            let baseline = self.settings_store.snapshot();
            self.settings_workspace
                .update(cx, |state, _| state.slider_baseline = Some(baseline));
        }
        edit(self.settings_store.settings_mut());
        let settings = self.settings_store.snapshot();
        self.refresh_settings_visuals(&settings, cx);
        // Keep the live previews, but do not restart services, notify plugins
        // or serialize the settings envelope on every pointer movement.
        if !chrome_only {
            self.refresh_terminal_panes(true, cx);
            self.apply_ide_runtime_settings_to_surfaces(cx);
            self.sync_terminal_command_sender_appearance(cx);
            self.sync_search_editor_appearance(cx);
        }
        self.notify_onboarding_view(cx);
        cx.notify();
    }

    pub(in crate::workspace) fn finish_settings_slider_drag(&mut self, cx: &mut Context<Self>) {
        // Mouse-up, focus loss and quit can all precede the scheduled preview.
        self.flush_slider_position(cx);
        let state = self.settings_workspace.read(cx);
        if state.slider_drag().is_none() && state.slider_baseline.is_none() {
            return;
        }
        let baseline = self.settings_workspace.update(cx, |state, cx| {
            state.finish_slider_drag(cx);
            state.slider_baseline.take()
        });
        if let Some(previous) = baseline {
            if self.settings_store.settings() != previous.as_ref() {
                self.commit_settings_edit(previous, true, cx);
            } else {
                // A pane previewed earlier may now be hidden behind another tab.
                self.apply_terminal_preferences_to_panes(cx);
            }
        }
        cx.notify();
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
        // Lock passwords live in the window draft until submission. No settings
        // entity will repaint them, and they must not enter persisted settings.
        if matches!(
            input,
            SettingsInput::AppLockCurrentPassword
                | SettingsInput::AppLockNewPassword
                | SettingsInput::AppLockConfirmPassword
        ) {
            self.show_active_input_caret(cx);
            cx.notify();
            return;
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::{
        session_manager::tests::isolated_workspace_fixture, window_shell::WorkspaceWindowShell,
    };
    use gpui::TestAppContext;
    use oxideterm_gpui_settings_view::components::SettingsWindowRequest;
    use oxideterm_gpui_ui::select::OverlayAnchor;

    #[gpui::test]
    fn slider_previews_in_memory_and_commits_on_release_or_focus_loss(cx: &mut TestAppContext) {
        let Some(_dir) = isolated_workspace_fixture(cx, "OXIDETERM_SETTINGS_DRAG_DIR") else {
            return;
        };
        cx.executor().allow_parking();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let workspace = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(workspace, window, cx)
        });
        let workspace = shell.read_with(cx, |shell, _| shell.session_entity());
        let slider = SettingsSlider::TerminalFontSize;
        cx.update(|window, cx| {
            let dispatch = WorkspaceApp::settings_window_dispatch_for(workspace.downgrade());
            let path = workspace.read(cx).settings_store.path().to_owned();
            let original = std::fs::read(&path).unwrap();
            dispatch(
                SettingsWindowRequest::SliderAnchor(OverlayAnchor {
                    id: settings_slider_anchor_id(slider),
                    bounds: gpui::Bounds::new(
                        gpui::point(px(0.), px(0.)),
                        gpui::size(px(200.), px(20.)),
                    ),
                }),
                window,
                cx,
            );
            dispatch(SettingsWindowRequest::BeginSlider(slider, 0.), window, cx);
            assert_eq!(
                workspace
                    .read(cx)
                    .settings_store
                    .settings()
                    .terminal
                    .font_size,
                8
            );
            for x in [100., 200.] {
                dispatch(
                    SettingsWindowRequest::MoveSlider(gpui::MouseMoveEvent {
                        position: gpui::point(px(x), px(0.)),
                        ..Default::default()
                    }),
                    window,
                    cx,
                );
            }
            assert_eq!(
                workspace
                    .read(cx)
                    .settings_store
                    .settings()
                    .terminal
                    .font_size,
                8
            );
            workspace.update(cx, |app, cx| app.flush_slider_position(cx));
            assert_eq!(
                workspace
                    .read(cx)
                    .settings_store
                    .settings()
                    .terminal
                    .font_size,
                32
            );
            assert_eq!(std::fs::read(&path).unwrap(), original);
            dispatch(SettingsWindowRequest::FinishSlider, window, cx);
            assert_eq!(
                SettingsStore::load_from_path(&path)
                    .unwrap()
                    .settings()
                    .terminal
                    .font_size,
                32
            );

            dispatch(SettingsWindowRequest::BeginSlider(slider, 100.), window, cx);
            dispatch(
                SettingsWindowRequest::MoveSlider(gpui::MouseMoveEvent {
                    position: gpui::point(px(0.), px(0.)),
                    ..Default::default()
                }),
                window,
                cx,
            );
            workspace.update(cx, |app, cx| {
                app.handle_window_activation_change(false, true, cx)
            });
            assert_eq!(
                SettingsStore::load_from_path(&path)
                    .unwrap()
                    .settings()
                    .terminal
                    .font_size,
                8
            );
            workspace.update(cx, |app, cx| {
                app.update_settings_slider_drag(
                    &gpui::MouseMoveEvent {
                        position: gpui::point(px(200.), px(0.)),
                        ..Default::default()
                    },
                    window,
                    cx,
                )
            });
            assert_eq!(
                workspace
                    .read(cx)
                    .settings_store
                    .settings()
                    .terminal
                    .font_size,
                8
            );
        });
    }
}
