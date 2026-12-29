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
use crate::radio_group::{radio_group, radio_group_item_animated};

const CHOICE_DIALOG_WIDTH: f32 = 400.0;

pub struct ChoiceDialog {
    pub title: String,
    pub description: Option<String>,
    pub choices: Vec<String>,
    pub cancel: String,
    pub confirm: String,
}

/// An unavailable choice stays visible with its explanation.
pub struct ChoiceIssue {
    pub index: usize,
    pub message: String,
    pub details: Option<ChoiceDetails>,
}

pub struct ChoiceDetails {
    pub text: String,
    pub expand: String,
    pub collapse: String,
}

/// The window owns the prompt. Updates must never touch a replacement prompt.
pub struct ChoiceDialogHandle(gpui::WeakEntity<ChoiceDialogView>);

impl ChoiceDialogHandle {
    pub fn set_issue(&self, issue: Option<ChoiceIssue>, cx: &mut App) {
        let _ = self.0.update(cx, |view, cx| {
            if issue.is_none() && view.issue.is_none() {
                return;
            }
            let disabled = issue.as_ref().map(|i| i.index);
            if Some(view.selected) == disabled {
                let count = view.actions.len() - 1;
                view.selected = (0..count).find(|i| Some(*i) != disabled).unwrap_or(count);
            }
            if disabled != view.issue.as_ref().map(|i| i.index)
                || issue.as_ref().is_none_or(|i| i.details.is_none())
            {
                view.expanded = false;
            }
            view.issue = issue;
            if !view.controls().contains(&view.focused_control) {
                // A second Enter after recovery must not confirm the fallback choice.
                view.focused_control = ChoiceFocus::Idle;
            }
            cx.notify();
        });
    }

    pub fn dismiss(&self, cx: &mut App) {
        let _ = self.0.update(cx, |view, cx| {
            cx.emit(PromptResponse(view.actions.len() - 1))
        });
    }
}

/// Uses GPUI's window-owned prompt lifetime and focus restoration with our dialog components.
pub fn choice_dialog(
    tokens: ThemeTokens,
    dialog: ChoiceDialog,
    window: &mut Window,
    cx: &mut App,
) -> impl Future<Output = Option<usize>> + use<> {
    choice_dialog_with_issue(tokens, dialog, None, window, cx).0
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
    (!window.has_pending_prompt()).then(|| {
        let (response, handle) = choice_dialog_with_issue(tokens, dialog, None, window, cx);
        (response, move |cx: &mut App| handle.dismiss(cx))
    })
}

