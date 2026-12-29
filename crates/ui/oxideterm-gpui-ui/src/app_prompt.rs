// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::button::{
    ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, button_focus_visible, button_with,
};
use crate::confirm::{
    ConfirmDialogAction, ConfirmDialogVariant, ConfirmDialogView, confirm_dialog_with_focus,
};
use crate::icons::LucideIcon;
use crate::modal::{
    MODAL_KEY_CONTEXT, TauriBackdropRole, staged_overlay_root, staged_overlay_scrim,
};
use crate::scroll::ScrollableElement;
use gpui::{
    App, AppContext as _, Context, EventEmitter, FocusHandle, Focusable, FontWeight, Global,
    IntoElement, KeyDownEvent, MouseButton, ParentElement, PromptButton, PromptHandle, PromptLevel,
    PromptResponse, Render, RenderablePromptHandle, SharedString, Styled, Window, div, point,
    prelude::*, px, rgb, rgba, svg,
};
use oxideterm_theme::ThemeTokens;

struct AppPromptState {
    tokens: ThemeTokens,
    installed: bool,
}

impl Global for AppPromptState {}

fn button_label(button: &PromptButton) -> &SharedString {
    match button {
        PromptButton::Ok(label) | PromptButton::Cancel(label) | PromptButton::Other(label) => label,
    }
}

/// Installs OxideTerm's themed GPUI prompt renderer as the active `window.prompt`
/// builder so no native OS alert dialogs appear anywhere in the application.
pub fn install_app_prompt_builder(tokens: ThemeTokens, cx: &mut App) {
    cx.set_global(AppPromptState {
        tokens,
        installed: true,
    });
    cx.set_prompt_builder(render_app_prompt);
}

/// Keeps the global prompt renderer synchronized with light/dark and theme changes.
pub fn sync_app_prompt_tokens(tokens: ThemeTokens, cx: &mut App) {
    if cx.has_global::<AppPromptState>() {
        cx.global_mut::<AppPromptState>().tokens = tokens;
    }
}

/// Restores OxideTerm's custom prompt builder after a one-shot prompt override
/// (such as `choice_dialog` or `session_log_prompt`), or resets to GPUI's default
/// when running outside the full application shell (e.g. headless unit tests).
pub fn restore_app_prompt_builder(cx: &mut App) {
    if cx
        .try_global::<AppPromptState>()
        .is_some_and(|state| state.installed)
    {
        cx.set_prompt_builder(render_app_prompt);
    } else {
        cx.reset_prompt_builder();
    }
}

fn render_app_prompt(
    level: PromptLevel,
    message: &str,
    detail: Option<&str>,
    actions: &[PromptButton],
    handle: PromptHandle,
    window: &mut Window,
    cx: &mut App,
) -> RenderablePromptHandle {
    let tokens = cx.global::<AppPromptState>().tokens;
    let cancel_index = resolve_cancel_index(actions);
    let initial_focus = if actions.len() == 2 {
        // Default keyboard focus to the safe cancel action on warning/critical prompts,
        // and to the primary confirm action on informational prompts.
        if matches!(level, PromptLevel::Warning | PromptLevel::Critical) {
            cancel_index
        } else {
            1 - cancel_index
        }
    } else {
        0
    };
    let view = cx.new(|cx| AppPromptView {
        tokens,
        level,
        message: message.to_owned(),
        detail: detail.map(str::to_owned),
        actions: actions.to_vec(),
        cancel_index,
        focused_index: initial_focus.min(actions.len().saturating_sub(1)),
        keyboard_focus: false,
        focus: cx.focus_handle(),
    });
    handle.with_view(view, window, cx)
}

fn resolve_cancel_index(actions: &[PromptButton]) -> usize {
    if let Some(idx) = actions.iter().position(PromptButton::is_cancel) {
        return idx;
    }
    match actions.len() {
        0 => 0,
        1 => 0,
        2 => 0,
        n => n - 1,
    }
}

struct AppPromptView {
    tokens: ThemeTokens,
    level: PromptLevel,
    message: String,
    detail: Option<String>,
    actions: Vec<PromptButton>,
    cancel_index: usize,
    focused_index: usize,
    keyboard_focus: bool,
    focus: FocusHandle,
}

