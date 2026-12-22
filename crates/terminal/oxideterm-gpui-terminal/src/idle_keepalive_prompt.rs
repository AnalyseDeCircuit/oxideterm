use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    KeyDownEvent, MouseButton, PromptButton, PromptLevel, PromptResponse, Render, Window, div,
    prelude::*, px, rgb,
};
use oxideterm_gpui_editor::line_edit::LineField;
use oxideterm_gpui_ui::{
    button::{ButtonOptions, ButtonSize, button_with},
    confirm::{ConfirmDialogVariant, ConfirmDialogView, confirm_dialog},
    form_field, segmented_tab, segmented_tabs,
};
use oxideterm_i18n::I18n;
use oxideterm_settings::{IdleKeepaliveMethod, TerminalIdleKeepalive};
use oxideterm_theme::ThemeTokens;
use std::rc::Rc;
use zeroize::Zeroize;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Global,
    Connection,
    Session,
}

impl Scope {
    fn title(self, i18n: &I18n) -> String {
        i18n.t(match self {
            Self::Global => "ssh.form.idle_keepalive_global",
            Self::Connection => "ssh.form.idle_keepalive_connection",
            Self::Session => "ssh.form.idle_keepalive_session",
        })
    }

    fn inherit_label(self, i18n: &I18n) -> String {
        if self == Self::Session {
            i18n.t("ssh.form.idle_keepalive_follow_connection")
        } else {
            i18n.t("ssh.form.idle_keepalive_follow_global")
        }
    }
}

fn method_label(method: IdleKeepaliveMethod, i18n: &I18n) -> String {
    i18n.t(match method {
        IdleKeepaliveMethod::Enter => "ssh.form.idle_keepalive_enter",
        IdleKeepaliveMethod::Null => "ssh.form.idle_keepalive_null",
        IdleKeepaliveMethod::Uptime => "ssh.form.idle_keepalive_uptime",
        IdleKeepaliveMethod::Custom => "ssh.form.idle_keepalive_custom",
    })
}

type Apply = Rc<dyn Fn(Option<TerminalIdleKeepalive>, &mut Window, &mut App)>;

pub fn button(
    tokens: &ThemeTokens,
    i18n: &I18n,
    scope: Scope,
    options: Option<&TerminalIdleKeepalive>,
    apply: impl Fn(Option<TerminalIdleKeepalive>, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let label = match options {
        None => scope.inherit_label(i18n),
        Some(options) if !options.enabled => i18n.t("common.disabled"),
        Some(options) => i18n.t_with(
            "ssh.form.idle_keepalive_summary",
            &[
                ("method", &method_label(options.method, i18n)),
                ("minutes", &options.interval_minutes.to_string()),
            ],
        ),
    };
    let tokens = *tokens;
    let i18n = i18n.clone();
    let options = options.cloned();
    let apply = Rc::new(apply);
    button_with(
        &tokens,
        label,
        ButtonOptions {
            size: ButtonSize::Sm,
            ..Default::default()
        },
    )
    .id("terminal-idle-keepalive")
    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
        show(
            tokens,
            &i18n,
            scope,
            options.clone(),
            apply.clone(),
            window,
            cx,
        );
        cx.stop_propagation();
    })
    .into_any_element()
}

pub(crate) fn show(
    tokens: ThemeTokens,
    i18n: &I18n,
    scope: Scope,
    options: Option<TerminalIdleKeepalive>,
    apply: Apply,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_prompt() {
        return;
    }
    let inherit = scope != Scope::Global && options.is_none();
    let mut draft = options.unwrap_or_default();
    if !TerminalIdleKeepalive::INTERVALS.contains(&draft.interval_minutes) {
        draft.interval_minutes = TerminalIdleKeepalive::default().interval_minutes;
    }
    let command = cx.new(|cx| {
        let mut field = LineField::new(tokens, String::new(), false, cx);
        field.sync_value(&draft.command, cx);
        field
    });
    draft.command.zeroize();
    let view = cx.new(|cx| IdleKeepalivePrompt {
        tokens,
        i18n: i18n.clone(),
        scope,
        inherit,
        draft,
        command,
        apply,
        invalid: false,
        focus: cx.focus_handle(),
    });
    cx.set_prompt_builder(move |_, _, _, _, handle, window, cx| {
        handle.with_view(view.clone(), window, cx)
    });
    // The editor applies a typed result directly. No command belongs in a platform prompt.
    drop(window.prompt(
        PromptLevel::Info,
        &scope.title(i18n),
        None,
        &[
            PromptButton::new(i18n.t("common.actions.confirm")),
            PromptButton::cancel(i18n.t("common.cancel")),
        ],
        cx,
    ));
    cx.reset_prompt_builder();
}

struct IdleKeepalivePrompt {
    tokens: ThemeTokens,
    i18n: I18n,
    scope: Scope,
    inherit: bool,
    draft: TerminalIdleKeepalive,
    command: Entity<LineField>,
    apply: Apply,
    invalid: bool,
    focus: FocusHandle,
}

impl EventEmitter<PromptResponse> for IdleKeepalivePrompt {}

impl Focusable for IdleKeepalivePrompt {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl IdleKeepalivePrompt {
    fn custom(&self) -> bool {
        !self.inherit && self.draft.enabled && self.draft.method == IdleKeepaliveMethod::Custom
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.custom() {
            let field = self.command.read(cx);
            if field.composing() {
                return;
            }
            self.draft.command.zeroize();
            self.draft.command.push_str(field.text());
            if !self.draft.command_valid() {
                self.invalid = true;
                window.focus(&field.focus_handle(cx), cx);
                cx.notify();
                return;
            }
        } else {
            self.draft.command.zeroize();
        }
        let result = (!self.inherit).then(|| std::mem::take(&mut self.draft));
        (self.apply)(result, window, cx);
        cx.emit(PromptResponse(0));
    }

