use super::*;
use oxideterm_gpui_settings_view::components::{SettingsWindowDispatch, SettingsWindowRequest};
use oxideterm_gpui_settings_view::{
    desktop_select::{self, SelectEffect, SelectHost, SelectInputs},
    select_menu::KnowledgeSelectInputs,
    theme_picker::{SettingsThemePicker, SettingsThemePickerFrame},
};

impl WorkspaceApp {
    pub(in crate::workspace) fn theme_picker_bindings(
        cx: &Context<Self>,
    ) -> (
        Rc<dyn Fn(&Window, &App) -> Option<SettingsThemePickerFrame>>,
        Rc<dyn Fn(SettingsSelect, String, &mut App)>,
    ) {
        desktop_select::theme_picker_bindings(cx.weak_entity())
    }
    pub(super) fn settings_window_dispatch(cx: &Context<Self>) -> SettingsWindowDispatch {
        Self::settings_window_dispatch_for(cx.entity().downgrade())
    }

    pub(super) fn settings_window_dispatch_for(
        owner: gpui::WeakEntity<Self>,
    ) -> SettingsWindowDispatch {
        Rc::new(move |request, window, cx| {
            let _ = owner.update(cx, |app, cx| match request {
                SettingsWindowRequest::ProbeAcpAgent(agent_id) => app.test_ai_acp_agent(agent_id, cx),
                SettingsWindowRequest::SetAiAgentConcurrency(limit) => {
                    let limit = limit.clamp(1, oxideterm_ai::agent::MAX_AGENT_CONCURRENCY);
                    app.edit_settings(move |settings| oxideterm_gpui_settings_view::ai::subagents::set_agent_concurrency(settings, limit), cx);
                    let committed = oxideterm_gpui_settings_view::ai::subagents::agent_concurrency(app.settings_store.settings());
                    app.ai.state.read(cx).agents.services.runtime.set_concurrency(committed);
                }
                SettingsWindowRequest::OpenPluginManager => app.open_plugin_manager_tab(window, cx),
                SettingsWindowRequest::ConfirmAiEnable => {
                    if !app.settings_store.settings().ai.enabled_confirmed {
                        app.open_ai_settings_confirm(
                            oxideterm_gpui_settings_view::ai::confirm::AiSettingsConfirmIntent::Enable,
                            None, cx,
                        );
                    }
                }
                SettingsWindowRequest::OpenAiTextEditor(kind) => {
                    app.prepare_modal_interaction_boundary(cx);
                    let runtime = app.ide_runtime_settings();
                    let style = oxideterm_gpui_settings_view::ai::text_editor::AiTextEditorStyle {
                        tokens: app.tokens,
                        i18n: app.i18n.clone(),
                        font_family: runtime.editor_font_family,
                        font_weight: runtime.editor_font_weight,
                        font_fallback: runtime.editor_font_fallback,
                        font_size: runtime.editor_font_size,
                        line_height: runtime.editor_line_height,
                        background_active: runtime.background_active,
                    };
                    let dispatch = Self::settings_window_dispatch(cx);
                    app.settings_views.ai_text_editor.update(cx, |editor, cx| {
                        editor.open(kind, app.settings_store.settings(), style, dispatch, window, cx);
                    });
                }
                SettingsWindowRequest::SetWindowsCtrlVPaste(enabled) => app.set_windows_ctrl_v_paste(enabled,cx),
                SettingsWindowRequest::Edit(edit) => app.edit_settings(edit, cx),
                SettingsWindowRequest::OpenSelect(select) => {
                    app.open_settings_select_from_pointer(select, window.window_handle().window_id(), cx);
                    cx.notify();
                }
                SettingsWindowRequest::SelectAnchor(anchor) => {
                    app.update_settings_select_anchor(window.window_handle().window_id(), anchor, cx);
                }
                SettingsWindowRequest::BeginInputSelection(input, event) => {
                    let current = if input.is_ai_mcp()
                        || oxideterm_gpui_settings_view::ai::providers::is_provider_draft(input)
                    {
                        String::new()
                    } else {
                        app.current_settings_input_value(input, cx)
                    };
                    app.focus_settings_input(input, current, cx);
                    app.ime_marked_text = None;
                    window.focus(&app.focus_handle, cx);
                    app.begin_ime_selection_from_mouse_down(WorkspaceImeTarget::Settings(input), &event, window, cx);
                }
                SettingsWindowRequest::DragInputSelection(event) => {
                    app.update_ime_selection_drag_from_mouse_move(&event, window, cx);
                }
                SettingsWindowRequest::DismissInput(input) => {
                    if app.settings_workspace.read(cx).settings_entity_focused_input() == Some(input)
                        || app.focused_settings_input == Some(input)
                    {
                        app.blur_text_inputs(cx);
                    }
                }
                SettingsWindowRequest::SliderAnchor(anchor) => app.update_select_anchor(anchor, cx),
                SettingsWindowRequest::BeginSlider(slider, position) => {
                    app.finish_settings_slider_drag(cx);
                    app.close_settings_select();
                    app.focused_settings_input = None;
                    app.settings_workspace.update(cx, |settings, _| settings.set_slider_drag(Some(slider)));
                    app.apply_settings_slider_from_position(slider, position, cx);
                }
                SettingsWindowRequest::MoveSlider(event) => app.update_settings_slider_drag(&event, window, cx),
                SettingsWindowRequest::FinishSlider => app.finish_settings_slider_drag(cx),
                SettingsWindowRequest::PickSessionLogDirectory => app.pick_terminal_session_log_directory(cx),
            });
        })
    }

