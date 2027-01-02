use super::*;
use oxideterm_gpui_settings_view::appearance_page::{
    AppearanceAction, AppearancePageData, render_appearance_slider,
};

impl WorkspaceApp {
    pub(super) fn handle_appearance_request(
        &mut self,
        action: AppearanceAction,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_gpui_settings_view::desktop_edits::AppearanceEffect;
        let stop = !matches!(
            action,
            AppearanceAction::Titlebar(_)
                | AppearanceAction::SystemTitlebar(_)
                | AppearanceAction::ZenModeKeepTabbar(_)
        );
        if matches!(
            action,
            AppearanceAction::Mode(_) | AppearanceAction::UiStyle(_) | AppearanceAction::Corner(_)
        ) {
            self.close_settings_select();
        }
        if matches!(
            action,
            AppearanceAction::Mode(_)
                | AppearanceAction::UiStyle(_)
                | AppearanceAction::Corner(_)
                | AppearanceAction::Scheme(_)
        ) {
            self.blur_text_inputs(cx);
            self.finish_settings_slider_drag(cx);
        }
        let animate_theme = matches!(action, AppearanceAction::SelectTheme(..));
        let effect = self.settings_workspace.update(cx, |state, cx| {
            state.appearance_change(
                action,
                self.settings_store.settings(),
                self.system_dark,
                &self.i18n,
                self.forwarding_runtime.handle(),
                cx,
            )
        });
        match effect {
            AppearanceEffect::Mode(scheme) => self.change_appearance_mode(scheme, cx),
            AppearanceEffect::Edit(edit) if animate_theme => {
                self.edit_settings_with_theme_transition(edit, cx);
            }
            AppearanceEffect::Edit(edit) => self.edit_settings(edit, cx),
            AppearanceEffect::RefreshChrome(edit) => {
                self.edit_settings(edit, cx);
                cx.refresh_windows();
            }
            AppearanceEffect::EditorOpened => {
                self.close_settings_select();
                self.focused_settings_input = None;
            }
            AppearanceEffect::Handled => {}
        }
        if stop {
            cx.stop_propagation();
        }
    }
    pub(super) fn appearance_page_data(&self, cx: &App) -> AppearancePageData {
        self.settings_workspace.read(cx).appearance_data(
            self.system_dark,
            self.onboarding.open,
            self.render_policy,
            self.effective_vibrancy_mode(),
            self.vibrancy_support,
            oxideterm_gpui_settings_view::desktop_edits::IconSource {
                variants: crate::app_icon::APP_ICON_VARIANTS,
                size: crate::app_icon::APP_ICON_PREVIEW_SIZE,
                image: crate::app_icon::app_icon_preview_source,
            },
        )
    }

    pub(super) fn handle_background_request(
        &mut self,
        request: oxideterm_gpui_settings_view::background_page::BackgroundRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_gpui_settings_view::background_page::{
            BackgroundGalleryEdit, BackgroundRequest::*,
        };
        let operation = match request {
            Marketplace => return self.open_background_plugin_marketplace(window, cx),
            Pick => BackgroundGalleryEdit::Pick,
            Clear => BackgroundGalleryEdit::Clear,
            Remove(path) => BackgroundGalleryEdit::Remove(path),
        };
        self.settings_workspace.update(cx, |s, cx| {
            s.edit_background_gallery(
                operation,
                self.settings_store.settings(),
                self.settings_store.path(),
                self.forwarding_runtime.handle().clone(),
                is_bundled_workspace_background,
                &self.i18n,
                cx,
            )
        });
    }

    pub(in crate::workspace) fn appearance_slider_control(
        &self,
        slider_id: SettingsSlider,
        anchor_id: SelectAnchorId,
        min: f32,
        max: f32,
        value: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        render_appearance_slider(
            &self.tokens,
            slider_id,
            anchor_id,
            min,
            max,
            value,
            Self::settings_window_dispatch(cx),
        )
    }

    pub(in crate::workspace) fn theme_editor_bindings(
        cx: &Context<Self>,
    ) -> oxideterm_gpui_settings_view::theme_editor::ThemeEditorBindings {
        let owner = cx.weak_entity();
        oxideterm_gpui_settings_view::desktop_controls::theme_bindings(
            owner.clone(),
            Self::settings_window_dispatch_for(owner),
        )
    }

    pub(in crate::workspace) fn close_theme_editor(&mut self, cx: &mut Context<Self>) {
        self.finish_theme_editor(SettingsWorkspaceEntity::cancel_theme_editor, cx);
    }

    fn finish_theme_editor(
        &mut self,
        finish: fn(
            &mut SettingsWorkspaceEntity,
            std::time::Duration,
            &mut Context<SettingsWorkspaceEntity>,
        ) -> bool,
        cx: &mut Context<Self>,
    ) {
        self.close_settings_select();
        self.focused_settings_input = None;
        let delay = oxideterm_gpui_ui::motion::duration(
            &self.tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Overlay,
        );
        self.settings_workspace.update(cx, |state, cx| {
            finish(state, delay, cx);
        });
    }
    pub(in crate::workspace) fn send_settings_notice(
        &self,
        title: String,
        variant: TerminalNoticeVariant,
        cx: &App,
    ) {
        self.push_workspace_notice(
            TerminalNotice {
                title,
                description: None,
                status_text: None,
                progress: None,
                variant,
            },
            cx,
        );
    }
}

impl oxideterm_gpui_settings_view::desktop_controls::EditorHost for WorkspaceApp {
    fn editor_select(
        &self,
    ) -> (
        Option<SettingsSelect>,
        Option<oxideterm_gpui_ui::select::BrowserFocusOrigin>,
    ) {
        (self.open_settings_select, self.settings_select_focus_origin)
    }
    fn editor_ime<'a>(
        &'a self,
        input: SettingsInput,
        value: &'a str,
        focused: bool,
        cx: &App,
    ) -> oxideterm_gpui_settings_view::components::SettingsImeFrame<'a> {
        self.settings_ime_frame(input, value, focused, cx)
    }
    fn specs_action(
        &mut self,
        action: oxideterm_gpui_settings_view::command_specs::TerminalCommandSpecsAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_terminal_command_specs_action(action, window, cx)
    }
    fn theme_editor_action(
        &mut self,
        request: oxideterm_gpui_settings_view::theme_editor::ThemeEditorRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use oxideterm_gpui_settings_view::theme_editor::ThemeEditorRequest;
        match request {
            ThemeEditorRequest::Close => self.close_theme_editor(cx),
            ThemeEditorRequest::Save => {
                self.finish_theme_editor(SettingsWorkspaceEntity::save_theme_editor, cx)
            }
            ThemeEditorRequest::Delete => {
                self.finish_theme_editor(SettingsWorkspaceEntity::delete_theme_editor, cx)
            }
            ThemeEditorRequest::Focus(input) => {
                self.focus_settings_input(input, String::new(), cx);
                self.ime_marked_text = None;
                window.focus(&self.focus_handle, cx);
            }
            ThemeEditorRequest::SetColor(input, hex) => {
                self.settings_workspace.update(cx, |state, cx| {
                    state.set_theme_editor_color(input, hex, cx);
                });
            }
            ThemeEditorRequest::ChangeSection => {
                self.blur_text_inputs(cx);
                self.finish_settings_slider_drag(cx);
                self.close_settings_select();
            }
        }
    }
}
