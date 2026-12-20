// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    broadcast::{TerminalBroadcastEntry, TerminalBroadcastState},
    execution,
};
use oxideterm_connections::ConnectionStore;
use oxideterm_gpui_terminal::TerminalPane;
use oxideterm_quick_commands::{
    QuickCommandContextValues, QuickCommandTargetContext, QuickCommandTargetProtocol,
};
use oxideterm_terminal::TerminalSessionKind;
use oxideterm_workspace::{PaneId, Tab, TerminalSessionId};
use std::collections::HashSet;
use zeroize::Zeroizing;

pub fn terminal_broadcast_target_ref(
    saved: &oxideterm_terminal_triggers::SavedConnectionRef,
) -> oxideterm_settings::TerminalBroadcastTargetRef {
    let kind = match saved.kind {
        oxideterm_terminal_triggers::SavedConnectionKind::Ssh => {
            oxideterm_settings::TerminalBroadcastTargetKind::Ssh
        }
        oxideterm_terminal_triggers::SavedConnectionKind::Mosh => {
            oxideterm_settings::TerminalBroadcastTargetKind::Mosh
        }
        oxideterm_terminal_triggers::SavedConnectionKind::Et => {
            oxideterm_settings::TerminalBroadcastTargetKind::Et
        }
        oxideterm_terminal_triggers::SavedConnectionKind::Telnet => {
            oxideterm_settings::TerminalBroadcastTargetKind::Telnet
        }
        oxideterm_terminal_triggers::SavedConnectionKind::Serial => {
            oxideterm_settings::TerminalBroadcastTargetKind::Serial
        }
        oxideterm_terminal_triggers::SavedConnectionKind::Ble => {
            oxideterm_settings::TerminalBroadcastTargetKind::Ble
        }
    };
    oxideterm_settings::TerminalBroadcastTargetRef {
        kind,
        saved_connection_id: saved.id.clone(),
    }
}

pub fn resolve_terminal_broadcast_entries(
    members: &[oxideterm_settings::TerminalBroadcastTargetRef],
    entries: Vec<TerminalBroadcastEntry>,
) -> Vec<PaneId> {
    // Membership is durable, but delivery borrows only currently registered pane consumers.
    let members = members.iter().collect::<HashSet<_>>();
    entries
        .into_iter()
        .filter_map(|entry| {
            entry
                .saved_connection
                .as_ref()
                .filter(|target| members.contains(target))
                .map(|_| entry.pane_id)
        })
        .collect()
}

// Keep tab order for the preview and dispatch. Never retain pane identities across requests.
pub fn visit_targets(tabs: &[Tab], mut visit: impl FnMut(&Tab, PaneId, Option<TerminalSessionId>)) {
    for tab in tabs {
        if let Some(root) = &tab.root_pane {
            root.visit_leaves(&mut |id, session| visit(tab, id, session));
        }
    }
}

impl TerminalBroadcastState {
    pub fn ordered_targets(
        &self,
        tabs: &[Tab],
        source: PaneId,
        mut eligible: impl FnMut(PaneId) -> bool,
        mut push: impl FnMut(PaneId, Option<TerminalSessionId>),
    ) {
        let targets = self.sync_groups().targets(source);
        if targets.is_empty() {
            return;
        }
        let targets = targets.into_iter().collect::<HashSet<_>>();
        visit_targets(tabs, |_, id, session| {
            if targets.contains(&id) && eligible(id) {
                push(id, session);
            }
        });
    }
    pub fn target_group_name(
        &self,
        pane_id: PaneId,
        groups: &[oxideterm_settings::TerminalBroadcastGroup],
    ) -> Option<String> {
        self.sync_groups()
            .member(pane_id)?
            .group
            .and_then(|id| groups.iter().find(|group| group.id == id))
            .map(|group| group.name.clone())
    }
}

pub struct SshLabel<'a> {
    pub host: &'a str,
    pub username: &'a str,
    pub port: u16,
    pub title: &'a str,
}
impl SshLabel<'_> {
    pub fn label(&self) -> String {
        format!(
            "{} · {}@{}:{}",
            self.title, self.username, self.host, self.port
        )
    }
}

pub fn provider_context(
    pane_id: PaneId,
    pane: &TerminalPane,
    title: &str,
    selected_group_name: Option<String>,
) -> QuickCommandTargetContext {
    // A provider PTY identifies the target, but its local helper cannot supply remote host or cwd.
    QuickCommandTargetContext {
        target_id: pane_id.to_string(),
        label: title.to_owned(),
        protocol: None,
        values: QuickCommandContextValues {
            connection: Some(Zeroizing::new(title.to_owned())),
            group: selected_group_name.map(Zeroizing::new),
            selection: pane.selected_text_snapshot().map(Zeroizing::new),
            ..Default::default()
        },
    }
}

pub fn quick_command_context(
    pane_id: PaneId,
    pane: &TerminalPane,
    selected_group_name: Option<String>,
    node: Option<SshLabel<'_>>,
    saved: Option<&oxideterm_terminal_triggers::SavedConnectionRef>,
    store: &ConnectionStore,
) -> QuickCommandTargetContext {
    let mut values = QuickCommandContextValues {
        cwd: pane.current_working_directory().map(Zeroizing::new),
        host: pane.current_working_directory_host().map(Zeroizing::new),
        connection: Some(Zeroizing::new(pane.title().to_string())),
        group: selected_group_name.map(Zeroizing::new),
        selection: pane.selected_text_snapshot().map(Zeroizing::new),
        ..QuickCommandContextValues::default()
    };
    let mut protocol = match pane.session_kind() {
        TerminalSessionKind::LocalPty => QuickCommandTargetProtocol::Local,
        TerminalSessionKind::SshPty => QuickCommandTargetProtocol::Ssh,
        TerminalSessionKind::Telnet => QuickCommandTargetProtocol::Telnet,
        TerminalSessionKind::Mosh => QuickCommandTargetProtocol::Mosh,
        TerminalSessionKind::Et => QuickCommandTargetProtocol::Et,
        TerminalSessionKind::Serial => QuickCommandTargetProtocol::Serial,
        TerminalSessionKind::Ble => QuickCommandTargetProtocol::Ble,
        TerminalSessionKind::ContainerExec => QuickCommandTargetProtocol::Container,
        TerminalSessionKind::SftpConsole => QuickCommandTargetProtocol::Ssh,
    };
    if pane.is_tmux_control_mode() {
        protocol = QuickCommandTargetProtocol::Tmux;
    }
    if let Some(node) = &node {
        // Temporary SSH sessions have endpoint metadata even before the shell reports a cwd.
        values.host = Some(Zeroizing::new(node.host.to_owned()));
        values.username = Some(Zeroizing::new(node.username.to_owned()));
        values.port = Some(node.port);
        values.connection = Some(Zeroizing::new(node.title.to_owned()));
    }
    if let Some(saved) = saved {
        execution::apply_saved_quick_command_context(
            store,
            &terminal_broadcast_target_ref(saved),
            &mut values,
        );
    }
    QuickCommandTargetContext {
        target_id: pane_id.to_string(),
        label: node
            .map(|node| node.label())
            .unwrap_or_else(|| pane.title().to_string()),
        protocol: Some(protocol),
        values,
    }
}