    pub(in crate::workspace) fn render_settings_select_overlay(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        desktop_select::overlay(self, window, cx)
    }
    pub(in crate::workspace) fn open_settings_select_from_pointer(
        &mut self,
        select_id: SettingsSelect,
        owner_window_id: gpui::WindowId,
        cx: &mut Context<Self>,
    ) {
        // Browser select triggers opened by pointer do not show a focus-visible
        // ring. Keep the origin and open/toggle rule in one place so settings,
        // AI provider, and knowledge selects do not drift apart.
        self.clear_terminal_trigger_input_focus(cx);
        self.blur_highlight_input(
            oxideterm_gpui_settings_view::highlight_page::is_highlight_input,
            cx,
        );
        self.focused_settings_input = None;
        self.knowledge_page(cx).update(cx, |entity, cx| {
            entity.blur_settings_input(cx);
        });
        if self.open_settings_select == Some(select_id)
            && self.open_settings_select_owner_window_id == Some(owner_window_id)
        {
            self.close_settings_select();
            return;
        }
        if select_id.theme_target().is_some() {
            let settings = self.settings_store.settings();
            self.settings_views
                .theme_picker
                .update(cx, |picker, cx| picker.open(select_id, settings, cx));
        }
        self.open_settings_select = Some(select_id);
        self.open_settings_select_owner_window_id = Some(owner_window_id);
        self.settings_select_focus_origin = Some(browser_behavior::BrowserFocusOrigin::Pointer);
    }

    pub(in crate::workspace) fn handle_appearance_theme_select_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        desktop_select::theme_key(self, event, cx)
    }
}
impl SelectHost for WorkspaceApp {
    fn select_id(&self) -> Option<SettingsSelect> {
        self.open_settings_select
    }
    fn anchor(
        &self,
        window: gpui::WindowId,
        select: SettingsSelect,
    ) -> Option<oxideterm_gpui_ui::select::OverlayAnchor> {
        if self.open_settings_select_owner_window_id != Some(window) {
            return None;
        }
        self.settings_select_anchors
            .get(&(window, select.anchor_id()))
            .copied()
    }
    fn picker(&self) -> &Entity<SettingsThemePicker> {
        &self.settings_views.theme_picker
    }
    fn inputs<'a>(&'a self, window: gpui::WindowId, cx: &'a App) -> SelectInputs<'a> {
        let ai = self.knowledge_page(cx).read(cx);
        SelectInputs {
            shells: &self.local_shells,
            commands: &self.terminal.read(cx).quick_commands.store.commands,
            knowledge_dialog: ai.knowledge_document_dialog_owned_by(window),
            knowledge: KnowledgeSelectInputs {
                connections: self.connection_store.connections(),
                collection_scope: ai.knowledge_new_collection_connection_id(),
                document_format: ai.knowledge_new_document_format(),
            },
        }
    }
    fn close_select(&mut self) {
        self.close_settings_select();
    }
    fn apply_select(
        &mut self,
        edit: Box<dyn FnOnce(&mut PersistedSettings)>,
        cx: &mut Context<Self>,
    ) {
        self.edit_settings(edit, cx);
    }
    fn apply_theme_select(
        &mut self,
        edit: Box<dyn FnOnce(&mut PersistedSettings)>,
        cx: &mut Context<Self>,
    ) {
        self.edit_settings_with_theme_transition(edit, cx);
    }
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_transient_workspace_overlays_from_outside_pointer(window, cx);
    }
    fn select_effect(&mut self, action: SelectEffect, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            SelectEffect::Blur => self.blur_text_inputs(cx),
            SelectEffect::Focus(input) => {
                let value = self.current_settings_input_value(input, cx);
                self.focus_settings_input(input, value, cx);
                window.focus(&self.focus_handle, cx);
            }
            SelectEffect::Background(edit) => self.edit_background_style(edit, cx),
            SelectEffect::RemoteShell(mode) => self.remote_shell_integration_mode_changed(mode, cx),
            SelectEffect::Trigger(clear_input, edit) => {
                self.settings_workspace.update(cx, |settings, cx| {
                    if clear_input {
                        settings.blur_terminal_trigger_input(cx);
                    }
                    let state = &mut settings.terminal_triggers;
                    edit(state);
                    state.refresh_parameters(&self.terminal.read(cx).quick_commands.store.commands);
                    cx.notify();
                });
                if clear_input {
                    self.clear_ime_selection();
                    self.ime_marked_text = None;
                }
            }
            SelectEffect::KnowledgeCollectionScope(scope) => {
                self.knowledge_page(cx).update(cx, |entity, cx| {
                    entity.set_knowledge_collection_connection_id(scope);
                    cx.notify();
                });
            }
            SelectEffect::KnowledgeDocumentFormat(format) => {
                self.knowledge_page(cx).update(cx, |entity, cx| {
                    entity.set_knowledge_document_format(format.to_owned());
                    cx.notify();
                });
            }
            SelectEffect::MarketplaceSort(sort) => self.set_plugin_marketplace_sort(sort, cx),
            SelectEffect::CloseSemantic => self.close_semantic_scheme_editor(cx),
            SelectEffect::CloseHighlight => self.close_highlight_rule_editor(cx),
            SelectEffect::ProxyAuth(mode) => self.handle_proxy_request(
                oxideterm_gpui_settings_view::proxy_page::ProxyRequest::Auth(mode),
                cx,
            ),
            SelectEffect::CloseSftp => self.close_embedded_sftp(cx),
        }
    }
}
