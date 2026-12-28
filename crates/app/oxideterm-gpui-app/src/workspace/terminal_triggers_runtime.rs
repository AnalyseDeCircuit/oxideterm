use gpui::{AnyElement, App, Context, WeakEntity, div, prelude::*};
use oxideterm_gpui_terminal::TerminalPane;
use oxideterm_gpui_terminal_tools::triggers::{
    TerminalTriggerActionTarget, TriggerActivation, TriggerHost, TriggerScheduler,
    terminal_trigger_scope_applies,
};
use oxideterm_quick_commands::{QuickCommandRisk, prepare_quick_command};
use oxideterm_terminal::TerminalSessionKind;
use oxideterm_terminal_triggers::{
    ExpandedTriggerAction, SavedConnectionKind, SavedConnectionRef, TerminalTrigger,
    TriggerMatched, expand_command_body,
};
use zeroize::Zeroizing;

use super::{
    ConfirmDialogVariant, ConfirmDialogView, PaneId, TerminalNotice, TerminalNoticeVariant,
    TerminalSessionId, WorkspaceApp,
};
#[derive(Default)]
pub(super) struct TerminalTriggerRuntimeState {
    scheduler: TriggerScheduler,
    pending_quick_command: Option<PendingTriggerQuickCommand>,
    reported_compile_failure: bool,
}
struct PendingTriggerQuickCommand {
    target: TerminalTriggerActionTarget,
    trigger_id: String,
    generation: u64,
    quick_command_id: String,
    quick_command_updated_at: u64,
    validity: oxideterm_terminal_triggers::MatchValidity,
    command: Zeroizing<String>,
    rule_name: String,
    quick_command_name: String,
    risk: Option<QuickCommandRisk>,
}

impl TriggerHost for WorkspaceApp {
    fn scheduler(&mut self) -> &mut TriggerScheduler {
        &mut self.terminal_trigger_runtime.scheduler
    }
    fn deliver(
        &mut self,
        target: TerminalTriggerActionTarget,
        matched: TriggerMatched,
        cx: &mut Context<Self>,
    ) {
        self.execute_terminal_trigger_match(target, matched, TriggerActivation::Output, cx);
    }
    fn process_failed(&self, cx: &mut Context<Self>) {
        self.push_workspace_notice(
            TerminalNotice {
                title: self.i18n.t("terminal.triggers.launch_failed"),
                description: None,
                status_text: None,
                progress: None,
                variant: TerminalNoticeVariant::Error,
            },
            cx,
        );
    }
}
impl WorkspaceApp {
    pub(in crate::workspace) fn terminal_trigger_quick_command_pending(&self) -> bool {
        self.terminal_trigger_runtime
            .pending_quick_command
            .is_some()
    }

