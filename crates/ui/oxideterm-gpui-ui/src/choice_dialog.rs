use gpui::{
    App, AppContext as _, Context, EventEmitter, FocusHandle, Focusable, FontWeight, IntoElement,
    MouseButton, ParentElement, PromptButton, PromptLevel, PromptResponse, Render, ScrollHandle,
    Styled, Window, div, prelude::*, px, rgb, rgba,
};
use oxideterm_theme::ThemeTokens;

use crate::button::{
    ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, button_focus_visible, button_with,
};
use crate::modal::{
    MODAL_KEY_CONTEXT, TauriBackdropRole, dialog_content, dialog_title, staged_overlay_root,
    staged_overlay_scrim,
};
use crate::radio_group::{radio_group, radio_group_item};

const CHOICE_DIALOG_WIDTH: f32 = 400.0;

pub struct ChoiceDialog {
    pub title: String,
    pub description: Option<String>,
    pub choices: Vec<String>,
    pub cancel: String,
    pub confirm: String,
}

/// Uses GPUI's window-owned prompt lifetime and focus restoration with our dialog components.
pub fn choice_dialog(
    tokens: ThemeTokens,
    dialog: ChoiceDialog,
    window: &mut Window,
    cx: &mut App,
) -> impl Future<Output = Option<usize>> + use<> {
    show_choice_dialog(tokens, dialog, window, cx).0
}

/// Leave an existing prompt undisturbed. The dismiss callback addresses only this prompt view.
pub fn try_cancellable_choice_dialog(
    tokens: ThemeTokens,
    dialog: ChoiceDialog,
    window: &mut Window,
    cx: &mut App,
) -> Option<(
    impl Future<Output = Option<usize>> + use<>,
    impl FnOnce(&mut App) + use<>,
)> {
    (!window.has_pending_prompt()).then(|| show_choice_dialog(tokens, dialog, window, cx))
}

fn show_choice_dialog(
    tokens: ThemeTokens,
    dialog: ChoiceDialog,
    window: &mut Window,
    cx: &mut App,
) -> (
    impl Future<Output = Option<usize>> + use<>,
    impl FnOnce(&mut App) + use<>,
) {
    let count = dialog.choices.len();
    let mut actions: Vec<_> = dialog.choices.into_iter().map(PromptButton::new).collect();
    actions.push(PromptButton::cancel(dialog.cancel));
    let view = cx.new(|cx| ChoiceDialogView {
        tokens,
        title: dialog.title.clone(),
        description: dialog.description.clone(),
        actions: actions.clone(),
        focus: cx.focus_handle(),
        selected: 0,
        scroll: ScrollHandle::new(),
        focused_control: ChoiceFocus::Options,
        keyboard_focus: false,
        confirm: dialog.confirm,
    });
    let owner = view.downgrade();
    // Build synchronously, then restore the platform builder so unrelated system
    // prompts keep their existing behavior. The rendered view belongs to this window.
    cx.set_prompt_builder(move |_, _, _, _, handle, window, cx| {
        handle.with_view(view.clone(), window, cx)
    });
    let response = window.prompt(
        PromptLevel::Info,
        &dialog.title,
        dialog.description.as_deref(),
        &actions,
        cx,
    );
    cx.reset_prompt_builder();
    (
        async move { response.await.ok().filter(|index| *index < count) },
        move |cx| {
            let _ = owner.update(cx, |_, cx| cx.emit(PromptResponse(count)));
        },
    )
}

