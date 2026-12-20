// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::NativeConversations;
use crate::conversation::{
    context::{
        AiRuntimeCommandRecord, AiTerminalPaneContext, AiTerminalReferenceSource,
        ai_local_os_label, ai_terminal_environment, build_reference_context,
        build_single_terminal_context, build_split_terminal_context, capture_command_records,
    },
    terminal_tools::capture_terminal_target,
};
use gpui::{App, Entity};
use oxideterm_ai::{
    AiReferenceMatch, ToolSessionId, infer_ai_cwd, tool_resources::AiTargetCapture,
};
use oxideterm_gpui_terminal::TerminalPane;
use oxideterm_settings::AiSettings;
use oxideterm_terminal::SerialSessionConfig;
use oxideterm_workspace::{PaneId, Tab, TabKind, TerminalSessionId};
use std::collections::HashMap;

pub fn ambient_budget(settings: &AiSettings) -> usize {
    let window = oxideterm_ai::model_context_window(
        settings.active_model.as_deref().unwrap_or_default(),
        &settings.model_context_windows,
        settings.active_provider_id.as_deref(),
        &settings.user_context_windows,
    );
    oxideterm_ai::agent::ambient_context_budget(window.max(1) as usize)
}
/// A borrowed view of the current tab tree. Text and selection are read only
/// for the requested context; no snapshot is retained across turns.
pub struct PaneContext<'a> {
    pub tabs: &'a [Tab],
    pub active: Option<&'a Tab>,
    pub panes: &'a HashMap<PaneId, Entity<TerminalPane>>,
}