    pub(in crate::workspace) fn handle_terminal_trigger_matches(
        &mut self,
        pane_id: PaneId,
        session_id: TerminalSessionId,
        pane: WeakEntity<TerminalPane>,
        matches: Vec<TriggerMatched>,
        cx: &mut Context<Self>,
    ) {
        let target = TerminalTriggerActionTarget {
            pane_id,
            session_id,
            pane,
        };
        TriggerScheduler::dispatch(self, target, matches, cx);
    }
    fn execute_terminal_trigger_match(
        &mut self,
        target: TerminalTriggerActionTarget,
        matched: TriggerMatched,
        activation: TriggerActivation,
        cx: &mut Context<Self>,
    ) {
        if !matched.validity.is_current()
            || !self.terminal_trigger_target_is_live(&target, cx)
            || matched.generation() != self.terminal_trigger_runtime.scheduler.generation()
        {
            return;
        }
        let Some(trigger) = self
            .settings_workspace
            .read(cx)
            .terminal_triggers
            .snapshot
            .triggers
            .get(matched.source_index())
            .filter(|trigger| trigger.id == matched.trigger_id())
            .filter(|trigger| trigger.enabled)
            .cloned()
        else {
            return;
        };
        if !self.terminal_trigger_enabled_for_session(target.session_id, &trigger.id)
            || !self.terminal_trigger_applies_to_pane(target.pane_id, &trigger, cx)
        {
            return;
        }
        let Some(action) = activation.expand(&trigger, &matched) else {
            return;
        };
        match action {
            ExpandedTriggerAction::OpenUrl { url } => {
                if url::Url::parse(&url)
                    .is_ok_and(|parsed| matches!(parsed.scheme(), "http" | "https" | "mailto"))
                {
                    cx.open_url(&url);
                } else {
                    self.push_workspace_notice(
                        TerminalNotice {
                            title: self.i18n.t("settings_view.terminal.triggers.invalid_url"),
                            description: None,
                            status_text: None,
                            progress: None,
                            variant: TerminalNoticeVariant::Error,
                        },
                        cx,
                    );
                }
            }
            ExpandedTriggerAction::SendText { text, append_enter } => {
                let _ = target.pane.update(cx, |pane, cx| {
                    pane.send_trigger_text(&text, append_enter, cx)
                });
            }
            ExpandedTriggerAction::RunQuickCommand {
                quick_command_id,
                bindings,
            } => {
                self.run_terminal_trigger_quick_command(
                    target,
                    trigger.id,
                    trigger.name,
                    quick_command_id,
                    bindings,
                    &matched,
                    cx,
                );
            }
            ExpandedTriggerAction::LaunchLocalProcess { process } => {
                self.terminal_trigger_runtime.scheduler.launch(
                    process,
                    self.settings_store
                        .settings()
                        .terminal
                        .triggers
                        .explicit_shell_enabled,
                    &self.forwarding_runtime,
                    cx,
                );
            }
        }
    }

    pub(in crate::workspace) fn handle_terminal_trigger_interaction(
        &mut self,
        pane_id: PaneId,
        session_id: TerminalSessionId,
        pane: WeakEntity<TerminalPane>,
        matched: TriggerMatched,
        item: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.execute_terminal_trigger_match(
            TerminalTriggerActionTarget {
                pane_id,
                session_id,
                pane,
            },
            matched,
            item.map_or(TriggerActivation::Link, TriggerActivation::Menu),
            cx,
        );
    }

    fn terminal_trigger_target_is_live(
        &self,
        target: &TerminalTriggerActionTarget,
        cx: &App,
    ) -> bool {
        let Some(target_entity_id) = target.entity_id() else {
            return false;
        };
        let tab_host = self.tab_host.read(cx);
        let registered_target_matches = tab_host
            .panes()
            .get(&target.pane_id)
            .is_some_and(|pane| pane.entity_id() == target_entity_id);
        registered_target_matches
            && tab_host
                .terminal_location(target.session_id)
                .is_some_and(|location| location.pane_id == target.pane_id)
    }

    fn terminal_trigger_enabled_for_session(
        &self,
        session_id: TerminalSessionId,
        trigger_id: &str,
    ) -> bool {
        self.terminal_trigger_runtime
            .scheduler
            .enabled(session_id, trigger_id)
    }
    pub(in crate::workspace) fn set_terminal_trigger_session_override(
        &mut self,
        session_id: TerminalSessionId,
        trigger_id: String,
        enabled: bool,
    ) {
        self.terminal_trigger_runtime
            .scheduler
            .set_enabled(session_id, trigger_id, enabled);
    }
    pub(in crate::workspace) fn clear_terminal_trigger_session_overrides(
        &mut self,
        session_id: TerminalSessionId,
    ) {
        self.terminal_trigger_runtime
            .scheduler
            .clear_session(session_id);
    }
    pub(in crate::workspace) fn terminal_trigger_effective_enabled_for_pane(
        &self,
        pane_id: PaneId,
        trigger_id: &str,
        cx: &App,
    ) -> bool {
        let globally_enabled = self
            .settings_workspace
            .read(cx)
            .terminal_triggers
            .snapshot
            .triggers
            .iter()
            .find(|trigger| trigger.id == trigger_id)
            .is_some_and(|trigger| trigger.enabled);
        if !globally_enabled {
            return false;
        }
        let Some(session_id) = self.session_id_for_pane(pane_id, cx) else {
            return false;
        };
        self.terminal_trigger_enabled_for_session(session_id, trigger_id)
    }

