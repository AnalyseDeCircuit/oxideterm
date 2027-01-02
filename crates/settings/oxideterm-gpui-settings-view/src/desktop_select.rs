// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    SettingsInput, SettingsSelect,
    select_menu::{
        ExternalSelect, KnowledgeSelectInputs, SelectMenuRequest, SettingsSelectMenu,
        settings_select_popover,
    },
    surface::SettingsSurfaceHost,
    theme_picker::{SettingsThemePicker, SettingsThemePickerFrame},
};
use gpui::{
    AnyElement, App, Context, Entity, KeyDownEvent, WeakEntity, Window, WindowId, prelude::*,
};
use oxideterm_gpui_ui::select::OverlayAnchor;
use oxideterm_settings::{BackgroundStyle, PersistedSettings, RemoteShellIntegrationMode};
use std::rc::Rc;

pub struct SelectInputs<'a> {
    pub shells: &'a [oxideterm_terminal::ShellInfo],
    pub commands: &'a [oxideterm_quick_commands::QuickCommand],
    pub knowledge: KnowledgeSelectInputs<'a>,
    pub knowledge_dialog: bool,
}

pub trait SelectHost: SettingsSurfaceHost {
    fn select_id(&self) -> Option<SettingsSelect>;
    fn anchor(&self, window: WindowId, select: SettingsSelect) -> Option<OverlayAnchor>;
    fn picker(&self) -> &Entity<SettingsThemePicker>;
    fn inputs<'a>(&'a self, window: WindowId, cx: &'a App) -> SelectInputs<'a>;
    fn close_select(&mut self);
    fn apply_select(
        &mut self,
        edit: Box<dyn FnOnce(&mut PersistedSettings)>,
        cx: &mut Context<Self>,
    );
    fn apply_theme_select(
        &mut self,
        edit: Box<dyn FnOnce(&mut PersistedSettings)>,
        cx: &mut Context<Self>,
    ) {
        self.apply_select(edit, cx);
    }
    fn select_effect(&mut self, action: SelectEffect, window: &mut Window, cx: &mut Context<Self>);
    fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>);
}

