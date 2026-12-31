use super::*;
use crate::components::settings_mono_font_family;
use gpui::{FontWeight, relative, rgba};
use oxideterm_gpui_ui::{
    button::{IconButtonOptions, icon_button},
    modal::dialog_content,
};
use oxideterm_terminal_triggers::{
    LocalProcessSpec, SavedConnectionKind, SavedConnectionRef, TerminalTriggerAction,
    TerminalTriggerDispatch, TerminalTriggerMatchMode, TerminalTriggerMenuItem,
    TerminalTriggerScope,
};
const TERMINAL_TRIGGER_RULE_LIST_MAX_HEIGHT: f32 = 380.0;
const TERMINAL_TRIGGER_MODAL_WIDTH: f32 = 720.0;

fn trigger_action_label(action: &TerminalTriggerAction) -> &'static str {
    match action {
        TerminalTriggerAction::SendText { .. } => {
            "settings_view.terminal.triggers.action_send_text"
        }
        TerminalTriggerAction::RunQuickCommand { .. } => {
            "settings_view.terminal.triggers.action_quick_command"
        }
        TerminalTriggerAction::LaunchLocalProcess { .. } => {
            "settings_view.terminal.triggers.action_local_process"
        }
        TerminalTriggerAction::OpenUrl { .. } => "settings_view.terminal.triggers.open_url",
        TerminalTriggerAction::CustomLink { .. } => "settings_view.terminal.triggers.custom_link",
        TerminalTriggerAction::CustomMenu { .. } => "settings_view.terminal.triggers.custom_menu",
        TerminalTriggerAction::ShowTooltip { .. } => "settings_view.terminal.triggers.show_tooltip",
    }
}

fn terminal_trigger_connection_list(
    tokens: &oxideterm_theme::ThemeTokens,
    rows: Vec<AnyElement>,
    empty_state: Option<AnyElement>,
    scroll: &gpui::ScrollHandle,
) -> AnyElement {
    let content = if let Some(empty) = empty_state {
        empty
    } else {
        div()
            .w_full()
            .grid()
            .grid_cols(2)
            .gap(px(8.0))
            .children(rows)
            .into_any_element()
    };
    div()
        .id("terminal-trigger-connections")
        .relative()
        .w_full()
        .max_h(px(TERMINAL_TRIGGER_RULE_LIST_MAX_HEIGHT))
        .rounded(px(tokens.radii.md))
        .border_1()
        .border_color(rgba((tokens.ui.border << 8) | 0x66))
        .bg(rgba((tokens.ui.bg_panel << 8) | 0x26))
        .overflow_hidden()
        // The adjacent rule list must not share this viewport's element state or scroll handle.
        .child(
            div()
                .id("terminal-trigger-connections-scroll")
                .w_full()
                .max_h(px(TERMINAL_TRIGGER_RULE_LIST_MAX_HEIGHT))
                .overflow_y_scroll()
                .track_scroll(scroll)
                .chain_vertical_scroll(scroll)
                .p(px(10.0))
                .child(content),
        )
        .vertical_scrollbar(scroll)
        .into_any_element()
}

fn filter_terminal_trigger_connections(
    options: Vec<(SavedConnectionRef, String)>,
    query: &str,
) -> Vec<(SavedConnectionRef, String)> {
    let query = query.trim().to_lowercase();
    options
        .into_iter()
        .filter(|(_, label)| label.to_lowercase().contains(&query))
        .collect()
}