    pub(in crate::workspace) fn terminal_trigger_applies_to_pane(
        &self,
        pane_id: PaneId,
        trigger: &TerminalTrigger,
        cx: &App,
    ) -> bool {
        if !self.discovery_pane_allows_target(pane_id, cx) {
            return false;
        }
        let is_local = self
            .tab_host
            .read(cx)
            .panes()
            .get(&pane_id)
            .is_some_and(|pane| {
                let pane = pane.read(cx);
                pane.session_kind() == TerminalSessionKind::LocalPty
                    && !self
                        .plugin_entity
                        .read(cx)
                        .discovery_terminal(&pane.shared_session())
            });
        let saved_connection = self
            .session_id_for_pane(pane_id, cx)
            .and_then(|session_id| self.terminal_saved_connection_refs.get(&session_id));
        terminal_trigger_scope_applies(&trigger.scope, is_local, saved_connection)
    }

    pub(in crate::workspace) fn register_terminal_saved_connection(
        &mut self,
        session_id: TerminalSessionId,
        kind: SavedConnectionKind,
        id: String,
        cx: &mut Context<Self>,
    ) {
        let saved_profile_id = id.clone();
        self.terminal_saved_connection_refs
            .insert(session_id, SavedConnectionRef { kind, id });
        self.bind_saved_console_command_history(session_id, cx);
        if matches!(
            kind,
            SavedConnectionKind::Mosh
                | SavedConnectionKind::Et
                | SavedConnectionKind::Telnet
                | SavedConnectionKind::Serial
                | SavedConnectionKind::Ble
        ) {
            self.standalone_connections.replace_with_saved_profile(
                crate::workspace::standalone_connections::StandaloneConnectionSurface::Terminal(
                    session_id,
                ),
                saved_profile_id,
                &self.connection_store,
            );
        }
        if let Some(location) = self.tab_host.read(cx).terminal_location(session_id) {
            self.refresh_terminal_trigger_pane(location.pane_id, cx);
        }
    }

    pub(in crate::workspace) fn refresh_terminal_trigger_runtime(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.terminal_trigger_runtime.scheduler.refresh();
        self.terminal_trigger_runtime.reported_compile_failure = false;
        self.terminal_trigger_runtime.pending_quick_command = None;
        let mut locations = Vec::with_capacity(self.tab_host.read(cx).panes().len());
        oxideterm_gpui_terminal_tools::targets::visit_targets(self.tabs(cx), |_, pane, session| {
            if let Some(session) = session {
                locations.push((pane, session));
            }
        });
        for (pane, session) in locations {
            self.install_trigger_rules(pane, session, cx);
        }
    }
    pub(in crate::workspace) fn shutdown_terminal_trigger_runtime(&mut self) {
        // Workspace release cancels timers and aborts every still-running local child.
        self.terminal_trigger_runtime.scheduler.shutdown();
        self.terminal_trigger_runtime.pending_quick_command = None;
    }
    pub(in crate::workspace) fn refresh_terminal_trigger_pane(
        &mut self,
        pane_id: PaneId,
        cx: &mut Context<Self>,
    ) {
        let Some(session_id) = self.session_id_for_pane(pane_id, cx) else {
            return;
        };
        self.install_trigger_rules(pane_id, session_id, cx);
    }

