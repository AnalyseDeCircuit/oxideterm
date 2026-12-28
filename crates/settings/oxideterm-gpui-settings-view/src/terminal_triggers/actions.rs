use gpui::Context;

use crate::entity::SettingsWorkspaceEntity;

use super::TerminalTriggerRequest;

pub struct TerminalTriggerOutcome {
    pub clear_ime: bool,
    pub refresh_runtime: bool,
    pub shell_trust: Option<bool>,
}

impl TerminalTriggerRequest {
    pub fn opens_editor(&self) -> bool {
        matches!(
            self,
            Self::OpenNew | Self::OpenEdit(_) | Self::OpenDuplicate(_, _)
        )
    }
}

impl SettingsWorkspaceEntity {
    pub fn apply_terminal_trigger_request(
        &mut self,
        request: TerminalTriggerRequest,
        shell_enabled: bool,
        commands: impl Fn(&gpui::App) -> &[oxideterm_quick_commands::QuickCommand],
        cx: &mut Context<Self>,
    ) -> TerminalTriggerOutcome {
        use TerminalTriggerRequest::*;
        let opening = request.opens_editor();
        let previous_menu = self.terminal_triggers.variable_menu;
        let clear_ime = opening
            || matches!(&request, ToggleVariables(input) if self.settings_entity_focused_input() != Some(*input))
            || matches!(
                request,
                CloseEditor
                    | BlurInput
                    | SelectBinding(..)
                    | CloseScopePicker
                    | EditDraft {
                        clear_input: true,
                        ..
                    }
            );
        if clear_ime {
            self.blur_terminal_trigger_input(cx);
        }
        let mut outcome = TerminalTriggerOutcome {
            clear_ime,
            refresh_runtime: false,
            shell_trust: None,
        };
        if matches!(request, SaveEditor) {
            if !self.apply_active_trigger_input() {
                self.terminal_triggers.error_key =
                    Some("settings_view.terminal.triggers.validation_failed");
            } else if !self.terminal_triggers.refresh_parameters(commands(cx)) {
                self.terminal_triggers.error_key =
                    Some("settings_view.terminal.triggers.invalid_binding");
            } else if self.terminal_triggers.save_editor(shell_enabled) {
                self.blur_terminal_trigger_input(cx);
                outcome.clear_ime = true;
                outcome.refresh_runtime = true;
            }
        } else {
            let state = &mut self.terminal_triggers;
            match request {
                OpenNew => state.new_rule(),
                OpenEdit(id) => state.edit_rule(&id),
                OpenDuplicate(id, suffix) => state.duplicate_rule(&id, &suffix),
                CloseEditor => state.cancel_edit(),
                ToggleVariables(input) => {
                    state.variable_menu = (previous_menu != Some(input)).then_some(input);
                }
                SelectBinding(input, value) => {
                    state.apply_editor_input(input, &value);
                }
                CloseScopePicker => state.scope_picker_open = false,
                ShowGlobal => state.pane = None,
                ToggleShellTrust(true) => outcome.shell_trust = Some(false),
                ToggleShellTrust(false) => state.shell_confirmation_pending = true,
                CancelShellTrust => state.shell_confirmation_pending = false,
                ConfirmShellTrust => outcome.shell_trust = Some(true),
                ToggleRule(id) => outcome.refresh_runtime = state.toggle_rule(&id),
                DeleteRule(id) => outcome.refresh_runtime = state.delete_rule(&id),
                EditDraft { edit, .. } => edit(state),
                BlurInput | SaveEditor | InsertVariable(..) | ToggleForPane(_, _) => {}
            }
        }
        if opening {
            self.terminal_triggers.refresh_parameters(commands(cx));
        }
        cx.notify();
        outcome
    }

    pub fn next_terminal_trigger_input(&self, forward: bool) -> Option<crate::SettingsInput> {
        oxideterm_gpui_ui::confirm::FocusCycle::new(&self.terminal_triggers.editable_inputs())
            .next(self.settings_entity_focused_input(), forward)
    }

    pub fn dismiss_trigger_variables(&mut self, cx: &mut Context<Self>) -> bool {
        if self.terminal_triggers.variable_menu.take().is_none() {
            return false;
        }
        cx.notify();
        true
    }