struct ChoiceDialogView {
    tokens: ThemeTokens,
    title: String,
    description: Option<String>,
    actions: Vec<PromptButton>,
    focus: FocusHandle,
    selected: usize,
    scroll: ScrollHandle,
    keyboard_focus: bool,
    focused_control: ChoiceFocus,
    confirm: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChoiceFocus {
    Options,
    Cancel,
    Confirm,
}

impl EventEmitter<PromptResponse> for ChoiceDialogView {}

impl Focusable for ChoiceDialogView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ChoiceDialogView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = &self.tokens;
        let theme = tokens.ui;
        let mut options = radio_group(tokens)
            .w_full()
            .gap(px(8.0))
            .text_align(gpui::TextAlign::Left);
        let cancel_index = self.actions.len() - 1;
        for (index, action) in self.actions.iter().take(cancel_index).enumerate() {
            let selected = self.selected == index;
            let row = div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(10.0))
                .px(px(14.0))
                .py(px(11.0))
                .rounded(px(tokens.radii.md))
                .border_1()
                .cursor_pointer()
                .when(selected, |row| {
                    row.bg(rgba((theme.accent << 8) | 0x1a))
                        .border_color(rgba((theme.accent << 8) | 0x80))
                })
                .when(!selected, |row| {
                    row.bg(rgba((theme.bg_panel << 8) | 0x2e))
                        .border_color(rgba((theme.border << 8) | 0x66))
                        .hover(move |row| {
                            row.bg(rgb(theme.bg_hover)).border_color(rgb(theme.border))
                        })
                })
                .child(radio_group_item(tokens, selected, false).flex_none())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(tokens.metrics.ui_text_sm))
                        .line_height(px(tokens.metrics.ui_text_sm * 1.35))
                        .when(selected, |label| {
                            label
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(theme.text_heading))
                        })
                        .when(!selected, |label| label.text_color(rgb(theme.text)))
                        .child(action.label().clone()),
                );
            options = options.child(
                button_focus_visible(
                    tokens,
                    row,
                    self.keyboard_focus && self.focused_control == ChoiceFocus::Options && selected,
                )
                .id(("choice-dialog-option", index))
                .debug_selector(move || format!("choice-option-{index}"))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.selected = index;
                        this.focused_control = ChoiceFocus::Options;
                        this.keyboard_focus = false;
                        cx.notify();
                        cx.stop_propagation();
                    }),
                ),
            );
        }
        // Compact unified card layout avoids the fragmented three-band divider look
        // when description is absent on short two-choice prompts.
        let form = dialog_content(tokens)
            .id("choice-dialog-card")
            .w(px(CHOICE_DIALOG_WIDTH))
            .max_h(px(520.0))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .px(px(20.0))
                    .pt(px(20.0))
                    .pb(px(12.0))
                    .child(dialog_title(tokens, self.title.clone()))
                    .when_some(self.description.clone(), |header, description| {
                        header.child(
                            div()
                                .text_size(px(tokens.metrics.ui_text_sm))
                                .line_height(px(tokens.metrics.ui_text_sm * 1.45))
                                .text_color(rgb(theme.text_muted))
                                .child(description),
                        )
                    }),
            )
            .child(
                options
                    .id("choice-dialog-body")
                    .debug_selector(|| "choice-options-viewport".into())
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(px(20.0))
                    .py(px(4.0)),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.0))
                    .px(px(20.0))
                    .pt(px(16.0))
                    .pb(px(20.0))
                    .child(
                        button_focus_visible(
                            tokens,
                            button_with(
                                tokens,
                                self.actions[cancel_index].label().to_string(),
                                ButtonOptions {
                                    variant: ButtonVariant::Outline,
                                    size: ButtonSize::Default,
                                    radius: ButtonRadius::Md,
                                    disabled: false,
                                },
                            ),
                            self.keyboard_focus && self.focused_control == ChoiceFocus::Cancel,
                        )
                        .id("choice-dialog-cancel")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                cx.emit(PromptResponse(cancel_index));
                                cx.stop_propagation();
                            }),
                        ),
                    )
                    .child(
                        button_focus_visible(
                            tokens,
                            button_with(
                                tokens,
                                self.confirm.clone(),
                                ButtonOptions {
                                    variant: ButtonVariant::Default,
                                    size: ButtonSize::Default,
                                    radius: ButtonRadius::Md,
                                    disabled: false,
                                },
                            ),
                            self.keyboard_focus && self.focused_control == ChoiceFocus::Confirm,
                        )
                        .id("choice-dialog-confirm")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.emit(PromptResponse(this.selected));
                                cx.stop_propagation();
                            }),
                        ),
                    ),
            );
        let dialog = staged_overlay_root()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_, _, _, cx| {
                    cx.emit(PromptResponse(cancel_index));
                    cx.stop_propagation();
                }),
            )
            .child(staged_overlay_scrim(
                tokens,
                "choice-dialog-scrim",
                TauriBackdropRole::Dialog,
                true,
            ))
            .child(crate::motion::zoom_fade_in_y(
                tokens,
                "choice-dialog",
                div().child(form),
                8.0,
                0.95,
                gpui::point(0.5, 0.5),
                crate::motion::MotionDuration::Control,
            ));
        div()
            .size_full()
            .font_family(crate::tauri_ui_font_family(tokens.metrics.font_family))
            .text_size(px(tokens.metrics.ui_text_sm))
            .text_color(rgb(tokens.ui.text))
            .track_focus(&self.focus)
            .key_context(MODAL_KEY_CONTEXT)
            .capture_key_down(
                cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                    let previous = this.selected;
                    match event.keystroke.key.as_str() {
                        "escape" => cx.emit(PromptResponse(cancel_index)),
                        "enter" => cx.emit(PromptResponse(
                            if this.focused_control == ChoiceFocus::Cancel {
                                cancel_index
                            } else {
                                this.selected
                            },
                        )),
                        "space" | " " if this.focused_control != ChoiceFocus::Options => {
                            cx.emit(PromptResponse(
                                if this.focused_control == ChoiceFocus::Cancel {
                                    cancel_index
                                } else {
                                    this.selected
                                },
                            ));
                        }
                        "tab" => {
                            this.focused_control =
                                match (this.focused_control, event.keystroke.modifiers.shift) {
                                    (ChoiceFocus::Options, false)
                                    | (ChoiceFocus::Confirm, true) => ChoiceFocus::Cancel,
                                    (ChoiceFocus::Cancel, false) | (ChoiceFocus::Options, true) => {
                                        ChoiceFocus::Confirm
                                    }
                                    _ => ChoiceFocus::Options,
                                }
                        }
                        "down" | "right"
                            if this.focused_control == ChoiceFocus::Options && cancel_index > 0 =>
                        {
                            this.selected = (this.selected + 1) % cancel_index
                        }
                        "up" | "left"
                            if this.focused_control == ChoiceFocus::Options && cancel_index > 0 =>
                        {
                            this.selected = (this.selected + cancel_index - 1) % cancel_index
                        }
                        "home" if this.focused_control == ChoiceFocus::Options => this.selected = 0,
                        "end" if this.focused_control == ChoiceFocus::Options => {
                            this.selected = cancel_index.saturating_sub(1)
                        }
                        _ => {}
                    }
                    if this.selected != previous {
                        this.scroll.scroll_to_item(this.selected);
                    }
                    this.keyboard_focus = true;
                    window.prevent_default();
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_key_up(|_, _, cx| cx.stop_propagation())
            .on_modifiers_changed(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .on_mouse_move(|_, _, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
            .child(dialog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    async fn public_mcp_account_choice_preserves_other_prompts_and_cancels_its_own(
        cx: &mut gpui::TestAppContext,
    ) {
        let window: gpui::AnyWindowHandle = cx.add_window(|_, _| gpui::EmptyView).into();
        let dialog = || ChoiceDialog {
            title: "Choose an account".into(),
            description: None,
            choices: (0..30).map(|index| format!("Account {index}")).collect(),
            cancel: "Cancel".into(),
            confirm: "Select".into(),
        };
        let tokens = oxideterm_theme::default_tokens();
        let native = window
            .update(cx, |_, window, cx| {
                let native = window.prompt(PromptLevel::Info, "Existing work", None, &["Keep"], cx);
                assert!(try_cancellable_choice_dialog(tokens, dialog(), window, cx).is_none());
                native
            })
            .unwrap();
        cx.simulate_prompt_answer("Keep");
        assert_eq!(native.await.unwrap(), 0);

        let (response, dismiss) = window
            .update(cx, |_, window, cx| {
                try_cancellable_choice_dialog(tokens, dialog(), window, cx).unwrap()
            })
            .unwrap();
        cx.update(dismiss);
        assert_eq!(response.await, None);
        let next = window
            .update(cx, |_, window, cx| {
                let (_, stale_dismiss) =
                    try_cancellable_choice_dialog(tokens, dialog(), window, cx).unwrap();
                window.draw(cx).clear(cx);
                let next = choice_dialog(tokens, dialog(), window, cx);
                stale_dismiss(cx);
                next
            })
            .unwrap();
        window
            .update(cx, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        let mut view = gpui::VisualTestContext::from_window(window, cx);
        let viewport = view.debug_bounds("choice-options-viewport").unwrap();
        assert!(
            view.debug_bounds("choice-option-29")
                .is_none_or(|last| last.bottom() > viewport.bottom())
        );
        cx.simulate_keystrokes(window, "end");
        view.update(|window, cx| window.draw(cx).clear(cx));
        let viewport = view.debug_bounds("choice-options-viewport").unwrap();
        let last = view.debug_bounds("choice-option-29").unwrap();
        assert!(last.top() >= viewport.top() && last.bottom() <= viewport.bottom());
        cx.simulate_keystrokes(window, "enter");
        assert_eq!(next.await, Some(29));
    }
}
