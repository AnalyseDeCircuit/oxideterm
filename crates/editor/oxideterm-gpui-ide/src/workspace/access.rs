// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use gpui::Window;
use oxideterm_gpui_ui::choice_dialog::{
    ChoiceDetails, ChoiceDialog, ChoiceIssue, choice_dialog_with_issue,
};
use oxideterm_ide_core::IdeFileErrorKind;
use oxideterm_ide_fs::{AgentUpdate, IdeBindStage, RemoteAccess};
use oxideterm_ssh::{CommandChannelState, SshConnectionHandle};
use oxideterm_theme::ThemeTokens;

enum AccessEvent {
    Channel(String),
    Route(NodeId),
}
impl EventEmitter<AccessEvent> for IdeWorkspaceEntity {}

impl IdeSurface {
    pub(crate) fn pending_ssh_access(handle: Option<&SshConnectionHandle>) -> Option<&'static str> {
        match handle.map(|h| h.command_channel_state()) {
            Some(CommandChannelState::Disabled) => Some("profiler.probe.disabled"),
            None | Some(CommandChannelState::Unknown) => Some("profiler.probe.channel_pending"),
            Some(CommandChannelState::Probing) => Some("profiler.probe.probing"),
            _ => None,
        }
    }
}

impl IdeLabels {
    fn ssh_access_issue(&self, handle: Option<&SshConnectionHandle>) -> Option<ChoiceIssue> {
        if let Some(key) = IdeSurface::pending_ssh_access(handle) {
            return Some(ChoiceIssue {
                index: 1,
                message: self.i18n.t(key),
                details: None,
            });
        }
        let handle = handle?;
        let (message, text) = self.probe_failure_text(
            IdeBindStage::ProbeChannels(handle.command_stream_failures()?),
            IdeFileErrorKind::Disconnected,
            handle.has_shell_login(),
        );
        Some(ChoiceIssue {
            index: 1,
            message,
            details: Some(ChoiceDetails {
                text,
                expand: self.i18n.t("profiler.probe.details"),
                collapse: self.i18n.t("connections.trace.failure.collapse"),
            }),
        })
    }
}

impl IdeWorkspaceEntity {
    pub fn command_channel_changed(&self, connection_id: &str, cx: &mut Context<Self>) {
        cx.emit(AccessEvent::Channel(connection_id.to_owned()));
        for entry in self.surfaces_by_tab.values() {
            if entry.surface.read(cx).awaiting_access_on(connection_id) {
                entry
                    .surface
                    .update(cx, |surface, cx| surface.refresh_ssh_access(cx));
            }
        }
    }

    pub fn access_route_changed(&self, node: &NodeId, cx: &mut Context<Self>) {
        cx.emit(AccessEvent::Route(node.clone()));
        for entry in self.surfaces_by_tab.values().filter(|e| &e.node_id == node) {
            entry
                .surface
                .update(cx, |surface, cx| surface.refresh_ssh_access(cx));
        }
    }

    pub fn choose_access(
        &self,
        node: NodeId,
        tokens: ThemeTokens,
        labels: IdeLabels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::Task<Option<RemoteAccess>> {
        let (events, mut updates) = tokio::sync::mpsc::unbounded_channel();
        let target = node.clone();
        let subscription = cx.subscribe_self(move |workspace, event: &AccessEvent, _| {
            let relevant = match event {
                AccessEvent::Channel(id) => workspace
                    .fs
                    .ide_connection(&target.0)
                    .is_some_and(|h| h.connection_id() == id),
                AccessEvent::Route(changed) => *changed == target,
            };
            if relevant {
                let _ = events.send(());
            }
        });
        let fs = self.fs.clone();
        let issue = move |labels: &IdeLabels| {
            let handle = fs.ide_connection(&node.0);
            labels.ssh_access_issue(handle.as_ref())
        };
        let update = AgentUpdate::available();
        let show = move |labels: &IdeLabels,
                         ssh_only: bool,
                         disabled: Option<ChoiceIssue>,
                         window: &mut Window,
                         cx: &mut App| {
            let dialog = if ssh_only {
                labels.ssh_access_dialog(update)
            } else {
                ChoiceDialog {
                    title: labels.access_title.clone(),
                    description: None,
                    choices: labels.access_modes.to_vec(),
                    cancel: labels.cancel.clone(),
                    confirm: labels.confirm.clone(),
                }
            };
            choice_dialog_with_issue(tokens, dialog, disabled, window, cx)
        };
        let first = show(&labels, false, issue(&labels), window, cx);
        let window = window.window_handle();
        cx.spawn(async move |_, cx| {
            let _subscription = subscription;
            let mut dialog = first;
            let mut ssh_only = false;
            loop {
                let (response, view) = dialog;
                tokio::pin!(response);
                loop {
                    tokio::select! {
                        choice = &mut response => {
                            match (ssh_only, choice?) {
                                (false, 0) => return Some(RemoteAccess::Sftp),
                                (false, _) => ssh_only = issue(&labels).is_none(),
                                (true, index) if issue(&labels).is_none() => {
                                    return IdeLabels::shell_access_choice(index, update);
                                }
                                (true, _) => ssh_only = false,
                            }
                            break;
                        }
                        Some(()) = updates.recv() => {
                            let disabled = issue(&labels);
                            if !ssh_only {
                                cx.update(|cx| view.set_issue(disabled, cx));
                            } else if disabled.is_some() {
                                cx.update(|cx| view.dismiss(cx));
                                ssh_only = false;
                                break;
                            }
                        }
                    }
                }
                dialog = window
                    .update(cx, |_, window, cx| {
                        (!window.has_pending_prompt()).then(|| {
                            show(
                                &labels,
                                ssh_only,
                                if ssh_only { None } else { issue(&labels) },
                                window,
                                cx,
                            )
                        })
                    })
                    .ok()??;
            }
        })
    }
}

impl IdeLabels {
    pub fn shell_access_choice(index: usize, update: Option<AgentUpdate>) -> Option<RemoteAccess> {
        match index {
            0 => Some(RemoteAccess::Commands),
            1 => Some(RemoteAccess::Agent),
            2 => update.map(RemoteAccess::UpdateAgent),
            _ => None,
        }
    }

    pub(crate) fn agent_update_label(&self, update: AgentUpdate) -> String {
        self.i18n
            .t("ide.agent_update_btn")
            .replace("{{version}}", &update.version())
    }

    pub fn shell_access_choices(&self, update: Option<AgentUpdate>) -> Vec<String> {
        let mut choices = self.agent_choices.to_vec();
        if let Some(update) = update {
            choices.push(self.agent_update_label(update));
        }
        choices
    }

    pub(crate) fn ssh_access_dialog(&self, update: Option<AgentUpdate>) -> ChoiceDialog {
        ChoiceDialog {
            title: self.access_modes[1].clone(),
            description: Some(self.agent_choice_hint.clone()),
            choices: self.shell_access_choices(update),
            cancel: self.cancel.clone(),
            confirm: self.confirm.clone(),
        }
    }
}