    fn choice(
        &self,
        label: String,
        selected: bool,
        change: impl Fn(&mut Self) + 'static,
        cx: &Context<Self>,
    ) -> AnyElement {
        segmented_tab(&self.tokens, label.clone(), selected)
            .debug_selector(|| format!("idle-keepalive-{label}"))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    change(this);
                    this.invalid = false;
                    if this.custom() {
                        window.focus(&this.command.read(cx).focus_handle(cx), cx);
                    } else {
                        window.focus(&this.focus, cx);
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .into_any_element()
    }
}

impl Render for IdleKeepalivePrompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = &self.tokens;
        let i18n = &self.i18n;
        let mut policy = segmented_tabs(tokens);
        if self.scope != Scope::Global {
            policy = policy.child(self.choice(
                self.scope.inherit_label(i18n),
                self.inherit,
                |this| this.inherit = true,
                cx,
            ));
        }
        for (enabled, key) in [(false, "common.disabled"), (true, "common.enabled")] {
            policy = policy.child(self.choice(
                i18n.t(key),
                !self.inherit && self.draft.enabled == enabled,
                move |this| {
                    this.inherit = false;
                    this.draft.enabled = enabled;
                },
                cx,
            ));
        }
        let mut body = div().flex().flex_col().gap_3().child(policy);
        if !self.inherit && self.draft.enabled {
            let intervals = TerminalIdleKeepalive::INTERVALS.map(|minutes| {
                self.choice(
                    minutes.to_string(),
                    self.draft.interval_minutes == minutes,
                    move |this| this.draft.interval_minutes = minutes,
                    cx,
                )
            });
            let methods = [
                IdleKeepaliveMethod::Enter,
                IdleKeepaliveMethod::Null,
                IdleKeepaliveMethod::Uptime,
                IdleKeepaliveMethod::Custom,
            ]
            .map(|method| {
                self.choice(
                    method_label(method, i18n),
                    self.draft.method == method,
                    move |this| this.draft.method = method,
                    cx,
                )
            });
            body = body
                .child(form_field(
                    tokens,
                    i18n.t("ssh.form.idle_keepalive_interval"),
                    segmented_tabs(tokens).children(intervals),
                ))
                .child(form_field(
                    tokens,
                    i18n.t("ssh.form.idle_keepalive_method"),
                    segmented_tabs(tokens).children(methods),
                ));
            if self.custom() {
                body = body.child(form_field(
                    tokens,
                    i18n.t("ssh.form.idle_keepalive_command"),
                    self.command.clone(),
                ));
                if self.invalid {
                    body = body.child(
                        div()
                            .text_color(rgb(tokens.ui.error))
                            .child(i18n.t("ssh.form.idle_keepalive_invalid")),
                    );
                }
            }
        }
        body = body.child(
            div()
                .text_size(px(tokens.metrics.ui_text_xs))
                .whitespace_normal()
                .child(i18n.t("ssh.form.idle_keepalive_hint")),
        );
        let dialog = confirm_dialog(
            tokens,
            ConfirmDialogView {
                variant: ConfirmDialogVariant::Default,
                title: div().child(self.scope.title(i18n)).into_any_element(),
                description: Some(body.into_any_element()),
                cancel_label: div().child(i18n.t("common.cancel")).into_any_element(),
                confirm_label: div()
                    .child(i18n.t("common.actions.confirm"))
                    .into_any_element(),
            },
            cx.listener(|_, _, _, cx| cx.emit(PromptResponse(1))),
            cx.listener(|this, _, window, cx| this.submit(window, cx)),
        );
        div()
            .size_full()
            .track_focus(&self.focus)
            .key_context(oxideterm_gpui_ui::modal::MODAL_KEY_CONTEXT)
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.command.read(cx).composing() {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "escape" => cx.emit(PromptResponse(1)),
                    "enter" => this.submit(window, cx),
                    _ => return,
                }
                window.prevent_default();
                cx.stop_propagation();
            }))
            .child(dialog)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn idle_keepalive_prompt_commits_only_valid_explicit_overrides(cx: &mut gpui::TestAppContext) {
        let cx = cx.add_empty_window();
        let changes = Rc::new(std::cell::RefCell::new(Vec::new()));
        let i18n = I18n::new(oxideterm_i18n::Locale::En);
        cx.update(|window, cx| {
            let changes = changes.clone();
            show(
                oxideterm_theme::default_tokens(),
                &i18n,
                Scope::Connection,
                None,
                Rc::new(move |value, _, _| changes.borrow_mut().push(value)),
                window,
                cx,
            );
        });
        cx.run_until_parked();
        for selector in [
            "idle-keepalive-Enabled",
            "idle-keepalive-20",
            "idle-keepalive-Custom",
        ] {
            let bounds = cx.debug_bounds(selector).expect(selector);
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            cx.run_until_parked();
        }
        cx.simulate_keystrokes("enter");
        assert!(
            changes.borrow().is_empty(),
            "blank input cannot submit a carriage return"
        );
        cx.simulate_input(" date");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(
            &*changes.borrow(),
            &[Some(TerminalIdleKeepalive {
                enabled: true,
                interval_minutes: 20,
                method: IdleKeepaliveMethod::Custom,
                command: " date".into(),
            })]
        );
    }
}