pub enum SelectEffect {
    Blur,
    Focus(SettingsInput),
    Background(Box<dyn FnOnce(&mut BackgroundStyle)>),
    RemoteShell(RemoteShellIntegrationMode),
    Trigger(
        bool,
        Box<dyn FnOnce(&mut crate::terminal_triggers::TerminalTriggersSettingsState)>,
    ),
    KnowledgeCollectionScope(Option<String>),
    KnowledgeDocumentFormat(&'static str),
    MarketplaceSort(oxideterm_settings::PluginMarketplaceSort),
    CloseSemantic,
    CloseHighlight,
    ProxyAuth(crate::proxy_page::NetworkProxyAuthMode),
    CloseSftp,
}

pub fn theme_picker_bindings<H: SelectHost>(
    owner: WeakEntity<H>,
) -> (
    Rc<dyn Fn(&Window, &App) -> Option<SettingsThemePickerFrame>>,
    Rc<dyn Fn(SettingsSelect, String, &mut App)>,
) {
    let frame = Rc::new({
        let owner = owner.clone();
        move |window: &Window, cx: &App| {
            let owner = owner.upgrade()?;
            let app = owner.read(cx);
            let select = app.select_id()?;
            select.theme_target()?;
            let window_id = window.window_handle().window_id();
            let anchor = app.anchor(window_id, select)?;
            Some(SettingsThemePickerFrame {
                tokens: *app.components().tokens,
                i18n: app.components().i18n.clone(),
                width: f32::from(anchor.bounds.size.width)
                    .max(app.components().tokens.metrics.ui_select_min_width),
                select,
            })
        }
    });
    let apply = Rc::new(move |select: SettingsSelect, id, cx: &mut App| {
        let _ = owner.update(cx, |app, cx| {
            if app.select_id() == Some(select)
                && let Some(target) = select.theme_target()
            {
                app.close_select();
                app.apply_theme_select(
                    Box::new(move |settings| {
                        target.apply_for_scheme(settings, select.theme_system_dark(), id)
                    }),
                    cx,
                );
            }
        });
    });
    (frame, apply)
}

pub fn overlay<H: SelectHost>(
    host: &H,
    window: &Window,
    cx: &mut Context<H>,
) -> Option<AnyElement> {
    let open_select = host.select_id()?;
    let window_id = window.window_handle().window_id();
    let anchor = host.anchor(window_id, open_select)?;
    let tokens = host.components().tokens;
    let width = f32::from(anchor.bounds.size.width).max(tokens.metrics.ui_select_min_width);
    let popup = if open_select.theme_target().is_some() {
        host.picker().clone().into_any_element()
    } else {
        if matches!(
            open_select,
            SettingsSelect::AppearanceUiFont
                | SettingsSelect::TerminalFontFamily
                | SettingsSelect::TerminalCjkFontFamily
                | SettingsSelect::IdeFontFamily
                | SettingsSelect::IdeCjkFontFamily
        ) {
            let placeholder = host
                .components()
                .i18n
                .t("settings_view.terminal.font_search_placeholder");
            let tokens_val = *tokens;
            host.settings_state().update(cx, |state, cx| {
                state
                    .font_search
                    .sync_environment(tokens_val, placeholder, cx);
            });
        }
        let inputs = host.inputs(window_id, cx);
        let active_tab = host.settings_state().read(cx).route_snapshot().active_tab;
        let owner = cx.weak_entity();
        let dispatch = Rc::new(move |request, window: &mut Window, cx: &mut App| {
            let _ = owner.update(cx, |app, cx| handle(app, request, window, cx));
        });
        let providers = host.ai_providers();
        SettingsSelectMenu::for_settings(
            host.components(),
            host.settings_state(),
            host.connections(),
            open_select,
            inputs.shells,
            inputs.commands,
            providers.read(cx).provider_type(),
            inputs.knowledge,
            dispatch,
            cx,
        )
        .render(active_tab, open_select, width, cx)?
    };
    let owner = cx.weak_entity();
    Some(settings_select_popover(
        tokens,
        open_select,
        anchor,
        popup,
        move |window, cx| {
            let _ = owner.update(cx, |app, cx| app.dismiss(window, cx));
        },
    ))
}

fn handle<H: SelectHost>(
    app: &mut H,
    request: SelectMenuRequest,
    window: &mut Window,
    cx: &mut Context<H>,
) {
    use SelectMenuRequest::*;
    let effect = match request {
        Close => {
            app.close_select();
            return cx.notify();
        }
        AddDiscoverySource(source) => {
            app.close_select();
            app.settings_state().update(cx, |state, cx| {
                state.edit_discovery_source(*source, app.connections(), app.components().i18n, cx)
            });
            return cx.notify();
        }
        Blur => SelectEffect::Blur,
        Focus(input) => SelectEffect::Focus(input),
        Edit(edit) => return app.apply_select(edit, cx),
        Background(edit) => SelectEffect::Background(edit),
        RemoteShell(mode) => SelectEffect::RemoteShell(mode),
        Trigger(clear, edit) => SelectEffect::Trigger(clear, edit),
        KnowledgeCollectionScope(scope) => SelectEffect::KnowledgeCollectionScope(scope),
        KnowledgeDocumentFormat(format) => SelectEffect::KnowledgeDocumentFormat(format),
        External(action) => match action {
            ExternalSelect::MarketplaceSort(sort) => SelectEffect::MarketplaceSort(sort),
            ExternalSelect::ProviderType(value) => {
                app.ai_providers()
                    .update(cx, |view, cx| view.select_type(value, cx));
                return;
            }
            ExternalSelect::McpTransport(value) => {
                app.settings_state().update(cx, |state, cx| {
                    state.update_ai_mcp(|draft| draft.transport = value, cx)
                });
                return;
            }
            ExternalSelect::McpAuth(value) => {
                app.settings_state().update(cx, |state, cx| {
                    state.update_ai_mcp(|draft| draft.auth_header_mode = value, cx)
                });
                return;
            }
        },
        CloseSemantic => SelectEffect::CloseSemantic,
        CloseHighlight => SelectEffect::CloseHighlight,
        Highlight(index, edit) => {
            return app.apply_select(
                Box::new(move |settings| {
                    let _ = crate::highlight_page::HighlightEdit::Rule(index, edit).apply(settings);
                }),
                cx,
            );
        }
        HighlightPreset(rules) => {
            return app.apply_select(
                Box::new(move |settings| {
                    let _ = crate::highlight_page::HighlightEdit::Preset(rules).apply(settings);
                }),
                cx,
            );
        }
        ProxyAuth(mode) => SelectEffect::ProxyAuth(mode),
        SftpPresentation(preference) => {
            app.apply_select(
                Box::new(move |settings| settings.sftp.presentation = preference),
                cx,
            );
            if preference == oxideterm_settings::SftpPresentationPreference::Sidebar {
                return;
            }
            SelectEffect::CloseSftp
        }
    };
    app.select_effect(effect, window, cx);
}

pub fn theme_key<H: SelectHost>(host: &mut H, event: &KeyDownEvent, cx: &mut Context<H>) -> bool {
    let Some(select) = host.select_id() else {
        return false;
    };
    let Some(target) = select.theme_target() else {
        return false;
    };
    let system_dark = select.theme_system_dark();

    if event.keystroke.modifiers.platform
        || event.keystroke.modifiers.control
        || event.keystroke.modifiers.alt
    {
        return false;
    }
    match event.keystroke.key.as_str() {
        "escape" | "tab" => {
            host.close_select();
            cx.notify();
            true
        }
        "enter" | "space" | " " => {
            if let Some(id) = host.picker().read(cx).preview().map(str::to_owned) {
                host.close_select();
                host.apply_theme_select(
                    Box::new(move |settings| target.apply_for_scheme(settings, system_dark, id)),
                    cx,
                );
            }
            true
        }
        "up" | "arrowup" | "down" | "arrowdown" | "home" | "end" => {
            host.picker()
                .update(cx, |picker, cx| picker.navigate(&event.keystroke.key, cx));
            true
        }
        _ => false,
    }
}