impl PaneContext<'_> {
    fn terminal_tab(&self) -> Option<&Tab> {
        self.active.filter(|tab| {
            matches!(
                tab.kind,
                TabKind::LocalTerminal
                    | TabKind::SshTerminal
                    | TabKind::MoshTerminal
                    | TabKind::EtTerminal
                    | TabKind::Workspace
            )
        })
    }

    pub fn available(&self) -> bool {
        self.terminal_tab()
            .and_then(|tab| tab.active_pane_id)
            .is_some_and(|id| self.panes.contains_key(&id))
    }

    pub fn split(&self) -> bool {
        self.terminal_tab()
            .and_then(|tab| tab.root_pane.as_ref())
            .is_some_and(|root| root.pane_count() > 1)
    }

    fn text(&self, pane: PaneId, cx: &App) -> Option<String> {
        Some(self.panes.get(&pane)?.read(cx).visible_text_snapshot())
            .filter(|text| !text.trim().is_empty())
    }

    fn selection(&self, pane: PaneId, cx: &App) -> Option<String> {
        self.panes
            .get(&pane)?
            .read(cx)
            .selected_text_snapshot()
            .filter(|text| !text.trim().is_empty())
    }

    pub fn references(&self, references: &[AiReferenceMatch], cx: &App) -> Option<String> {
        build_reference_context(references, |source| {
            let tab = self.active?;
            match source {
                AiTerminalReferenceSource::Pane(index) => {
                    let mut panes = Vec::new();
                    tab.root_pane.as_ref()?.collect_pane_ids(&mut panes);
                    self.text(*panes.get(index)?, cx)
                }
                AiTerminalReferenceSource::ActiveSelection => {
                    self.selection(tab.active_pane_id?, cx)
                }
                AiTerminalReferenceSource::ActiveBuffer => self.text(tab.active_pane_id?, cx),
            }
        })
    }

    pub fn selected(
        &self,
        all_panes: bool,
        settings: &AiSettings,
        label: impl Fn(PaneId) -> String,
        cx: &App,
    ) -> Option<String> {
        if !self.available() {
            return None;
        }
        let tab = self.active?;
        let active = tab.active_pane_id?;
        let selection = self.selection(active, cx);
        if all_panes && self.split() {
            let root = tab.root_pane.as_ref()?;
            let mut panes = Vec::new();
            root.collect_pane_ids(&mut panes);
            if panes.len() > 1 {
                return build_split_terminal_context(
                    selection,
                    panes.into_iter().filter_map(|pane| {
                        Some(AiTerminalPaneContext {
                            pane,
                            session: root.session_id_for_pane(pane),
                            active: pane == active,
                            buffer: self.text(pane, cx)?,
                            environment: ai_terminal_environment(
                                self.panes.get(&pane)?.read(cx).session_kind(),
                                ai_local_os_label(),
                            ),
                            label: label(pane),
                        })
                    }),
                );
            }
        }
        build_single_terminal_context(
            selection,
            self.text(active, cx).as_deref(),
            ambient_budget(settings),
        )
    }

    pub fn cwd(&self, cx: &App) -> Option<String> {
        infer_ai_cwd(&self.text(self.active?.active_pane_id?, cx)?)
    }

    pub fn environment_prompt<'a>(
        &self,
        active_tab: Option<&TabKind>,
        active_pane: Option<PaneId>,
        ssh_endpoint: impl FnOnce() -> Option<(&'a str, &'a str, u16)>,
        is_container: impl Fn(oxideterm_workspace::TabId) -> bool,
        ide: Option<crate::conversation::context::AiIdeContext>,
        sftp: Option<(String, Vec<String>)>,
        cx: &App,
    ) -> String {
        use crate::conversation::context::{AiEnvironmentSnapshot, build_environment_prompt};
        let terminal_kind = active_pane
            .and_then(|id| self.panes.get(&id))
            .map(|pane| pane.read(cx).session_kind());
        let ssh_endpoint = terminal_kind
            .filter(|kind| *kind == oxideterm_terminal::TerminalSessionKind::SshPty)
            .and_then(|_| ssh_endpoint());
        build_environment_prompt(
            AiEnvironmentSnapshot {
                local_os: ai_local_os_label(),
                active_tab: active_tab.map(oxideterm_ai::tool_resources::ai_tab_kind_label),
                cwd: self.cwd(cx),
                terminal: terminal_kind
                    .map(|kind| ai_terminal_environment(kind, ai_local_os_label())),
                ssh_endpoint,
                tab_count: self.tabs.iter().filter(|tab| is_container(tab.id)).count(),
                terminal_count: self.panes.len(),
                ide,
                sftp,
            },
            self.command_records(cx),
        )
    }

    // Keep pane iteration order and exclude parked sessions without walking all
    // tabs again for each pane.
    pub fn command_records(&self, cx: &App) -> Vec<AiRuntimeCommandRecord> {
        let mut mounted = std::collections::HashSet::with_capacity(self.panes.len());
        for root in self.tabs.iter().filter_map(|tab| tab.root_pane.as_ref()) {
            root.visit_leaves(&mut |id, session| {
                if session.is_some() {
                    mounted.insert(id);
                }
            });
        }
        capture_command_records(
            self.panes
                .iter()
                .filter(|(id, _)| mounted.contains(*id))
                .flat_map(|(_, pane)| pane.read(cx).ai_command_records()),
        )
    }

    /// Returns whether the turn requires a restricted workspace snapshot.
    /// Scope checks must precede even the screen and scrollback reads.
    #[must_use]
    pub fn append_terminal_targets<'a>(
        &self,
        targets: &mut Vec<AiTargetCapture<'a>>,
        conversations: &NativeConversations,
        session: Option<&ToolSessionId>,
        serial: &'a HashMap<TerminalSessionId, SerialSessionConfig>,
        label: impl Fn(PaneId) -> String,
        cx: &App,
    ) -> bool {
        let authority = conversations.authority.read(cx);
        let scoped = session.filter(|id| authority.is_agent_scoped_session(id));
        for tab in self.tabs {
            let Some(root) = tab.root_pane.as_ref() else {
                continue;
            };
            root.visit_leaves(&mut |pane, session| {
                let Some(id) = session else {
                    return;
                };
                if scoped.is_some_and(|turn| !authority.agent_can_observe_terminal(turn, id)) {
                    return;
                }
                let Some(entity) = self.panes.get(&pane) else {
                    return;
                };
                targets.push(capture_terminal_target(
                    entity.read(cx),
                    id,
                    tab.id,
                    pane,
                    label(pane),
                    serial.get(&id),
                ));
            });
        }
        scoped.is_some()
    }
}