impl TerminalTriggerPage<'_> {
    pub fn render_terminal_trigger_editor_modal(&self, cx: &App) -> AnyElement {
        let Some(trigger) = self.terminal_triggers.editor.as_ref() else {
            return div().into_any_element();
        };
        let modal_title = if trigger.name.trim().is_empty() {
            self.i18n.t("settings_view.terminal.triggers.add_rule")
        } else {
            trigger.name.clone()
        };
        let mut body_content = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(14.0));
        if self.terminal_triggers.scope_picker_open {
            body_content = body_content.child(self.terminal_trigger_scope_picker(cx));
        } else {
            body_content = body_content.child(self.terminal_trigger_editor(trigger, cx));
            if let Some(error_key) = self.terminal_triggers.error_key {
                body_content = body_content.child(self.terminal_trigger_error_banner(error_key));
            }
        }

        let footer = if self.terminal_triggers.scope_picker_open {
            dialog_footer(&self.tokens).justify_end().child(
                self.terminal_trigger_button(
                    self.i18n
                        .t("settings_view.terminal.triggers.scope_picker_done"),
                    ButtonVariant::Default,
                    self.trigger_listener(move || TerminalTriggerRequest::CloseScopePicker, false),
                ),
            )
        } else {
            dialog_footer(&self.tokens)
                .justify_end()
                .child(self.terminal_trigger_button(
                    self.i18n.t("settings_view.terminal.triggers.cancel"),
                    ButtonVariant::Ghost,
                    self.trigger_listener(move || TerminalTriggerRequest::CloseEditor, true),
                ))
                .child(self.terminal_trigger_button(
                    self.i18n.t("settings_view.terminal.triggers.save"),
                    ButtonVariant::Default,
                    self.trigger_listener(move || TerminalTriggerRequest::SaveEditor, true),
                ))
        };

        let dialog = dialog_content(&self.tokens)
            .w(px(TERMINAL_TRIGGER_MODAL_WIDTH))
            .max_w(relative(0.92))
            .max_h(relative(0.86))
            .flex()
            .flex_col()
            .on_mouse_down(
                MouseButton::Left,
                self.trigger_listener(|| TerminalTriggerRequest::BlurInput, true),
            )
            .child(
                dialog_header(&self.tokens)
                    .child(dialog_title(&self.tokens, modal_title))
                    .child(dialog_description(
                        &self.tokens,
                        self.i18n.t("settings_view.terminal.triggers.description"),
                    )),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .child(
                        div()
                            .id("terminal-trigger-editor-modal-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.modal_scroll)
                            .px(px(20.0))
                            .py(px(16.0))
                            .child(body_content),
                    )
                    .vertical_scrollbar(&self.modal_scroll),
            )
            .child(footer);

        dismissible_dialog_backdrop()
            .on_mouse_down(
                MouseButton::Left,
                self.trigger_listener(move || TerminalTriggerRequest::CloseEditor, true),
            )
            .child(oxideterm_gpui_ui::modal::dialog_enter(
                &self.tokens,
                "terminal-trigger-editor-dialog",
                overlay_content_boundary(dialog),
            ))
            .into_any_element()
    }

    fn terminal_trigger_error_banner(&self, error_key: &'static str) -> AnyElement {
        div()
            .w_full()
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgba((self.tokens.ui.error << 8) | 0x4d))
            .bg(rgba((self.tokens.ui.error << 8) | 0x16))
            .px(px(12.0))
            .py(px(8.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(render_lucide_icon(
                "lucide/alert-triangle.svg",
                14.0,
                rgb(self.tokens.ui.error),
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.error))
                    .child(self.i18n.t(error_key)),
            )
            .into_any_element()
    }

    pub fn terminal_trigger_global_card(&self, cx: &App) -> AnyElement {
        let add_button = self
            .workspace_toolbar_action_button(
                self.i18n.t("settings_view.terminal.triggers.add_rule"),
                Some(render_lucide_icon(
                    "lucide/plus.svg",
                    14.0,
                    rgb(self.tokens.ui.accent_text),
                )),
                ToolbarButtonOptions {
                    button: ButtonOptions {
                        variant: ButtonVariant::Default,
                        size: ButtonSize::Sm,
                        radius: ButtonRadius::Md,
                        disabled: false,
                    },
                    ..ToolbarButtonOptions::default()
                },
                self.trigger_listener(move || TerminalTriggerRequest::OpenNew, true),
            )
            .into_any_element();
        let mut rows = vec![
            self.terminal_trigger_shell_trust_row(cx),
            self.card_separator(),
            self.terminal_trigger_rules_summary_list(cx),
        ];
        if !self.terminal_triggers.editor_open
            && let Some(error_key) = self.terminal_triggers.error_key
        {
            rows.push(self.card_separator());
            rows.push(self.terminal_trigger_error_banner(error_key));
        }
        rows.push(self.card_separator());
        rows.push(
            div()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .text_color(rgb(self.tokens.ui.text_muted))
                .child(
                    self.i18n
                        .t("settings_view.terminal.triggers.secrets_warning"),
                )
                .into_any_element(),
        );
        self.settings_card_with_header(
            "settings_view.terminal.triggers.global_title",
            "settings_view.terminal.triggers.description",
            None,
            Some(add_button),
            rows,
        )
    }

    fn terminal_trigger_rules_summary_list(&self, cx: &App) -> AnyElement {
        if self.terminal_triggers.snapshot.triggers.is_empty() {
            return div()
                .w_full()
                .px(px(12.0))
                .py(px(18.0))
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .text_color(rgb(self.tokens.ui.text_muted))
                .child(self.i18n.t("settings_view.terminal.triggers.no_rules"))
                .into_any_element();
        }
        let rows = self
            .terminal_triggers
            .snapshot
            .triggers
            .iter()
            .map(|trigger| self.terminal_trigger_rule_row(trigger, cx))
            .collect::<Vec<_>>();
        let modern = self.tokens.is_modern_shell();
        div()
            .w_full()
            .rounded(px(if modern {
                self.tokens.radii.lg
            } else {
                self.tokens.radii.md
            }))
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::control_border_color(&self.tokens)
            } else {
                rgb(self.tokens.ui.border)
            })
            .bg(self.settings_panel_background(self.tokens.ui.bg_panel))
            .px(px(12.0))
            .py(px(10.0))
            .flex()
            .flex_col()
            .children(self.separated_settings_rows(rows))
            .into_any_element()
    }

    pub fn terminal_trigger_session_card(&self, pane_id: PaneId, cx: &App) -> AnyElement {
        let pane_exists = (self.pane_exists)(pane_id, cx);
        let mut rows = Vec::new();
        if !pane_exists {
            rows.push(
                div()
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(
                        self.i18n
                            .t("settings_view.terminal.triggers.session_closed"),
                    )
                    .into_any_element(),
            );
        } else {
            let applicable_triggers = self
                .terminal_triggers
                .snapshot
                .triggers
                .iter()
                .filter(|trigger| trigger.enabled && (self.applies_to_pane)(pane_id, trigger, cx))
                .collect::<Vec<_>>();
            if applicable_triggers.is_empty() {
                rows.push(
                    div()
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(
                            self.i18n
                                .t("settings_view.terminal.triggers.no_applicable_rules"),
                        )
                        .into_any_element(),
                );
            } else {
                for trigger in applicable_triggers {
                    rows.push(self.terminal_trigger_session_rule_row(pane_id, trigger, cx));
                    rows.push(self.card_separator());
                }
            }
        }
        rows.push(
            div()
                .w_full()
                .flex()
                .justify_end()
                .child(self.terminal_trigger_button(
                    self.i18n.t("settings_view.terminal.triggers.manage_global"),
                    ButtonVariant::Outline,
                    self.trigger_listener(move || TerminalTriggerRequest::ShowGlobal, false),
                ))
                .into_any_element(),
        );
        self.settings_card(
            "settings_view.terminal.triggers.session_title",
            "settings_view.terminal.triggers.session_description",
            rows,
        )
    }

    fn terminal_trigger_button(
        &self,
        label: String,
        variant: ButtonVariant,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        // Shared button styling keeps primary, secondary, and destructive actions distinct.
        self.workspace_toolbar_action_button(
            label,
            None,
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: false,
                },
                ..ToolbarButtonOptions::default()
            },
            listener,
        )
    }

    fn terminal_trigger_shell_trust_row(&self, cx: &App) -> AnyElement {
        let enabled = self.settings.terminal.triggers.explicit_shell_enabled;
        let mut row = div().w_full().flex().flex_col().gap(px(10.0)).child(
            self.setting_row(
                "settings_view.terminal.triggers.shell_execution",
                "settings_view.terminal.triggers.shell_execution_hint",
                switch(
                    &self.tokens,
                    "terminal-trigger-shell-execution",
                    String::new(),
                    enabled,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    self.trigger_listener(
                        move || TerminalTriggerRequest::ToggleShellTrust(enabled),
                        false,
                    ),
                )
                .into_any_element(),
                cx,
            ),
        );
        if self.terminal_trigger_shell_confirmation_pending && !enabled {
            row =
                row.child(
                    div()
                        .rounded(px(self.tokens.radii.md))
                        .border_1()
                        .border_color(rgba((self.tokens.ui.error << 8) | 0x4d))
                        .bg(rgba((self.tokens.ui.error << 8) | 0x16))
                        .p(px(12.0))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(render_lucide_icon(
                                    "lucide/alert-triangle.svg",
                                    14.0,
                                    rgb(self.tokens.ui.error),
                                ))
                                .child(
                                    div()
                                        .text_size(px(self.tokens.metrics.ui_text_sm))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(self.tokens.ui.error))
                                        .child(self.i18n.t(
                                            "settings_view.terminal.triggers.shell_confirm_title",
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(self.tokens.ui.text_muted))
                                .child(self.i18n.t(
                                    "settings_view.terminal.triggers.shell_confirm_description",
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(px(8.0))
                                .child(self.terminal_trigger_button(
                                    self.i18n.t("settings_view.terminal.triggers.cancel"),
                                    ButtonVariant::Ghost,
                                    self.trigger_listener(
                                        move || TerminalTriggerRequest::CancelShellTrust,
                                        false,
                                    ),
                                ))
                                .child(self.terminal_trigger_button(
                                    self.i18n.t("settings_view.terminal.triggers.shell_confirm"),
                                    ButtonVariant::Destructive,
                                    self.trigger_listener(
                                        move || TerminalTriggerRequest::ConfirmShellTrust,
                                        false,
                                    ),
                                )),
                        ),
                );
        }
        row.into_any_element()
    }

    fn terminal_trigger_rule_row(&self, trigger: &TerminalTrigger, _cx: &App) -> AnyElement {
        let edit_id = trigger.id.clone();
        let edit_button_id = trigger.id.clone();
        let duplicate_id = trigger.id.clone();
        let delete_id = trigger.id.clone();
        let toggle_id = trigger.id.clone();
        let copy_suffix = self
            .i18n
            .t("settings_view.terminal.triggers.duplicate_rule");
        let action_label = self.i18n.t(trigger_action_label(&trigger.action));
        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(
                switch(
                    &self.tokens,
                    format!("trigger-enabled-{}", trigger.id),
                    String::new(),
                    trigger.enabled,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    self.trigger_listener(
                        move || TerminalTriggerRequest::ToggleRule(toggle_id.clone()),
                        true,
                    ),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .cursor_pointer()
                    .rounded(px(self.tokens.radii.sm))
                    .px(px(6.0))
                    .py(px(4.0))
                    .hover(|style| style.bg(rgb(self.tokens.ui.bg_hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        self.trigger_listener(
                            move || TerminalTriggerRequest::OpenEdit(edit_id.clone()),
                            true,
                        ),
                    )
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(self.tokens.metrics.ui_text_sm))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(self.tokens.ui.text))
                                    .child(trigger.name.clone()),
                            )
                            .child(self.text_badge(action_label, self.tokens.ui.text_muted)),
                    )
                    .child(
                        div()
                            .truncate()
                            .font_family(settings_mono_font_family(self.settings))
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(trigger.matcher.pattern.clone()),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(self.terminal_trigger_button(
                        self.i18n.t("settings_view.terminal.triggers.edit_rule"),
                        ButtonVariant::Outline,
                        self.trigger_listener(
                            move || TerminalTriggerRequest::OpenEdit(edit_button_id.clone()),
                            true,
                        ),
                    ))
                    .child(
                        self.terminal_trigger_button(
                            self.i18n
                                .t("settings_view.terminal.triggers.duplicate_rule"),
                            ButtonVariant::Outline,
                            self.trigger_listener(
                                move || {
                                    TerminalTriggerRequest::OpenDuplicate(
                                        duplicate_id.clone(),
                                        copy_suffix.clone(),
                                    )
                                },
                                true,
                            ),
                        ),
                    )
                    .child(self.terminal_trigger_button(
                        self.i18n.t("settings_view.terminal.triggers.delete_rule"),
                        ButtonVariant::Ghost,
                        self.trigger_listener(
                            move || TerminalTriggerRequest::DeleteRule(delete_id.clone()),
                            true,
                        ),
                    )),
            )
            .into_any_element()
    }

    fn terminal_trigger_session_rule_row(
        &self,
        pane_id: PaneId,
        trigger: &TerminalTrigger,
        cx: &App,
    ) -> AnyElement {
        let trigger_id = trigger.id.clone();
        let checked = (self.enabled_for_pane)(pane_id, &trigger.id, cx);
        div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .text_color(rgb(self.tokens.ui.text))
                            .child(trigger.name.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(trigger.matcher.pattern.clone()),
                    ),
            )
            .child(
                switch(
                    &self.tokens,
                    format!("pane-trigger-{pane_id:?}-{}", trigger.id),
                    String::new(),
                    checked,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    self.trigger_listener(
                        move || TerminalTriggerRequest::ToggleForPane(pane_id, trigger_id.clone()),
                        false,
                    ),
                ),
            )
            .into_any_element()
    }

    fn terminal_trigger_section_group(&self) -> Div {
        div()
            .w_full()
            .min_w(px(0.0))
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgba((self.tokens.ui.border << 8) | 0x66))
            .bg(rgba((self.tokens.ui.bg_panel << 8) | 0x26))
            .p(px(12.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
    }

    fn terminal_trigger_editor(&self, trigger: &TerminalTrigger, cx: &App) -> AnyElement {
        let action_label = trigger_action_label(&trigger.action);
        let details = div()
            .w_full()
            .grid()
            .grid_cols(2)
            .gap(px(12.0))
            .child(self.terminal_trigger_labeled_input(
                "settings_view.terminal.triggers.name",
                SettingsInput::TerminalTriggerName,
                trigger.name.clone(),
                cx,
            ))
            .child(self.terminal_trigger_labeled_input(
                "settings_view.terminal.triggers.description_label",
                SettingsInput::TerminalTriggerDescription,
                trigger.description.clone().unwrap_or_default(),
                cx,
            ));

        let mut matcher_group = self
            .terminal_trigger_section_group()
            .child(self.terminal_trigger_labeled_input(
                "settings_view.terminal.triggers.pattern",
                SettingsInput::TerminalTriggerPattern,
                trigger.matcher.pattern.clone(),
                cx,
            ))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_end()
                    .gap(px(14.0))
                    .child(div().w(px(196.0)).child(self.terminal_trigger_select_field(
                        self.i18n.t("settings_view.terminal.triggers.match_mode"),
                        self.i18n.t(match trigger.matcher.mode {
                            TerminalTriggerMatchMode::Literal => {
                                "settings_view.terminal.triggers.literal"
                            }
                            TerminalTriggerMatchMode::Regex => {
                                "settings_view.terminal.triggers.regex"
                            }
                        }),
                        SettingsSelect::TerminalTriggerMatchMode,
                        cx,
                    )))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(220.0))
                            .min_h(px(32.0))
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(16.0))
                            .child(self.terminal_trigger_bool_option(
                                "settings_view.terminal.triggers.case_sensitive",
                                trigger.matcher.case_sensitive,
                                self.trigger_listener(
                                    move || TerminalTriggerRequest::EditDraft {
                                        clear_input: false,
                                        edit: Box::new(move |state| {
                                            if let Some(trigger) = state.editor.as_mut() {
                                                trigger.matcher.case_sensitive =
                                                    !trigger.matcher.case_sensitive;
                                            }
                                        }),
                                    },
                                    false,
                                ),
                            ))
                            .child(self.terminal_trigger_bool_option(
                                "settings_view.terminal.triggers.whole_word",
                                trigger.matcher.whole_word,
                                self.trigger_listener(
                                    move || TerminalTriggerRequest::EditDraft {
                                        clear_input: false,
                                        edit: Box::new(move |state| {
                                            if let Some(trigger) = state.editor.as_mut() {
                                                trigger.matcher.whole_word =
                                                    !trigger.matcher.whole_word;
                                            }
                                        }),
                                    },
                                    false,
                                ),
                            )),
                    ),
            );

        if !trigger.action.is_interactive() {
            matcher_group = matcher_group.child(self.previous_options(trigger, cx));
        }
        let mut action_header = div().w_full().grid().grid_cols(2).gap(px(12.0)).child(
            self.terminal_trigger_select_field(
                self.i18n.t("settings_view.terminal.triggers.action"),
                self.i18n.t(action_label),
                SettingsSelect::TerminalTriggerAction,
                cx,
            ),
        );

        if matches!(
            trigger.action,
            TerminalTriggerAction::CustomLink { .. } | TerminalTriggerAction::CustomMenu { .. }
        ) {
            action_header = action_header.child(self.terminal_trigger_select_field(
                self.i18n.t("settings_view.terminal.triggers.click_action"),
                self.i18n.t(trigger_action_label(editable_trigger_action(
                    &trigger.action,
                    self.terminal_triggers.menu_item,
                ))),
                SettingsSelect::TerminalTriggerClickAction,
                cx,
            ));
        }

        if let TerminalTriggerAction::RunQuickCommand { .. } =
            editable_trigger_action(&trigger.action, self.terminal_triggers.menu_item)
        {
            action_header = action_header.child(self.terminal_trigger_quick_command_option(cx));
        }

        if let TerminalTriggerAction::LaunchLocalProcess { process } =
            editable_trigger_action(&trigger.action, self.terminal_triggers.menu_item)
        {
            let shell_mode = matches!(process, LocalProcessSpec::ExplicitShell { .. });
            action_header = action_header.child(
                self.terminal_trigger_select_field(
                    self.i18n
                        .t("settings_view.terminal.triggers.action_local_process"),
                    self.i18n.t(if shell_mode {
                        "settings_view.terminal.triggers.explicit_shell"
                    } else {
                        "settings_view.terminal.triggers.direct_program"
                    }),
                    SettingsSelect::TerminalTriggerProcessMode,
                    cx,
                ),
            );
        }

        let mut action_group = self.terminal_trigger_section_group().child(action_header);

        if let TerminalTriggerAction::CustomMenu { items } = &trigger.action {
            action_group = action_group.child(self.terminal_trigger_menu_editor(items, cx));
        }
        action_group =
            match editable_trigger_action(&trigger.action, self.terminal_triggers.menu_item) {
                TerminalTriggerAction::OpenUrl { url } => {
                    action_group.child(self.terminal_trigger_labeled_input(
                        "settings_view.terminal.triggers.url",
                        SettingsInput::TerminalTriggerActionValue,
                        url.clone(),
                        cx,
                    ))
                }
                TerminalTriggerAction::ShowTooltip { text } => {
                    action_group.child(self.terminal_trigger_labeled_input(
                        "settings_view.terminal.triggers.tooltip_text",
                        SettingsInput::TerminalTriggerTooltipText,
                        text.clone(),
                        cx,
                    ))
                }
                TerminalTriggerAction::CustomLink { .. }
                | TerminalTriggerAction::CustomMenu { .. }
                | TerminalTriggerAction::RunQuickCommand { .. } => action_group,
                TerminalTriggerAction::SendText { append_enter, .. } => action_group
                    .child(
                        self.terminal_trigger_labeled_input(
                            "settings_view.terminal.triggers.text",
                            SettingsInput::TerminalTriggerActionValue,
                            self.terminal_triggers
                                .editor_input_value(SettingsInput::TerminalTriggerActionValue)
                                .unwrap_or_default(),
                            cx,
                        ),
                    )
                    .child(div().w_full().flex().items_center().child(
                        self.terminal_trigger_bool_option(
                            "settings_view.terminal.triggers.append_enter",
                            *append_enter,
                            self.trigger_listener(
                                move || TerminalTriggerRequest::EditDraft {
                                    clear_input: false,
                                    edit: Box::new(move |state| {
                                        if let Some(trigger) = state.editor.as_mut()
                                            && let TerminalTriggerAction::SendText {
                                                append_enter,
                                                ..
                                            } = editable_trigger_action_mut(
                                                &mut trigger.action,
                                                state.menu_item,
                                            )
                                        {
                                            *append_enter = !*append_enter;
                                        }
                                    }),
                                },
                                false,
                            ),
                        ),
                    )),
                TerminalTriggerAction::LaunchLocalProcess { .. } => action_group
                    .child(
                        div()
                            .w_full()
                            .grid()
                            .grid_cols(2)
                            .gap(px(12.0))
                            .child(
                                self.terminal_trigger_labeled_input(
                                    "settings_view.terminal.triggers.executable",
                                    SettingsInput::TerminalTriggerExecutable,
                                    self.terminal_triggers
                                        .editor_input_value(
                                            SettingsInput::TerminalTriggerExecutable,
                                        )
                                        .unwrap_or_default(),
                                    cx,
                                ),
                            )
                            .child(
                                self.terminal_trigger_labeled_input(
                                    "settings_view.terminal.triggers.working_directory",
                                    SettingsInput::TerminalTriggerWorkingDirectory,
                                    self.terminal_triggers
                                        .editor_input_value(
                                            SettingsInput::TerminalTriggerWorkingDirectory,
                                        )
                                        .unwrap_or_default(),
                                    cx,
                                ),
                            ),
                    )
                    .child(
                        self.terminal_trigger_labeled_input(
                            "settings_view.terminal.triggers.arguments",
                            SettingsInput::TerminalTriggerArguments,
                            self.terminal_triggers
                                .editor_input_value(SettingsInput::TerminalTriggerArguments)
                                .unwrap_or_default(),
                            cx,
                        ),
                    ),
            };

        if let TerminalTriggerAction::RunQuickCommand { bindings, .. } = &trigger.action {
            for (index, p) in self.terminal_triggers.parameters.iter().enumerate() {
                use oxideterm_quick_commands::QuickCommandParameterKind as Kind;
                if p.kind == Kind::Secret {
                    continue;
                }
                let input = SettingsInput::TerminalTriggerBinding(index);
                let label = if p.label.is_empty() {
                    p.name.clone()
                } else {
                    format!("{} · {}", p.label, p.name)
                };
                let value = bindings.get(&p.name).cloned().unwrap_or_default();
                let placeholder = p.default_value.clone().unwrap_or_else(|| {
                    if p.required {
                        self.i18n
                            .t("settings_view.terminal.triggers.required_binding")
                    } else {
                        self.i18n.t("settings_view.terminal.triggers.unbound")
                    }
                });
                let choices = (p.kind == Kind::Choice).then_some(p.choices.as_slice());
                let control = if p.kind == Kind::Choice {
                    self.terminal_trigger_button(
                        if value.is_empty() { placeholder } else { value },
                        ButtonVariant::Outline,
                        self.variable_toggle(input),
                    )
                    .into_any_element()
                } else {
                    self.settings_text_input_control_fill(input, value, placeholder, cx)
                };
                action_group = action_group
                    .child(self.variable_field(trigger, label, input, control, choices));
            }
        }
        let mut delivery_group = self.terminal_trigger_section_group();
        if !trigger.action.is_interactive() {
            delivery_group = delivery_group
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_end()
                        .gap(px(12.0))
                        .child(div().flex_1().min_w(px(200.0)).child(
                            self.terminal_trigger_select_field(
                                self.i18n.t("settings_view.terminal.triggers.timing"),
                                self.i18n.t(match trigger.timing.dispatch {
                                    TerminalTriggerDispatch::Immediate => {
                                        "settings_view.terminal.triggers.immediate"
                                    }
                                    TerminalTriggerDispatch::AfterNextLineBreak => {
                                        "settings_view.terminal.triggers.after_next_line_break"
                                    }
                                }),
                                SettingsSelect::TerminalTriggerTiming,
                                cx,
                            ),
                        ))
                        .child(
                            div()
                                .w(px(136.0))
                                .child(self.terminal_trigger_labeled_input(
                                    "settings_view.terminal.triggers.delay_ms",
                                    SettingsInput::TerminalTriggerDelayMs,
                                    trigger.timing.delay_ms.to_string(),
                                    cx,
                                )),
                        )
                        .child(
                            div()
                                .w(px(136.0))
                                .child(self.terminal_trigger_labeled_input(
                                    "settings_view.terminal.triggers.cooldown_ms",
                                    SettingsInput::TerminalTriggerCooldownMs,
                                    trigger.timing.cooldown_ms.to_string(),
                                    cx,
                                )),
                        ),
                )
                .child(self.card_separator());
        } else {
            delivery_group = delivery_group.child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(
                        self.i18n
                            .t("settings_view.terminal.triggers.interaction_hint"),
                    ),
            );
        }
        delivery_group = delivery_group.child(self.terminal_trigger_scope_editor(trigger, cx));

        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            .child(details)
            .child(matcher_group)
            .child(action_group)
            .child(delivery_group)
            .into_any_element()
    }

    fn previous_options(&self, trigger: &TerminalTrigger, cx: &App) -> Div {
        let change = |toggle: fn(&mut oxideterm_terminal_triggers::PreviousMatch)| {
            self.trigger_listener(
                move || TerminalTriggerRequest::EditDraft {
                    clear_input: false,
                    edit: Box::new(move |state| {
                        if let Some(p) = state.editor.as_mut().and_then(|t| t.previous.as_mut()) {
                            toggle(p);
                            state.variable_menu = None;
                        }
                    }),
                },
                true,
            )
        };
        let mut group = div().flex().flex_col().gap(px(10.));
        group = group.child(self.terminal_trigger_bool_option(
            "settings_view.terminal.triggers.also_previous",
            trigger.previous.is_some(),
            self.trigger_listener(
                || TerminalTriggerRequest::EditDraft {
                    clear_input: true,
                    edit: Box::new(|state| {
                        if let Some(t) = state.editor.as_mut() {
                            state.variable_menu = None;
                            t.previous = if t.previous.is_some() {
                                None
                            } else {
                                Some(Default::default())
                            };
                        }
                    }),
                },
                true,
            ),
        ));
        if let Some(p) = &trigger.previous {
            group = group
                .child(
                    div()
                        .flex()
                        .items_end()
                        .gap(px(12.))
                        .child(div().w(px(164.)).child(self.terminal_trigger_labeled_input(
                            "settings_view.terminal.triggers.lookback",
                            SettingsInput::TerminalTriggerPreviousLines,
                            p.lines.to_string(),
                            cx,
                        )))
                        .child(div().flex_1().min_w(px(0.)).child(
                            self.terminal_trigger_labeled_input(
                                "settings_view.terminal.triggers.previous_pattern",
                                SettingsInput::TerminalTriggerPreviousPattern,
                                p.matcher.pattern.clone(),
                                cx,
                            ),
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(16.))
                        .child(self.terminal_trigger_bool_option(
                            "settings_view.terminal.triggers.regex",
                            p.matcher.mode == TerminalTriggerMatchMode::Regex,
                            change(|p| {
                                p.matcher.mode = match p.matcher.mode {
                                    TerminalTriggerMatchMode::Regex => {
                                        TerminalTriggerMatchMode::Literal
                                    }
                                    _ => TerminalTriggerMatchMode::Regex,
                                }
                            }),
                        ))
                        .child(self.terminal_trigger_bool_option(
                            "settings_view.terminal.triggers.previous_case",
                            p.matcher.case_sensitive,
                            change(|p| p.matcher.case_sensitive = !p.matcher.case_sensitive),
                        ))
                        .child(self.terminal_trigger_bool_option(
                            "settings_view.terminal.triggers.previous_word",
                            p.matcher.whole_word,
                            change(|p| p.matcher.whole_word = !p.matcher.whole_word),
                        )),
                );
            if !(1..=oxideterm_terminal_triggers::MAX_HISTORY_LINES).contains(&p.lines) {
                group = group.child(
                    self.terminal_trigger_error_banner("settings_view.terminal.triggers.lookback"),
                );
            }
        }
        group
    }

    fn variable_toggle(
        &self,
        input: SettingsInput,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        self.trigger_listener(move || TerminalTriggerRequest::ToggleVariables(input), true)
    }

    fn variable_field(
        &self,
        trigger: &TerminalTrigger,
        label: String,
        input: SettingsInput,
        control: AnyElement,
        choices: Option<&[String]>,
    ) -> AnyElement {
        let show_variables = uses_regex(&trigger.matcher, trigger.previous.as_ref());
        let mut field = variable_input_field(
            self.tokens,
            self.i18n,
            label,
            control,
            show_variables.then(|| self.variable_toggle(input)),
        );
        if self.terminal_triggers.error_key.is_some()
            && let Some(value) = self.terminal_triggers.editor_input_value(input)
            && let Ok(regex) = oxideterm_terminal_triggers::compile_output_pattern(&trigger.matcher)
            && oxideterm_terminal_triggers::OutputPattern::new(
                &regex,
                trigger.previous.as_ref(),
                value.lines(),
                true,
            )
            .is_err_and(|e| {
                matches!(
                    e,
                    oxideterm_terminal_triggers::TerminalTriggerError::UnknownCapture(_)
                        | oxideterm_terminal_triggers::TerminalTriggerError::InvalidTemplate
                )
            })
        {
            field =
                field.child(self.terminal_trigger_error_banner(
                    "settings_view.terminal.triggers.invalid_variable",
                ));
        }
        if (show_variables || choices.is_some_and(|values| !values.is_empty()))
            && self.terminal_triggers.variable_menu == Some(input)
        {
            let dispatch = self.dispatch_trigger.clone();
            let choice = choices.is_some();
            field = field.child(variable_options(
                &self.tokens,
                &self.i18n,
                &trigger.matcher,
                trigger.previous.as_ref(),
                false,
                choices.unwrap_or_default(),
                move |value, w, cx| {
                    let request = if choice {
                        TerminalTriggerRequest::SelectBinding(input, value)
                    } else {
                        TerminalTriggerRequest::InsertVariable(input, value)
                    };
                    dispatch(request, w, cx)
                },
            ));
        }
        field.into_any_element()
    }

    fn terminal_trigger_labeled_input(
        &self,
        label_key: &'static str,
        input: SettingsInput,
        value: String,
        cx: &App,
    ) -> AnyElement {
        if let Some(trigger) = &self.terminal_triggers.editor
            && !trigger.action.is_interactive()
            && matches!(
                input,
                SettingsInput::TerminalTriggerActionValue | SettingsInput::TerminalTriggerArguments
            )
        {
            let label = self.i18n.t(label_key);
            let control = self.settings_text_input_control_fill(input, value, label.clone(), cx);
            return self.variable_field(trigger, label, input, control, None);
        }
        let invalid_pattern = (self.terminal_triggers.error_key.is_some()
            || self.terminal_triggers.variable_menu.is_some())
            && self
                .terminal_triggers
                .editor
                .as_ref()
                .is_some_and(|trigger| {
                    let matcher = match input {
                        SettingsInput::TerminalTriggerPattern => Some(&trigger.matcher),
                        SettingsInput::TerminalTriggerPreviousPattern => {
                            trigger.previous.as_ref().map(|p| &p.matcher)
                        }
                        _ => None,
                    };
                    matcher.is_some_and(|m| {
                        oxideterm_terminal_triggers::compile_output_pattern(m).is_err()
                    })
                });
        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(5.0))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(self.tokens.ui.text_secondary))
                    .child(self.i18n.t(label_key)),
            )
            .child(self.settings_text_input_control_fill(input, value, self.i18n.t(label_key), cx))
            .when(invalid_pattern, |field| {
                field.child(self.terminal_trigger_error_banner(
                    "settings_view.terminal.triggers.invalid_pattern",
                ))
            })
            .into_any_element()
    }

    fn terminal_trigger_menu_editor(
        &self,
        items: &[TerminalTriggerMenuItem],
        cx: &App,
    ) -> AnyElement {
        let selected = self
            .terminal_triggers
            .menu_item
            .min(items.len().saturating_sub(1));
        let mut choices = div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_wrap()
            .gap(px(6.0));
        for (index, item) in items.iter().enumerate() {
            let label = if item.label.is_empty() {
                format!(
                    "{} {}",
                    self.i18n.t("settings_view.terminal.triggers.menu_item"),
                    index + 1
                )
            } else {
                item.label.clone()
            };
            let is_selected = index == selected;
            choices = choices.child(
                div()
                    .h(px(28.0))
                    .px(px(10.0))
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(if is_selected {
                        rgba((self.tokens.ui.accent << 8) | 0x80)
                    } else {
                        rgba((self.tokens.ui.border << 8) | 0x80)
                    })
                    .bg(if is_selected {
                        rgba((self.tokens.ui.accent << 8) | 0x1f)
                    } else {
                        rgba((self.tokens.ui.bg << 8) | 0x4d)
                    })
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(if is_selected {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if is_selected {
                        rgb(self.tokens.ui.accent)
                    } else {
                        rgb(self.tokens.ui.text_secondary)
                    })
                    .hover(|style| style.bg(rgba((self.tokens.ui.bg_hover << 8) | 0x80)))
                    .on_mouse_down(
                        MouseButton::Left,
                        self.trigger_listener(
                            move || TerminalTriggerRequest::EditDraft {
                                clear_input: true,
                                edit: Box::new(move |state| {
                                    state.menu_item = index;
                                }),
                            },
                            false,
                        ),
                    )
                    .child(label),
            );
        }
        let mut tools = div().flex_none().flex().items_center().gap(px(4.0));
        if items.len() < 16 {
            tools = tools.child(
                icon_button(
                    &self.tokens,
                    render_lucide_icon("lucide/plus.svg", 14.0, rgb(self.tokens.ui.text)),
                    IconButtonOptions {
                        hover_background: Some(rgba((self.tokens.ui.bg_hover << 8) | 0x80)),
                        ..IconButtonOptions::opaque_toolbar(28.0, ButtonRadius::Md)
                    },
                )
                .on_mouse_down(
                    MouseButton::Left,
                    self.trigger_listener(
                        move || TerminalTriggerRequest::EditDraft {
                            clear_input: true,
                            edit: Box::new(move |state| {
                                if let Some(trigger) = state.editor.as_mut()
                                    && let TerminalTriggerAction::CustomMenu { items } =
                                        &mut trigger.action
                                    && items.len() < 16
                                {
                                    items.push(TerminalTriggerMenuItem {
                                        label: String::new(),
                                        action: TerminalTriggerAction::OpenUrl {
                                            url: String::new(),
                                        },
                                    });
                                    state.menu_item = items.len() - 1;
                                }
                            }),
                        },
                        false,
                    ),
                ),
            );
        }
        if items.len() > 1 {
            tools = tools.child(
                icon_button(
                    &self.tokens,
                    render_lucide_icon("lucide/trash-2.svg", 14.0, rgb(self.tokens.ui.error)),
                    IconButtonOptions {
                        hover_background: Some(rgba((self.tokens.ui.error << 8) | 0x1a)),
                        ..IconButtonOptions::opaque_toolbar(28.0, ButtonRadius::Md)
                    },
                )
                .on_mouse_down(
                    MouseButton::Left,
                    self.trigger_listener(
                        move || TerminalTriggerRequest::EditDraft {
                            clear_input: true,
                            edit: Box::new(move |state| {
                                if let Some(trigger) = state.editor.as_mut()
                                    && let TerminalTriggerAction::CustomMenu { items } =
                                        &mut trigger.action
                                    && items.len() > 1
                                    && selected < items.len()
                                {
                                    items.remove(selected);
                                    state.menu_item = selected.min(items.len() - 1);
                                }
                            }),
                        },
                        false,
                    ),
                ),
            );
        }
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(choices)
                    .child(tools),
            )
            .child(
                self.terminal_trigger_labeled_input(
                    "settings_view.terminal.triggers.menu_label",
                    SettingsInput::TerminalTriggerMenuLabel,
                    items
                        .get(selected)
                        .map(|item| item.label.clone())
                        .unwrap_or_default(),
                    cx,
                ),
            )
            .into_any_element()
    }

    fn terminal_trigger_select_field(
        &self,
        label: String,
        value: String,
        select_id: SettingsSelect,
        cx: &App,
    ) -> AnyElement {
        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .items_start()
            .gap(px(5.0))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(self.tokens.ui.text_secondary))
                    .child(label),
            )
            .child(self.settings_select_control(select_id, value, false, None, cx))
            .into_any_element()
    }

    fn terminal_trigger_bool_option(
        &self,
        label_key: &'static str,
        checked: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                switch(&self.tokens, label_key, String::new(), checked)
                    .on_mouse_down(MouseButton::Left, listener),
            )
            .child(
                div()
                    .whitespace_nowrap()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text))
                    .child(self.i18n.t(label_key)),
            )
            .into_any_element()
    }

    fn terminal_trigger_quick_command_option(&self, cx: &App) -> AnyElement {
        let selected_id = self
            .terminal_triggers
            .editor
            .as_ref()
            .and_then(|trigger| {
                match editable_trigger_action(&trigger.action, self.terminal_triggers.menu_item) {
                    TerminalTriggerAction::RunQuickCommand {
                        quick_command_id, ..
                    } => Some(quick_command_id.as_str()),
                    _ => None,
                }
            })
            .unwrap_or_default();
        let selected_label = (self.quick_command_label)(selected_id, cx)
            .unwrap_or_else(|| self.i18n.t("settings_view.terminal.triggers.quick_command"));
        self.terminal_trigger_select_field(
            self.i18n.t("settings_view.terminal.triggers.quick_command"),
            selected_label,
            SettingsSelect::TerminalTriggerQuickCommand,
            cx,
        )
    }

    fn terminal_trigger_scope_editor(&self, trigger: &TerminalTrigger, cx: &App) -> AnyElement {
        let (scope_label, saved_count) = match &trigger.scope {
            TerminalTriggerScope::AllTerminals => {
                ("settings_view.terminal.triggers.all_terminals", None)
            }
            TerminalTriggerScope::LocalTerminals => {
                ("settings_view.terminal.triggers.local_terminals", None)
            }
            TerminalTriggerScope::SavedConnections { connections } => (
                "settings_view.terminal.triggers.saved_connections",
                Some(connections.len()),
            ),
        };
        div()
            .w_full()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_end()
            .gap(px(10.0))
            .child(div().w(px(240.0)).child(self.terminal_trigger_select_field(
                self.i18n.t("settings_view.terminal.triggers.scope"),
                self.i18n.t(scope_label),
                SettingsSelect::TerminalTriggerScope,
                cx,
            )))
            .when_some(saved_count, |row, count| {
                row.child(self.workspace_toolbar_action_button(
                    format!(
                        "{} ({count})",
                        self.i18n.t("settings_view.terminal.triggers.edit_rule")
                    ),
                    Some(render_lucide_icon(
                        "lucide/pencil.svg",
                        13.0,
                        rgb(self.tokens.ui.text),
                    )),
                    ToolbarButtonOptions {
                        button: ButtonOptions {
                            variant: ButtonVariant::Outline,
                            size: ButtonSize::Sm,
                            radius: ButtonRadius::Md,
                            disabled: false,
                        },
                        icon_gap: Some(5.0),
                        ..ToolbarButtonOptions::default()
                    },
                    self.trigger_listener(
                        move || TerminalTriggerRequest::EditDraft {
                            clear_input: true,
                            edit: Box::new(|state| {
                                state.scope_picker_open = true;
                                state.scope_picker_query.clear();
                                state.scope_picker_scroll = gpui::ScrollHandle::new();
                            }),
                        },
                        false,
                    ),
                ))
            })
            .into_any_element()
    }

    fn terminal_trigger_scope_picker(&self, cx: &App) -> AnyElement {
        let options = self.terminal_trigger_saved_connection_options();
        let total_count = options.len();
        let options = filter_terminal_trigger_connections(
            options,
            &self.terminal_triggers.scope_picker_query,
        );
        let selected_count = self
            .terminal_triggers
            .editor
            .as_ref()
            .and_then(|trigger| match &trigger.scope {
                TerminalTriggerScope::SavedConnections { connections } => Some(connections.len()),
                _ => None,
            })
            .unwrap_or(0);
        let mut rows = Vec::new();
        let empty_state = if options.is_empty() {
            Some(
                div()
                    .w_full()
                    .py(px(28.0))
                    .text_align(gpui::TextAlign::Center)
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t(if total_count == 0 {
                        "settings_view.terminal.triggers.no_saved_connections"
                    } else {
                        "settings_view.terminal.triggers.no_matching_connections"
                    }))
                    .into_any_element(),
            )
        } else {
            for (reference, label) in options {
                let checked = self
                    .terminal_triggers
                    .editor
                    .as_ref()
                    .is_some_and(|trigger| match &trigger.scope {
                        TerminalTriggerScope::SavedConnections { connections } => {
                            connections.contains(&reference)
                        }
                        _ => false,
                    });
                let toggled = reference;
                let (protocol, name) = label
                    .split_once(" · ")
                    .map_or(("", label.as_str()), |(proto, name)| (proto, name));
                rows.push(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .px(px(10.0))
                        .py(px(9.0))
                        .rounded(px(self.tokens.radii.md))
                        .border_1()
                        .border_color(if checked {
                            rgba((self.tokens.ui.accent << 8) | 0x99)
                        } else {
                            rgba((self.tokens.ui.border << 8) | 0x66)
                        })
                        .bg(if checked {
                            rgba((self.tokens.ui.accent << 8) | 0x1a)
                        } else {
                            rgba((self.tokens.ui.bg << 8) | 0x4d)
                        })
                        .cursor_pointer()
                        .hover(|style| style.bg(rgba((self.tokens.ui.bg_hover << 8) | 0x66)))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .on_mouse_down(
                            MouseButton::Left,
                            self.trigger_listener(
                                move || {
                                    let toggled = toggled.clone();
                                    TerminalTriggerRequest::EditDraft {
                                        clear_input: false,
                                        edit: Box::new(move |state| {
                                            let Some(TerminalTriggerScope::SavedConnections {
                                                connections,
                                            }) = state
                                                .editor
                                                .as_mut()
                                                .map(|trigger| &mut trigger.scope)
                                            else {
                                                return;
                                            };
                                            if let Some(index) = connections
                                                .iter()
                                                .position(|candidate| candidate == &toggled)
                                            {
                                                connections.remove(index);
                                            } else {
                                                connections.push(toggled);
                                            }
                                        }),
                                    }
                                },
                                false,
                            ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .when(!protocol.is_empty(), |tile| {
                                    tile.child(
                                        div()
                                            .flex_none()
                                            .px(px(5.0))
                                            .py(px(1.0))
                                            .rounded(px(self.tokens.radii.xs))
                                            .bg(rgba((self.tokens.ui.border << 8) | 0x59))
                                            .text_size(px(self.tokens.metrics.ui_text_2xs))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(self.tokens.ui.text_muted))
                                            .child(protocol.to_string()),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .truncate()
                                        .text_size(px(self.tokens.metrics.ui_text_xs))
                                        .font_weight(if checked {
                                            FontWeight::MEDIUM
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(rgb(self.tokens.ui.text))
                                        .child(name.to_string()),
                                ),
                        )
                        .child(
                            div()
                                .w(px(16.0))
                                .h(px(16.0))
                                .flex_none()
                                .rounded(px(self.tokens.radii.sm))
                                .border_1()
                                .border_color(if checked {
                                    rgb(self.tokens.ui.accent)
                                } else {
                                    rgba((self.tokens.ui.border << 8) | 0xb3)
                                })
                                .when(checked, |box_el| {
                                    box_el
                                        .bg(rgb(self.tokens.ui.accent))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .child(render_lucide_icon(
                                            "lucide/check.svg",
                                            11.0,
                                            rgb(self.tokens.ui.accent_text),
                                        ))
                                }),
                        )
                        .into_any_element(),
                );
            }
            None
        };

        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(self.tokens.ui.text))
                            .child(
                                self.i18n
                                    .t("settings_view.terminal.triggers.saved_connections"),
                            ),
                    )
                    .child(self.text_badge(
                        format!("{selected_count} / {total_count}"),
                        self.tokens.ui.accent,
                    )),
            )
            .child(self.terminal_trigger_labeled_input(
                "settings_view.terminal.triggers.search_connections",
                SettingsInput::TerminalTriggerConnectionSearch,
                self.terminal_triggers.scope_picker_query.clone(),
                cx,
            ))
            .child(terminal_trigger_connection_list(
                &self.tokens,
                rows,
                empty_state,
                &self.terminal_triggers.scope_picker_scroll,
            ))
            .into_any_element()
    }

    fn terminal_trigger_saved_connection_options(&self) -> Vec<(SavedConnectionRef, String)> {
        let mut options = Vec::new();
        options.extend(
            self.connection_store
                .connections()
                .iter()
                .map(|connection| {
                    (
                        SavedConnectionRef {
                            kind: SavedConnectionKind::Ssh,
                            id: connection.id.clone(),
                        },
                        format!("SSH · {}", connection.name),
                    )
                }),
        );
        options.extend(
            self.connection_store
                .telnet_profiles()
                .iter()
                .map(|profile| {
                    (
                        SavedConnectionRef {
                            kind: SavedConnectionKind::Telnet,
                            id: profile.id.clone(),
                        },
                        format!("Telnet · {}", profile.name),
                    )
                }),
        );
        options.extend(self.connection_store.mosh_profiles().iter().map(|profile| {
            (
                SavedConnectionRef {
                    kind: SavedConnectionKind::Mosh,
                    id: profile.id.clone(),
                },
                format!("Mosh · {}", profile.name),
            )
        }));
        options.extend(self.connection_store.et_profiles().iter().map(|profile| {
            (
                SavedConnectionRef {
                    kind: SavedConnectionKind::Et,
                    id: profile.id.clone(),
                },
                format!("ET · {}", profile.name),
            )
        }));
        options.extend(
            self.connection_store
                .serial_profiles()
                .iter()
                .map(|profile| {
                    (
                        SavedConnectionRef {
                            kind: SavedConnectionKind::Serial,
                            id: profile.id.clone(),
                        },
                        format!("Serial · {}", profile.name),
                    )
                }),
        );
        options
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> (tempfile::TempDir, TerminalTriggersSettingsState) {
        let directory = tempfile::tempdir().expect("trigger settings directory");
        let settings_path = directory.path().join("settings.json");
        let state = TerminalTriggersSettingsState::load(&settings_path);
        (directory, state)
    }

    #[test]
    fn connection_search_filters_names_and_protocols_without_changing_selection() {
        let options = [
            (SavedConnectionKind::Ssh, "production", "SSH · Production"),
            (SavedConnectionKind::Mosh, "staging", "Mosh · Staging"),
            (SavedConnectionKind::Serial, "console", "Serial · 控制台"),
        ]
        .into_iter()
        .map(|(kind, id, label)| {
            (
                SavedConnectionRef {
                    kind,
                    id: id.into(),
                },
                label.to_string(),
            )
        })
        .collect::<Vec<_>>();
        let (_directory, mut state) = state();
        state.new_rule();
        let selected = TerminalTriggerScope::SavedConnections {
            connections: vec![options[0].0.clone(), options[2].0.clone()],
        };
        state.editor.as_mut().unwrap().scope = selected.clone();
        for (query, expected) in [
            (" PROD ", vec!["production"]),
            ("mosh", vec!["staging"]),
            ("控制", vec!["console"]),
            ("missing", vec![]),
            ("", vec!["production", "staging", "console"]),
        ] {
            state
                .scope_picker_scroll
                .set_offset(gpui::point(px(0.0), px(-400.0)));
            assert!(
                state.apply_editor_input(SettingsInput::TerminalTriggerConnectionSearch, query)
            );
            let matches =
                filter_terminal_trigger_connections(options.clone(), &state.scope_picker_query);
            assert_eq!(
                matches
                    .iter()
                    .map(|(reference, _)| reference.id.as_str())
                    .collect::<Vec<_>>(),
                expected,
                "query: {query}"
            );
            assert_eq!(state.editor.as_ref().unwrap().scope, selected);
            assert_eq!(
                state.scope_picker_scroll.offset(),
                gpui::point(px(0.0), px(0.0))
            );
        }
    }
}