    pub fn blur_terminal_trigger_input(&mut self, cx: &mut Context<Self>) -> bool {
        self.dismiss_trigger_variables(cx);
        if self
            .settings_entity_focused_input()
            .is_some_and(super::is_terminal_trigger_input)
        {
            self.blur_settings_entity_input(cx);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SettingsWorkspaceEntity, TerminalTriggerRequest::*};
    use crate::SettingsInput::*;
    use gpui::{AppContext, TestAppContext};
    use oxideterm_quick_commands::{QuickCommandParameter, QuickCommandParameterKind as Kind};
    use oxideterm_terminal_triggers::{TerminalTriggerAction, TerminalTriggerMatchMode};

    #[gpui::test]
    fn trigger_variables_preserve_only_the_target_draft_and_skip_non_text_bindings(
        cx: &mut TestAppContext,
    ) {
        let settings = cx.new(SettingsWorkspaceEntity::new);
        settings.update(cx, |settings, cx| {
            let request =
                |settings: &mut SettingsWorkspaceEntity,
                 action,
                 cx: &mut gpui::Context<SettingsWorkspaceEntity>| {
                    settings.apply_terminal_trigger_request(action, false, |_| &[], cx)
                };
            request(settings, OpenNew, cx);
            settings
                .terminal_triggers
                .select_terminal_trigger_match_mode(TerminalTriggerMatchMode::Regex);
            let target = TerminalTriggerActionValue;
            assert_eq!(
                settings.next_terminal_trigger_input(true),
                Some(TerminalTriggerName)
            );
            assert_eq!(
                settings.next_terminal_trigger_input(false),
                Some(TerminalTriggerCooldownMs)
            );
            settings.focus_settings_entity_input(TerminalTriggerPattern, cx);
            assert_eq!(settings.next_terminal_trigger_input(true), Some(target));
            assert!(request(settings, ToggleVariables(target), cx).clear_ime);
            assert_eq!(settings.settings_entity_focused_input(), None);
            assert_eq!(settings.terminal_triggers.variable_menu, Some(target));
            settings.focus_settings_entity_input(target, cx);
            assert_eq!(settings.terminal_triggers.variable_menu, None);
            settings.replace_settings_entity_input(target, None, "send old!", cx);
            assert!(!request(settings, ToggleVariables(target), cx).clear_ime);
            assert!(settings.dismiss_trigger_variables(cx));
            assert!(!settings.dismiss_trigger_variables(cx));
            settings.replace_settings_entity_input(target, Some(5..8), "${match}", cx);
            assert_eq!(
                settings
                    .terminal_triggers
                    .editor_input_value(target)
                    .as_deref(),
                Some("send ${match}!")
            );
            request(settings, ToggleVariables(target), cx);
            request(settings, BlurInput, cx);
            assert_eq!(settings.settings_entity_focused_input(), None);
            assert_eq!(settings.terminal_triggers.variable_menu, None);

            let state = &mut settings.terminal_triggers;
            state.select_terminal_trigger_action(TerminalTriggerAction::RunQuickCommand {
                quick_command_id: "command".into(),
                bindings: Default::default(),
            });
            state.parameters = vec![
                QuickCommandParameter {
                    name: "env".into(),
                    kind: Kind::Choice,
                    choices: vec!["dev".into()],
                    ..Default::default()
                },
                QuickCommandParameter {
                    name: "token".into(),
                    kind: Kind::Secret,
                    ..Default::default()
                },
                QuickCommandParameter {
                    name: "path".into(),
                    kind: Kind::Text,
                    ..Default::default()
                },
            ];
            let choice = TerminalTriggerBinding(0);
            settings.focus_settings_entity_input(TerminalTriggerPattern, cx);
            assert_eq!(
                settings.next_terminal_trigger_input(true),
                Some(TerminalTriggerBinding(2))
            );
            request(settings, ToggleVariables(choice), cx);
            request(settings, SelectBinding(choice, "dev".into()), cx);
            assert_eq!(settings.settings_entity_focused_input(), None);
            assert!(!settings.focus_settings_entity_input(choice, cx));
            assert!(!settings.replace_settings_entity_input(choice, None, "x", cx));
            assert_eq!(
                settings
                    .terminal_triggers
                    .editor_input_value(choice)
                    .as_deref(),
                Some("dev")
            );
            request(settings, SelectBinding(choice, String::new()), cx);
            assert_eq!(
                settings
                    .terminal_triggers
                    .editor_input_value(choice)
                    .as_deref(),
                Some("")
            );

            settings.terminal_triggers.scope_picker_open = true;
            assert!(!settings.focus_settings_entity_input(TerminalTriggerName, cx));
            assert_eq!(
                settings.next_terminal_trigger_input(false),
                Some(TerminalTriggerConnectionSearch)
            );
            settings.focus_settings_entity_input(TerminalTriggerConnectionSearch, cx);
            assert_eq!(
                settings.next_terminal_trigger_input(true),
                Some(TerminalTriggerConnectionSearch)
            );
        });
    }
}