pub fn choice_dialog_with_issue(
    tokens: ThemeTokens,
    dialog: ChoiceDialog,
    issue: Option<ChoiceIssue>,
    window: &mut Window,
    cx: &mut App,
) -> (
    impl Future<Output = Option<usize>> + use<>,
    ChoiceDialogHandle,
) {
    let count = dialog.choices.len();
    let mut actions: Vec<_> = dialog.choices.into_iter().map(PromptButton::new).collect();
    let disabled = issue.as_ref().map(|i| i.index);
    let selected = (0..count).find(|i| Some(*i) != disabled).unwrap_or(count);
    actions.push(PromptButton::cancel(dialog.cancel));
    let view = cx.new(|cx| ChoiceDialogView {
        tokens,
        title: dialog.title.clone(),
        description: dialog.description.clone(),
        actions: actions.clone(),
        focus: cx.focus_handle(),
        selected,
        issue,
        expanded: false,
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
    crate::app_prompt::restore_app_prompt_builder(cx);
    (
        async move { response.await.ok().filter(|index| *index < count) },
        ChoiceDialogHandle(owner),
    )
}

struct ChoiceDialogView {
    tokens: ThemeTokens,
    title: String,
    description: Option<String>,
    actions: Vec<PromptButton>,
    focus: FocusHandle,
    selected: usize,
    issue: Option<ChoiceIssue>,
    expanded: bool,
    scroll: ScrollHandle,
    keyboard_focus: bool,
    focused_control: ChoiceFocus,
    confirm: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChoiceFocus {
    Idle,
    Options,
    Details,
    Cancel,
    Confirm,
}

impl ChoiceDialogView {
    fn controls(&self) -> &'static [ChoiceFocus] {
        use ChoiceFocus::*;
        if self.issue.as_ref().is_some_and(|i| i.details.is_some()) {
            &[Options, Details, Cancel, Confirm]
        } else {
            &[Options, Cancel, Confirm]
        }
    }

    fn issue_controls(&self, issue: &ChoiceIssue, cx: &mut Context<Self>) -> gpui::Div {
        let tokens = &self.tokens;
        let link = |label: &str| {
            button_focus_visible(
                tokens,
                button_with(
                    tokens,
                    label.to_owned(),
                    ButtonOptions {
                        variant: ButtonVariant::Link,
                        size: ButtonSize::Sm,
                        ..Default::default()
                    },
                )
                .h_auto()
                .min_h(px(tokens.metrics.ui_text_sm * 1.35))
                .px(px(tokens.spacing.one))
                .max_w_full()
                .min_w_0()
                .whitespace_normal()
                .text_color(rgb(tokens.ui.accent))
                .hover(|button| button.underline()),
                self.keyboard_focus && self.focused_control == ChoiceFocus::Details,
            )
        };
        // Let translated text and actions wrap inside the option's own border.
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(tokens.spacing.one))
            .text_size(px(tokens.metrics.ui_text_xs))
            .line_height(px(tokens.metrics.ui_text_xs * 1.35))
            .child(
                div()
                    .debug_selector(|| "choice-issue-message".into())
                    .flex_auto()
                    .min_w_0()
                    .max_w_full()
                    .whitespace_normal()
                    .text_color(rgb(tokens.ui.text_muted))
                    .child(issue.message.clone()),
            )
            .when_some(issue.details.as_ref(), |row, details| {
                let label = if self.expanded {
                    &details.collapse
                } else {
                    &details.expand
                };
                let details_view = cx.entity().clone();
                row.child(
                    link(label)
                        .id("choice-details")
                        .role(gpui::Role::Button)
                        .aria_label(label.to_owned())
                        .aria_expanded(self.expanded)
                        .debug_selector(|| "choice-details".into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.focused_control = ChoiceFocus::Details;
                            this.keyboard_focus = false;
                            this.expanded = !this.expanded;
                            cx.stop_propagation();
                            cx.notify();
                        }))
                        .on_a11y_action(gpui::AccessibleAction::Click, move |_, _, cx| {
                            details_view.update(cx, |this, cx| {
                                this.focused_control = ChoiceFocus::Details;
                                this.expanded = !this.expanded;
                                cx.notify();
                            });
                        }),
                )
            })
    }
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
        let modern = tokens.is_modern_shell();
        let mut options = radio_group(tokens)
            .when(self.issue.is_some(), |group| group.grid_cols(1))
            .w_full()
            .gap(px(8.0))
            .text_align(gpui::TextAlign::Left);
        let cancel_index = self.actions.len() - 1;
        let count = cancel_index;
        for (index, action) in self.actions.iter().take(count).enumerate() {
            let issue = self.issue.as_ref().filter(|i| i.index == index);
            let disabled = issue.is_some();
            let selected = self.selected == index;
            let row = div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(10.0))
                .px(px(14.0))
                .py(px(11.0))
                .rounded(px(if modern {
                    tokens.radii.modern_scaled(12.0, 18.0)
                } else {
                    tokens.radii.md
                }))
                .border_1()
                .when(!disabled, |row| row.cursor_pointer())
                .when(selected, |row| {
                    row.bg(rgba(
                        (theme.accent << 8)
                            | if modern {
                                if theme.is_light() { 0x16 } else { 0x22 }
                            } else {
                                0x1a
                            },
                    ))
                    .border_color(rgba((theme.accent << 8) | 0x80))
                    .when(modern, |row| {
                        row.shadow(crate::surface::modern_control_shadow(tokens))
                    })
                })
                .when(!selected, |row| {
                    let idle_bg = if modern {
                        crate::surface::control_soft_fill_color(tokens)
                    } else {
                        rgba((theme.bg_panel << 8) | 0x2e)
                    };
                    let idle_border = if modern {
                        crate::surface::control_border_color(tokens)
                    } else {
                        rgba((theme.border << 8) | 0x66)
                    };
                    let hover_bg = if modern {
                        crate::surface::control_soft_hover_color(tokens)
                    } else {
                        rgb(theme.bg_hover)
                    };
                    let hover_border = if modern {
                        crate::surface::control_hover_border_color(tokens)
                    } else {
                        rgb(theme.border)
                    };
                    row.bg(idle_bg)
                        .border_color(idle_border)
                        .when(!disabled, |row| {
                            row.hover(move |row| row.bg(hover_bg).border_color(hover_border))
                        })
                })
                .child(
                    radio_group_item_animated(
                        tokens,
                        ("choice-dialog-radio", index),
                        selected,
                        disabled,
                    )
                    .flex_none(),
                )
                .child(
                    div()
                        .when(!disabled, |label| label.flex_1())
                        .when(disabled, |label| label.flex_none().opacity(0.5))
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
                )
                .when_some(issue, |row, issue| {
                    row.child(self.issue_controls(issue, cx))
                });
            let option_view = cx.entity().clone();
            options = options.child(
                button_focus_visible(
                    tokens,
                    row,
                    self.keyboard_focus && self.focused_control == ChoiceFocus::Options && selected,
                )
                .id(("choice-dialog-option", index))
                .role(gpui::Role::RadioButton)
                .aria_label(action.label().clone())
                .aria_toggled(if selected {
                    gpui::Toggled::True
                } else {
                    gpui::Toggled::False
                })
                .aria_position_in_set(index + 1)
                .aria_size_of_set(count)
                .debug_selector(move || format!("choice-option-{index}"))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        if this.issue.as_ref().is_some_and(|i| i.index == index) {
                            return;
                        }
                        this.selected = index;
                        this.focused_control = ChoiceFocus::Options;
                        this.keyboard_focus = false;
                        cx.notify();
                        cx.stop_propagation();
                    }),
                )
                .on_a11y_action(gpui::AccessibleAction::Click, move |_, _, cx| {
                    option_view.update(cx, |this, cx| {
                        if this.issue.as_ref().is_some_and(|i| i.index == index) {
                            return;
                        }
                        this.selected = index;
                        this.focused_control = ChoiceFocus::Options;
                        cx.notify();
                    });
                }),
            );
            if self.expanded
                && let Some(details) = issue.and_then(|i| i.details.as_ref())
            {
                options = options.child(
                    div()
                        .debug_selector(|| "choice-issue-details".into())
                        .w_full()
                        .min_w_0()
                        .whitespace_normal()
                        .text_color(rgb(theme.text_muted))
                        .child(details.text.clone()),
                );
            }
        }
        // Compact unified card layout avoids the fragmented three-band divider look
        // when description is absent on short two-choice prompts.
        let form = dialog_content(tokens)
            .id("choice-dialog-card")
            .role(gpui::Role::Dialog)
            .aria_label(self.title.clone())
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
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        options
                            .id("choice-dialog-body")
                            .role(gpui::Role::RadioGroup)
                            .debug_selector(|| "choice-options-viewport".into())
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .px(px(20.0))
                            .py(px(4.0)),
                    )
                    .child(
                        crate::scroll::Scrollbar::new(&self.scroll).id("choice-dialog-scrollbar"),
                    ),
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
                            )
                            .when(modern, |btn| {
                                btn.rounded(px(tokens
                                    .radii
                                    .modern_capsule(tokens.metrics.ui_button_default_height)))
                            }),
                            self.keyboard_focus && self.focused_control == ChoiceFocus::Cancel,
                        )
                        .id("choice-dialog-cancel")
                        .role(gpui::Role::Button)
                        .aria_label(self.actions[cancel_index].label().clone())
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |_, _, _, cx| {
                                cx.emit(PromptResponse(cancel_index));
                                cx.stop_propagation();
                            }),
                        )
                        .on_a11y_action(gpui::AccessibleAction::Click, {
                            let view = cx.entity().clone();
                            move |_, _, cx| {
                                view.update(cx, |_, cx| {
                                    cx.emit(PromptResponse(cancel_index));
                                });
                            }
                        }),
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
                            )
                            .when(modern, |btn| {
                                btn.rounded(px(tokens
                                    .radii
                                    .modern_capsule(tokens.metrics.ui_button_default_height)))
                            }),
                            self.keyboard_focus && self.focused_control == ChoiceFocus::Confirm,
                        )
                        .id("choice-dialog-confirm")
                        .role(gpui::Role::Button)
                        .aria_label(self.confirm.clone())
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                cx.emit(PromptResponse(this.selected));
                                cx.stop_propagation();
                            }),
                        )
                        .on_a11y_action(gpui::AccessibleAction::Click, {
                            let view = cx.entity().clone();
                            move |_, _, cx| {
                                view.update(cx, |this, cx| {
                                    cx.emit(PromptResponse(this.selected));
                                });
                            }
                        }),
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
                        "enter" | "space" | " "
                            if event.keystroke.key == "enter"
                                || this.focused_control != ChoiceFocus::Options =>
                        {
                            match this.focused_control {
                                ChoiceFocus::Idle => {}
                                ChoiceFocus::Details => this.expanded = !this.expanded,
                                ChoiceFocus::Cancel => cx.emit(PromptResponse(cancel_index)),
                                _ => cx.emit(PromptResponse(this.selected)),
                            }
                        }
                        "tab" => {
                            let controls = this.controls();
                            let current = controls
                                .iter()
                                .position(|c| *c == this.focused_control)
                                .unwrap_or(0);
                            let step = if event.keystroke.modifiers.shift {
                                controls.len() - 1
                            } else {
                                1
                            };
                            this.focused_control = controls[(current + step) % controls.len()];
                        }
                        key if matches!(
                            this.focused_control,
                            ChoiceFocus::Options | ChoiceFocus::Idle
                        ) && count > 0 =>
                        {
                            let mut enabled = (0..count).filter(|&index| {
                                !this.issue.as_ref().is_some_and(|i| i.index == index)
                            });
                            let next = match key {
                                "down" | "right" => enabled
                                    .clone()
                                    .find(|&i| i > previous)
                                    .or_else(|| enabled.next()),
                                "up" | "left" => enabled
                                    .clone()
                                    .rfind(|&i| i < previous)
                                    .or_else(|| enabled.next_back()),
                                "home" => enabled.next(),
                                "end" => enabled.next_back(),
                                _ => None,
                            };
                            if let Some(next) = next {
                                this.selected = next;
                                this.focused_control = ChoiceFocus::Options;
                            }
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
    async fn disabled_access_keeps_sftp_available_and_details_accessible(
        cx: &mut gpui::TestAppContext,
    ) {
        let window: gpui::AnyWindowHandle = cx.add_window(|_, _| gpui::EmptyView).into();
        let issue = || ChoiceIssue {
            index: 1,
            message: "SSH 通道探测失败".into(),
            details: Some(ChoiceDetails {
                text: "Timeout".into(),
                expand: "查看详情".into(),
                collapse: "收起详情".into(),
            }),
        };
        let show = |initial, cx: &mut gpui::TestAppContext| {
            window
                .update(cx, |_, window, cx| {
                    let response = choice_dialog_with_issue(
                        oxideterm_theme::default_tokens(),
                        ChoiceDialog {
                            title: "Access".into(),
                            description: None,
                            choices: vec!["SFTP".into(), "SSH".into()],
                            cancel: "Cancel".into(),
                            confirm: "Select".into(),
                        },
                        initial,
                        window,
                        cx,
                    );
                    window.draw(cx).clear(cx);
                    response
                })
                .unwrap()
        };
        let (access, _) = show(Some(issue()), cx);
        cx.simulate_keystrokes(window, "down enter");
        assert_eq!(access.await, Some(0));
        let (access, dialog) = show(None, cx);
        cx.simulate_keystrokes(window, "down");
        cx.update(|cx| dialog.set_issue(Some(issue()), cx));
        cx.simulate_keystrokes(window, "enter");
        assert_eq!(access.await, Some(0));
        let (access, dialog) = show(Some(issue()), cx);
        let mut view = gpui::VisualTestContext::from_window(window, cx);
        let row = view.debug_bounds("choice-option-1").unwrap();
        let message = view.debug_bounds("choice-issue-message").unwrap();
        let details = view.debug_bounds("choice-details").unwrap();
        assert!(message.right() <= details.left());
        for child in [message, details] {
            assert!(child.left() >= row.left() && child.right() <= row.right());
            assert!(child.top() <= row.center().y && child.bottom() >= row.center().y);
        }
        assert!(view.debug_bounds("choice-issue-details").is_none());
        cx.simulate_keystrokes(window, "tab enter");
        view.update(|window, cx| window.draw(cx).clear(cx));
        assert!(view.debug_bounds("choice-issue-details").is_some());
        view.update(|window, cx| {
            assert!(window.has_pending_prompt());
            dialog.set_issue(
                Some(ChoiceIssue {
                    index: 1,
                    message: "正在探测 SSH 通道…".into(),
                    details: None,
                }),
                cx,
            );
            window.draw(cx).clear(cx);
        });
        assert!(view.debug_bounds("choice-issue-details").is_none());
        assert!(view.debug_bounds("choice-details").is_none());
        cx.simulate_keystrokes(window, "enter");
        view.update(|window, cx| {
            assert!(window.has_pending_prompt());
            let mut long = issue();
            long.message = "The remote command channel could not be established before the connection timed out.".into();
            dialog.set_issue(Some(long), cx);
            window.draw(cx).clear(cx);
        });
        let wrapped = view.debug_bounds("choice-option-1").unwrap();
        assert_eq!(wrapped.size.width, row.size.width);
        assert!(wrapped.size.height > row.size.height);
        assert!(
            view.debug_bounds("choice-issue-message")
                .unwrap()
                .size
                .height
                > message.size.height
        );
        for id in ["choice-issue-message", "choice-details"] {
            let child = view.debug_bounds(id).unwrap();
            assert!(
                child.left() >= wrapped.left() && child.right() <= wrapped.right(),
                "{id}"
            );
            assert!(
                child.top() >= wrapped.top() && child.bottom() <= wrapped.bottom(),
                "{id}"
            );
        }
        cx.update(|cx| dialog.set_issue(None, cx));
        cx.simulate_keystrokes(window, "down enter");
        assert_eq!(access.await, Some(1));
    }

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