    fn install_trigger_rules(
        &mut self,
        pane_id: PaneId,
        session_id: TerminalSessionId,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.tab_host.read(cx).panes().get(&pane_id).cloned() else {
            return;
        };
        let snapshot = &self.settings_workspace.read(cx).terminal_triggers.snapshot;
        let rules = if snapshot.triggers.is_empty()
            || !self.discovery_session_allows_target(pane_id, Some(session_id), cx)
        {
            None
        } else {
            // Discovery PTYs were excluded above. Only matcher data is shared, never stream state.
            let is_local = pane.read(cx).session_kind() == TerminalSessionKind::LocalPty;
            let saved = self.terminal_saved_connection_refs.get(&session_id);
            match self.terminal_trigger_runtime.scheduler.rules_for(
                snapshot,
                session_id,
                is_local,
                saved,
                self.terminal
                    .read(cx)
                    .quick_commands
                    .store
                    .command_versions
                    .clone(),
            ) {
                Ok(rules) => rules,
                Err(_) => {
                    if !self.terminal_trigger_runtime.reported_compile_failure {
                        self.terminal_trigger_runtime.reported_compile_failure = true;
                        self.push_workspace_notice(
                            TerminalNotice {
                                title: self
                                    .i18n
                                    .t("settings_view.terminal.triggers.validation_failed"),
                                description: None,
                                status_text: None,
                                progress: None,
                                variant: TerminalNoticeVariant::Error,
                            },
                            cx,
                        );
                    }
                    None
                }
            }
        };
        pane.update(cx, |pane, cx| pane.set_trigger_rules(rules, cx));
    }

    pub(in crate::workspace) fn toggle_terminal_trigger_for_pane(
        &mut self,
        pane_id: PaneId,
        trigger_id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(session_id) = self.session_id_for_pane(pane_id, cx) else {
            return;
        };
        let enabled = !self.terminal_trigger_effective_enabled_for_pane(pane_id, trigger_id, cx);
        self.set_terminal_trigger_session_override(session_id, trigger_id.to_string(), enabled);
        self.refresh_terminal_trigger_pane(pane_id, cx);
        cx.notify();
    }

    fn run_terminal_trigger_quick_command(
        &mut self,
        target: TerminalTriggerActionTarget,
        trigger_id: String,
        rule_name: String,
        quick_command_id: String,
        bindings: std::collections::BTreeMap<String, Zeroizing<String>>,
        matched: &TriggerMatched,
        cx: &mut Context<Self>,
    ) {
        let Some(mut quick_command) = self
            .terminal
            .read(cx)
            .quick_commands
            .store
            .commands
            .iter()
            .find(|command| command.id == quick_command_id)
            .cloned()
        else {
            return;
        };
        let Ok(mut command_template) = expand_command_body(&quick_command.command, matched) else {
            return;
        };
        let Some(context) = self.quick_command_execution_context(
            target.pane_id,
            oxideterm_quick_commands::QuickCommandContextNeeds::for_template(&command_template),
            cx,
        ) else {
            return;
        };
        let prepared = if matched.is_output() {
            oxideterm_quick_commands::prepare_trigger_quick_command(
                &quick_command,
                command_template,
                &context,
                &bindings,
            )
        } else {
            std::mem::swap(&mut quick_command.command, &mut command_template);
            let prepared = prepare_quick_command(&quick_command, &[context], &bindings);
            std::mem::swap(&mut quick_command.command, &mut command_template);
            prepared
        };
        let Ok(prepared) = prepared else {
            self.push_workspace_notice(
                TerminalNotice {
                    title: self.i18n.t("terminal.triggers.quick_command_data_missing"),
                    description: None,
                    status_text: None,
                    progress: None,
                    variant: TerminalNoticeVariant::Error,
                },
                cx,
            );
            return;
        };
        let template_requires_confirmation = prepared.confirmation_required;
        let Some(prepared_target) = prepared.targets.into_iter().next() else {
            return;
        };
        let command = prepared_target.command;
        let risk = prepared_target.risk;
        let requires_confirmation = template_requires_confirmation
            || self
                .settings_store
                .settings()
                .terminal
                .command_bar
                .quick_commands_confirm_before_run;
        if requires_confirmation {
            if self
                .terminal_trigger_runtime
                .pending_quick_command
                .is_some()
            {
                return;
            }
            self.terminal_trigger_runtime.pending_quick_command =
                Some(PendingTriggerQuickCommand {
                    target,
                    trigger_id,
                    generation: matched.generation(),
                    quick_command_id,
                    quick_command_updated_at: quick_command.updated_at,
                    validity: matched.validity.clone(),
                    command,
                    rule_name,
                    quick_command_name: quick_command.name,
                    risk,
                });
            self.reset_standard_confirm_focus();
            cx.notify();
            return;
        }
        let _ = target
            .pane
            .update(cx, |pane, cx| pane.send_trigger_text(&command, true, cx));
    }

