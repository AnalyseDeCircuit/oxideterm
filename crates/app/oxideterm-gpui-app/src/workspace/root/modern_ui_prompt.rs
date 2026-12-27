// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::super::*;
use oxideterm_gpui_shell::style_prompt::{ModernUiPromptHandlers, render_modern_ui_prompt};
use oxideterm_settings::UiStyle;
use oxideterm_theme::UiShellStyle;

impl WorkspaceApp {
    pub(in crate::workspace) fn should_open_modern_ui_prompt(
        settings: &oxideterm_settings::PersistedSettings,
        version_migration_open: bool,
    ) -> bool {
        settings.onboarding_completed
            && !settings.modern_ui_prompt_dismissed
            && settings.appearance.ui_style == UiStyle::Classic
            && !version_migration_open
    }

    pub(in crate::workspace) fn open_modern_ui_prompt_from_palette(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        if self.onboarding_disclaimer_locked() {
            return;
        }
        self.prepare_modal_interaction_boundary(cx);
        self.modern_ui_prompt_initial_style = self.settings_store.settings().appearance.ui_style;
        self.modern_ui_prompt_open = true;
        self.needs_active_pane_focus = false;
        cx.notify();
    }

    pub(in crate::workspace) fn modern_ui_prompt_visible(&self) -> bool {
        self.modern_ui_prompt_open
            && !self.app_lock.locked
            && !self.onboarding.open
            && !self.version_migration.open
    }

    pub(in crate::workspace) fn preview_modern_ui_prompt_style(
        &mut self,
        style: UiStyle,
        cx: &mut Context<Self>,
    ) {
        if !self.modern_ui_prompt_open
            || self.settings_store.settings().appearance.ui_style == style
        {
            return;
        }
        let previous = self.settings_store.snapshot();
        self.settings_store.settings_mut().appearance.ui_style = style;
        let next = self.settings_store.snapshot();
        self.apply_loaded_settings_to_runtime(&previous, &next, cx);
        cx.refresh_windows();
        cx.notify();
    }

    pub(in crate::workspace) fn finish_modern_ui_prompt(
        &mut self,
        chosen: UiStyle,
        cx: &mut Context<Self>,
    ) {
        if !self.modern_ui_prompt_open {
            return;
        }
        self.modern_ui_prompt_open = false;
        self.edit_settings(
            |settings| {
                settings.appearance.ui_style = chosen;
                settings.modern_ui_prompt_dismissed = true;
            },
            cx,
        );
        cx.refresh_windows();
    }

    pub(in crate::workspace) fn handle_modern_ui_prompt_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.modern_ui_prompt_visible() {
            return false;
        }
        match event.keystroke.key.as_str() {
            "escape" => {
                self.finish_modern_ui_prompt(self.modern_ui_prompt_initial_style, cx);
                true
            }
            "enter" => {
                let current = self.settings_store.settings().appearance.ui_style;
                self.finish_modern_ui_prompt(current, cx);
                true
            }
            "left" => {
                self.preview_modern_ui_prompt_style(UiStyle::Classic, cx);
                true
            }
            "right" => {
                self.preview_modern_ui_prompt_style(UiStyle::Modern, cx);
                true
            }
            _ => false,
        }
    }

    pub(in crate::workspace) fn render_modern_ui_prompt_modal(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let preview_style = match self.settings_store.settings().appearance.ui_style {
            UiStyle::Classic => UiShellStyle::Classic,
            UiStyle::Modern => UiShellStyle::Modern,
        };
        render_modern_ui_prompt(
            &self.tokens,
            &self.i18n,
            preview_style,
            ModernUiPromptHandlers {
                on_select_classic: Box::new(cx.listener(|this, _, _, cx| {
                    this.preview_modern_ui_prompt_style(UiStyle::Classic, cx);
                })),
                on_select_modern: Box::new(cx.listener(|this, _, _, cx| {
                    this.preview_modern_ui_prompt_style(UiStyle::Modern, cx);
                })),
                on_keep_classic: Box::new(cx.listener(|this, _, _, cx| {
                    this.finish_modern_ui_prompt(UiStyle::Classic, cx);
                })),
                on_use_modern: Box::new(cx.listener(|this, _, _, cx| {
                    this.finish_modern_ui_prompt(UiStyle::Modern, cx);
                })),
                on_dismiss: Box::new(cx.listener(|this, _, _, cx| {
                    this.finish_modern_ui_prompt(this.modern_ui_prompt_initial_style, cx);
                })),
            },
        )
    }
}