impl EventEmitter<PromptResponse> for AppPromptView {}

impl Focusable for AppPromptView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl AppPromptView {
    fn current_tokens(&self, cx: &App) -> ThemeTokens {
        cx.try_global::<AppPromptState>()
            .map(|state| state.tokens)
            .unwrap_or(self.tokens)
    }

    fn emit_index(&mut self, index: usize, cx: &mut Context<Self>) {
        cx.emit(PromptResponse(index));
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.actions.is_empty() {
            return;
        }
        let key = event.keystroke.key.as_str();
        let shift = event.keystroke.modifiers.shift;
        match key {
            "escape" => {
                self.emit_index(self.cancel_index, cx);
                window.prevent_default();
                cx.stop_propagation();
            }
            "tab" | "arrowright" | "right" | "arrowdown" | "down" => {
                let len = self.actions.len();
                let step = if key == "tab" && shift { len - 1 } else { 1 };
                self.focused_index = (self.focused_index + step) % len;
                self.keyboard_focus = true;
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }
            "arrowleft" | "left" | "arrowup" | "up" => {
                let len = self.actions.len();
                self.focused_index = (self.focused_index + len - 1) % len;
                self.keyboard_focus = true;
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }
            "enter" | "space" | " " => {
                let target = self.focused_index.min(self.actions.len() - 1);
                self.emit_index(target, cx);
                window.prevent_default();
                cx.stop_propagation();
            }
            _ => {}
        }
    }
}

