use gpui::{
    App, AppContext as _, Context, EventEmitter, FocusHandle, Focusable, IntoElement, MouseButton,
    ParentElement, PromptButton, PromptLevel, PromptResponse, Render, Styled, Window, div,
    prelude::*,
};
use oxideterm_gpui_ui::button::button_focus_visible;
use oxideterm_gpui_ui::motion::ExitPhase;
use oxideterm_gpui_ui::{
    CheckboxOptions, ConfirmDialogAction, ConfirmDialogVariant, ConfirmDialogView, checkbox_with,
    confirm_dialog_with_focus_motion,
};
use oxideterm_theme::ThemeTokens;

/// Names the dialog and every control inside it, so tests can locate them by
/// the same selector the production prompt uses.
const PROMPT_DIALOG_ID: &str = "session-log-prompt";

#[cfg(test)]
const REMEMBER_SELECTOR: &str = "session-log-prompt-remember";
#[cfg(test)]
const CANCEL_SELECTOR: &str = "session-log-prompt-cancel";
#[cfg(test)]
const CONFIRM_SELECTOR: &str = "session-log-prompt-confirm";

pub struct SessionLogDirectoryPrompt {
    pub title: String,
    pub directory: String,
    pub remember: String,
    pub cancel: String,
    pub confirm: String,
}

/// Asks where the session log should go. Resolves to `Some(remember)` when the
/// user confirms, or `None` when they cancel or the pane disappeared.
pub fn prompt_session_log_directory(
    tokens: ThemeTokens,
    prompt: SessionLogDirectoryPrompt,
    window: &mut Window,
    cx: &mut App,
) -> impl Future<Output = Option<bool>> + use<> {
    let SessionLogDirectoryPrompt {
        title,
        directory,
        remember,
        cancel,
        confirm,
    } = prompt;
    // The prompt builder is an `Fn` that may run again on retry, so it borrows
    // clones of the labels instead of consuming them.
    let builder_labels = SessionLogDirectoryPrompt {
        title,
        directory,
        remember,
        cancel: cancel.clone(),
        confirm: confirm.clone(),
    };
    let message = builder_labels.title.clone();
    let detail = builder_labels.directory.clone();
    cx.set_prompt_builder(move |_, _, _, _, handle, window, cx| {
        let view = cx.new(|cx| SessionLogDirectoryPromptView {
            tokens,
            title: builder_labels.title.clone(),
            directory: builder_labels.directory.clone(),
            remember_label: builder_labels.remember.clone(),
            cancel_label: builder_labels.cancel.clone(),
            confirm_label: builder_labels.confirm.clone(),
            remember: false,
            focus: cx.focus_handle(),
            focused: PromptFocus::Remember,
        });
        handle.with_view(view, window, cx)
    });
    let response = window.prompt(
        PromptLevel::Info,
        &message,
        Some(&detail),
        &[PromptButton::new(confirm), PromptButton::cancel(cancel)],
        cx,
    );
    oxideterm_gpui_ui::app_prompt::restore_app_prompt_builder(cx);
    async move { session_log_prompt_response(response.await.ok()?) }
}

/// The custom prompt view answers with its own codes instead of the platform
/// button indices: `0` confirms without remembering, `1` confirms while
/// remembering the directory, and `2` cancels. Anything else is a dismissal.
fn session_log_prompt_response(response: usize) -> Option<bool> {
    match response {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PromptFocus {
    Remember,
    Cancel,
    Confirm,
}

struct SessionLogDirectoryPromptView {
    tokens: ThemeTokens,
    title: String,
    directory: String,
    remember_label: String,
    cancel_label: String,
    confirm_label: String,
    remember: bool,
    focus: FocusHandle,
    focused: PromptFocus,
}

impl EventEmitter<PromptResponse> for SessionLogDirectoryPromptView {}

impl Focusable for SessionLogDirectoryPromptView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SessionLogDirectoryPromptView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let description = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.directory.clone())
            .child(
                button_focus_visible(
                    &self.tokens,
                    checkbox_with(
                        &self.tokens,
                        "session-log-remember",
                        self.remember_label.clone(),
                        self.remember,
                        CheckboxOptions::default(),
                    ),
                    self.focused == PromptFocus::Remember,
                )
                .debug_selector(|| format!("{PROMPT_DIALOG_ID}-remember"))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.remember = !this.remember;
                        this.focused = PromptFocus::Remember;
                        cx.notify();
                        cx.stop_propagation();
                    }),
                ),
            )
            .into_any_element();
        let focused = match self.focused {
            PromptFocus::Remember => None,
            PromptFocus::Cancel => Some(ConfirmDialogAction::Cancel),
            PromptFocus::Confirm => Some(ConfirmDialogAction::Confirm),
        };
        let dialog = confirm_dialog_with_focus_motion(
            &self.tokens,
            PROMPT_DIALOG_ID,
            ExitPhase::Visible,
            ConfirmDialogView {
                variant: ConfirmDialogVariant::Default,
                title: div().child(self.title.clone()).into_any_element(),
                description: Some(description),
                cancel_label: div().child(self.cancel_label.clone()).into_any_element(),
                confirm_label: div().child(self.confirm_label.clone()).into_any_element(),
            },
            focused,
            cx.listener(|_, _, _, cx| cx.emit(PromptResponse(2))),
            cx.listener(|this, _, _, cx| cx.emit(PromptResponse(usize::from(this.remember)))),
        );
        div()
            .size_full()
            .track_focus(&self.focus)
            .key_context(oxideterm_gpui_ui::modal::MODAL_KEY_CONTEXT)
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => cx.emit(PromptResponse(2)),
                    "tab" => {
                        this.focused = match (this.focused, event.keystroke.modifiers.shift) {
                            (PromptFocus::Remember, false) | (PromptFocus::Confirm, true) => {
                                PromptFocus::Cancel
                            }
                            (PromptFocus::Cancel, false) | (PromptFocus::Remember, true) => {
                                PromptFocus::Confirm
                            }
                            _ => PromptFocus::Remember,
                        };
                    }
                    "space" | " " if this.focused == PromptFocus::Remember => {
                        this.remember = !this.remember;
                    }
                    "enter" | "space" | " " => {
                        let response = if this.focused == PromptFocus::Cancel {
                            2
                        } else {
                            usize::from(this.remember)
                        };
                        cx.emit(PromptResponse(response));
                    }
                    _ => return,
                }
                window.prevent_default();
                cx.stop_propagation();
                cx.notify();
            }))
            .child(dialog)
    }
}

include!("session_log_prompt_tests.rs");
