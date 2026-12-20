// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    SettingsInput,
    command_specs::{
        CommandSpecsBindings, CommandSpecsFrame, CommandSpecsOutcome, TerminalCommandSpecsAction,
    },
    components::{SettingsImeFrame, SettingsWindowDispatch, settings_mono_font_family},
    entity::SettingsWorkspaceEntity,
    surface::SettingsSurfaceHost,
    theme_editor::{ThemeEditorBindings, ThemeEditorFrame, ThemeEditorRequest},
};
use gpui::{App, Context, WeakEntity, Window};
use oxideterm_i18n::I18n;
use oxideterm_settings::PersistedSettings;
use oxideterm_terminal::command_completion::*;
use std::{path::Path, rc::Rc};

pub fn command_specs_info(path: &Path, i18n: &I18n) -> (String, String) {
    (
        terminal_command_specs_path(path).display().to_string(),
        summary(path, i18n),
    )
}
fn summary(path: &Path, i18n: &I18n) -> String {
    let built_in_count = built_in_terminal_fig_specs().len();
    let custom_count = user_terminal_fig_specs_count(path);
    i18n.t("settings_view.terminal.command_specs_summary")
        .replace("{builtIn}", &built_in_count.to_string())
        .replace("{custom}", &custom_count.to_string())
}

impl SettingsWorkspaceEntity {
    pub fn open_specs_file(&mut self, path: &Path, i18n: &I18n, cx: &mut Context<Self>) {
        let file = terminal_command_specs_path(path);
        let value = terminal_command_specs_editor_initial_json(
            &std::fs::read_to_string(&file).unwrap_or_default(),
        );
        self.open_command_specs(file.display().to_string(), summary(path, i18n), value, cx);
    }
    pub fn edit_specs_file(
        &mut self,
        action: TerminalCommandSpecsAction,
        path: &Path,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> CommandSpecsOutcome {
        self.apply_command_specs_action(
            action,
            &terminal_command_specs_path(path),
            terminal_command_specs_example_json,
            normalize_terminal_command_specs_json,
            || {
                invalidate_user_terminal_fig_specs(path);
                summary(path, i18n)
            },
            i18n,
            cx,
        )
    }
}

pub fn update_shell_path(settings: &mut PersistedSettings, shell_id: &str, path: Option<String>) {
    if let Some(path) = path {
        if settings.local_terminal.default_shell_id.is_none() {
            settings.local_terminal.default_shell_id = Some(shell_id.to_string());
        }
        settings
            .local_terminal
            .shell_paths
            .insert(shell_id.to_string(), path);
    } else {
        settings.local_terminal.shell_paths.remove(shell_id);
    }
    if shell_id == crate::local_terminal::LOCAL_GIT_BASH_ID {
        settings.local_terminal.git_bash_path = None;
    }
}
pub trait EditorHost: SettingsSurfaceHost {
    fn editor_select(
        &self,
    ) -> (
        Option<crate::SettingsSelect>,
        Option<oxideterm_gpui_ui::select::BrowserFocusOrigin>,
    );
    fn editor_ime<'a>(
        &'a self,
        input: SettingsInput,
        value: &'a str,
        focused: bool,
        cx: &App,
    ) -> SettingsImeFrame<'a>;
    fn theme_editor_action(
        &mut self,
        action: ThemeEditorRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
    fn specs_action(
        &mut self,
        action: TerminalCommandSpecsAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
}

pub fn command_specs_bindings<H: EditorHost>(owner: WeakEntity<H>) -> CommandSpecsBindings {
    let bindings = CommandSpecsBindings {
        frame: Rc::new({
            let owner = owner.clone();
            move |cx| {
                let owner = owner.upgrade()?;
                let app = owner.read(cx);
                Some(CommandSpecsFrame {
                    tokens: *app.components().tokens,
                    i18n: app.components().i18n.clone(),
                    mono_font: settings_mono_font_family(app.components().settings),
                    scroll: app.scroll_handle("terminal-command-specs-editor-scroll"),
                })
            }
        }),
        controls: crate::surface::settings_controls_source(owner.clone()),
        scroll: Rc::new({
            let owner = owner.clone();
            move |key, cx| {
                owner
                    .upgrade()
                    .map(|app| app.read(cx).scroll_handle(key))
                    .unwrap_or_default()
            }
        }),
        dispatch: Rc::new(move |action, window, cx| {
            let _ = owner.update(cx, |app, cx| app.specs_action(action, window, cx));
        }),
    };
    bindings
}
pub fn theme_bindings<H: EditorHost>(
    owner: WeakEntity<H>,
    dispatch: SettingsWindowDispatch,
) -> ThemeEditorBindings {
    ThemeEditorBindings {
        frame: Rc::new({
            let owner = owner.clone();
            move |cx| {
                let owner = owner.upgrade()?;
                let app = owner.read(cx);
                Some(ThemeEditorFrame {
                    tokens: *app.components().tokens,
                    i18n: app.components().i18n.clone(),
                    mono_font: settings_mono_font_family(app.components().settings),
                    scroll: app.scroll_handle("theme-editor-scroll"),
                    open_select: app.editor_select().0,
                    select_origin: app.editor_select().1,
                })
            }
        }),
        ime: Rc::new({
            let owner = owner.clone();
            move |input, value, focused, cx| {
                Some(
                    owner
                        .upgrade()?
                        .read(cx)
                        .editor_ime(input, value, focused, cx),
                )
            }
        }),
        window: dispatch,
        dispatch: Rc::new(move |request, window, cx| {
            let _ = owner.update(cx, |app, cx| app.theme_editor_action(request, window, cx));
        }),
    }
}