impl Render for AppPromptView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = self.current_tokens(cx);
        let theme = tokens.ui;
        let modern = tokens.is_modern_shell();
        let is_danger = matches!(self.level, PromptLevel::Warning | PromptLevel::Critical);

        // Reuse the standard 2-button confirm dialog so unsaved-close and destructive
        // prompts look identical across the entire application.
        if self.actions.len() == 2 {
            let cancel_idx = self.cancel_index.min(1);
            let confirm_idx = 1 - cancel_idx;
            let focused_action = if self.keyboard_focus {
                Some(if self.focused_index == cancel_idx {
                    ConfirmDialogAction::Cancel
                } else {
                    ConfirmDialogAction::Confirm
                })
            } else {
                None
            };
            let description = self.detail.as_ref().map(|detail| {
                div()
                    .max_h(px(160.0))
                    .overflow_y_scrollbar()
                    .child(detail.clone())
                    .into_any_element()
            });
            let dialog = confirm_dialog_with_focus(
                &tokens,
                ConfirmDialogView {
                    variant: if is_danger {
                        ConfirmDialogVariant::Danger
                    } else {
                        ConfirmDialogVariant::Default
                    },
                    title: self.message.clone().into_any_element(),
                    description,
                    cancel_label: button_label(&self.actions[cancel_idx])
                        .clone()
                        .into_any_element(),
                    confirm_label: button_label(&self.actions[confirm_idx])
                        .clone()
                        .into_any_element(),
                },
                focused_action,
                cx.listener(move |this, _, _, cx| {
                    this.emit_index(cancel_idx, cx);
                    cx.stop_propagation();
                }),
                cx.listener(move |this, _, _, cx| {
                    this.emit_index(confirm_idx, cx);
                    cx.stop_propagation();
                }),
            );
            return div()
                .size_full()
                .key_context(MODAL_KEY_CONTEXT)
                .track_focus(&self.focus)
                .on_key_down(cx.listener(Self::handle_key_down))
                .child(dialog)
                .into_any_element();
        }

        // 1-button or 3+ button prompts share the exact same OxideTerm dialog shell.
        let accent = match self.level {
            PromptLevel::Critical => theme.error,
            PromptLevel::Warning => theme.warning,
            PromptLevel::Info => theme.accent,
        };
        let icon = match self.level {
            PromptLevel::Critical | PromptLevel::Warning => LucideIcon::AlertTriangle,
            PromptLevel::Info => LucideIcon::Info,
        };
        let dialog_radius = if modern {
            tokens.radii.modern_confirm()
        } else {
            tokens.radii.lg
        };
        let dialog_border = if modern {
            if theme.is_light() {
                rgba(0x0f172a1c)
            } else {
                rgba(0xffffff22)
            }
        } else {
            rgba((theme.border << 8) | 0xcc)
        };
        let stacked = self.actions.len() > 3;
        let cancel_idx = self.cancel_index;
        let last_non_cancel = (0..self.actions.len()).rev().find(|&idx| idx != cancel_idx);

        let mut footer = div()
            .w_full()
            .px(px(20.0))
            .pb(px(20.0))
            .flex()
            .when(stacked, |row| row.flex_col().gap(px(8.0)))
            .when(!stacked, |row| row.flex_row().gap(px(8.0)));

        for (idx, action) in self.actions.iter().enumerate() {
            let is_cancel = idx == cancel_idx;
            let is_primary = !is_cancel && Some(idx) == last_non_cancel;
            let variant = if is_cancel {
                ButtonVariant::Secondary
            } else if is_primary && is_danger {
                ButtonVariant::Destructive
            } else if is_primary {
                ButtonVariant::Default
            } else {
                ButtonVariant::Secondary
            };
            let focused = self.keyboard_focus && self.focused_index == idx;
            let btn = button_focus_visible(
                &tokens,
                button_with(
                    &tokens,
                    button_label(action).to_string(),
                    ButtonOptions {
                        variant,
                        size: ButtonSize::Default,
                        radius: ButtonRadius::Md,
                        disabled: false,
                    },
                )
                .w_full()
                .when(modern, |el| {
                    el.rounded(px(tokens.radii.modern_capsule(36.0)))
                }),
                focused,
            )
            .id(("app-prompt-action", idx))
            .when(!stacked, |el| el.flex_1().min_w_0())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.emit_index(idx, cx);
                    cx.stop_propagation();
                }),
            );
            footer = footer.child(btn);
        }

        let card =
            crate::surface::material_surface(&tokens, div(), crate::surface::MaterialRole::Dialog)
                .id("app-prompt-dialog")
                .role(gpui::Role::Dialog)
                .w(px(if self.actions.len() == 3 {
                    440.0
                } else {
                    384.0
                }))
                .rounded(px(dialog_radius))
                .overflow_hidden()
                .when(modern, |card| card.clip_rounded())
                .border_1()
                .border_color(dialog_border)
                .shadow(crate::surface::theme_overlay_shadow(&tokens))
                .flex()
                .flex_col()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(10.0))
                        .px(px(22.0))
                        .pt(px(24.0))
                        .pb(px(18.0))
                        .child(
                            div()
                                .size(px(40.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .bg(rgba((accent << 8) | 0x1a))
                                .child(
                                    svg()
                                        .path(icon.path())
                                        .size(px(20.0))
                                        .text_color(rgb(accent)),
                                ),
                        )
                        .child(
                            div()
                                .text_align(gpui::TextAlign::Center)
                                .text_size(px(tokens.metrics.ui_text_sm + 1.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme.text_heading))
                                .child(self.message.clone()),
                        )
                        .when_some(self.detail.as_ref(), |body, detail| {
                            body.child(
                                div()
                                    .id("app-prompt-detail")
                                    .w_full()
                                    .max_h(px(160.0))
                                    .overflow_y_scrollbar()
                                    .text_align(gpui::TextAlign::Center)
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .text_color(rgb(theme.text_muted))
                                    .child(detail.clone()),
                            )
                        }),
                )
                .child(footer);

        div()
            .size_full()
            .key_context(MODAL_KEY_CONTEXT)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(
                staged_overlay_root()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.emit_index(cancel_idx, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .child(staged_overlay_scrim(
                        &tokens,
                        "app-prompt-scrim",
                        TauriBackdropRole::Dialog,
                        true,
                    ))
                    .child(crate::motion::zoom_fade_y(
                        &tokens,
                        "app-prompt-card",
                        div().child(card),
                        8.0,
                        0.95,
                        point(0.5, 0.5),
                        crate::motion::MotionDuration::Control,
                        true,
                    )),
            )
            .into_any_element()
    }
}