    pub(in crate::workspace) fn cancel_terminal_trigger_quick_command(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.terminal_trigger_runtime.pending_quick_command = None;
        self.clear_standard_confirm_focus();
        cx.notify();
    }

    pub(in crate::workspace) fn handle_terminal_trigger_quick_command_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.handle_standard_confirm_key(event, cx) {
            Some(super::ConfirmKeyboardAction::Cancel) => {
                self.cancel_terminal_trigger_quick_command(cx);
                true
            }
            Some(super::ConfirmKeyboardAction::Confirm) => {
                self.confirm_terminal_trigger_quick_command(cx);
                true
            }
            Some(super::ConfirmKeyboardAction::Handled) => true,
            None => false,
        }
    }

    pub(in crate::workspace) fn confirm_terminal_trigger_quick_command(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self.terminal_trigger_runtime.pending_quick_command.take() else {
            return;
        };
        self.clear_standard_confirm_focus();
        let quick_command_is_current = self
            .terminal
            .read(cx)
            .quick_commands
            .store
            .commands
            .iter()
            .any(|command| {
                command.id == pending.quick_command_id
                    && command.updated_at == pending.quick_command_updated_at
            });
        let current_trigger = self
            .settings_workspace
            .read(cx)
            .terminal_triggers
            .snapshot
            .triggers
            .iter()
            .find(|trigger| trigger.id == pending.trigger_id && trigger.enabled)
            .cloned();
        let trigger_is_current = pending.generation
            == self.terminal_trigger_runtime.scheduler.generation()
            && current_trigger.as_ref().is_some_and(|trigger| {
                self.terminal_trigger_applies_to_pane(pending.target.pane_id, trigger, cx)
            });
        if pending.validity.is_current()
            && quick_command_is_current
            && trigger_is_current
            && self.terminal_trigger_enabled_for_session(
                pending.target.session_id,
                &pending.trigger_id,
            )
            && self.terminal_trigger_target_is_live(&pending.target, cx)
        {
            let _ = pending.target.pane.update(cx, |pane, cx| {
                pane.send_trigger_text(&pending.command, true, cx)
            });
        }
        cx.notify();
    }

    pub(in crate::workspace) fn render_terminal_trigger_quick_command_confirm(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let pending = self
            .terminal_trigger_runtime
            .pending_quick_command
            .as_ref()?;
        let risk_key = match pending.risk {
            Some(QuickCommandRisk::High) => "terminal.triggers.risk_high",
            Some(QuickCommandRisk::Medium) => "terminal.triggers.risk_medium",
            None => "terminal.triggers.risk_configured",
        };
        let description = self
            .i18n
            .t("terminal.triggers.risky_quick_command_description")
            .replace("{{trigger}}", &pending.rule_name)
            .replace("{{command}}", &pending.quick_command_name)
            .replace("{{risk}}", &self.i18n.t(risk_key));
        Some(
            oxideterm_gpui_ui::confirm::confirm_dialog_with_focus(
                &self.tokens,
                ConfirmDialogView {
                    variant: ConfirmDialogVariant::Danger,
                    title: div()
                        .child(self.i18n.t("terminal.triggers.risky_quick_command_title"))
                        .into_any_element(),
                    description: Some(div().child(description).into_any_element()),
                    cancel_label: div()
                        .child(self.i18n.t("terminal.triggers.cancel"))
                        .into_any_element(),
                    confirm_label: div()
                        .child(self.i18n.t("terminal.triggers.run"))
                        .into_any_element(),
                },
                self.standard_confirm_focus(),
                cx.listener(|workspace, _event, _window, cx| {
                    workspace.cancel_terminal_trigger_quick_command(cx);
                    cx.stop_propagation();
                }),
                cx.listener(|workspace, _event, _window, cx| {
                    workspace.confirm_terminal_trigger_quick_command(cx);
                    cx.stop_propagation();
                }),
            )
            .into_any_element(),
        )
    }
}
