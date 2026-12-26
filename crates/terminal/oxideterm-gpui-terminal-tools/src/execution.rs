// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_connections::ConnectionStore;
use oxideterm_quick_commands::{
    PreparedQuickCommand, QuickCommand, QuickCommandContextValues, QuickCommandTargetContext,
    prepare_quick_command,
};
use oxideterm_terminal::TerminalCommandMarkDetectionSource;
use oxideterm_workspace::PaneId;
use zeroize::Zeroizing;

pub fn prepare_immediate(
    command: &QuickCommand,
    target_contexts: &[(PaneId, QuickCommandTargetContext)],
    global_confirmation: bool,
) -> Option<PreparedQuickCommand> {
    let [(_, context)] = target_contexts else {
        return None;
    };
    if !command.parameters.is_empty()
        || command.command.contains("{{")
        || (global_confirmation && command.send_enter)
        || command.confirmation == oxideterm_quick_commands::QuickCommandConfirmationPolicy::Always
    {
        return None;
    }
    let prepared =
        prepare_quick_command(command, std::slice::from_ref(context), &Default::default()).ok()?;
    (!prepared.confirmation_required
        && !prepared.targets.is_empty()
        && prepared.unavailable_targets.is_empty())
    .then_some(prepared)
}
pub fn dispatch_prepared(
    prepared: PreparedQuickCommand,
    target_contexts: &[(PaneId, QuickCommandTargetContext)],
    active_pane_id: Option<PaneId>,
    handoff_commands: &[String],
    send: impl FnMut(PaneId, &str, TerminalCommandMarkDetectionSource, Option<&str>) -> bool,
) -> (usize, bool) {
    let focus = !prepared.send_enter
        || prepared
            .targets
            .first()
            .and_then(|target| terminal_command_executable(&target.command))
            .is_some_and(|command| handoff_commands.contains(&command));
    let target_count = prepared.targets.len();
    // Keep the first matching pane and prepared order, even for duplicate IDs.
    // A missing target still counts against the batch audit total.
    let mut panes = std::collections::HashMap::with_capacity(target_contexts.len());
    for (pane_id, context) in target_contexts {
        panes.entry(context.target_id.as_str()).or_insert(*pane_id);
    }
    let targets = prepared.targets.into_iter().filter_map(|target| {
        panes
            .get(target.target_id.as_str())
            .map(|id| (*id, target.command))
    });
    (
        dispatch_quick_command_batch(
            &prepared.command_id,
            targets,
            target_count,
            active_pane_id,
            send,
        ),
        focus,
    )
}
pub fn dispatch_quick_command_batch(
    command_id: &str,
    targets: impl IntoIterator<Item = (PaneId, Zeroizing<String>)>,
    target_count: usize,
    active_pane_id: Option<PaneId>,
    mut send: impl FnMut(PaneId, &str, TerminalCommandMarkDetectionSource, Option<&str>) -> bool,
) -> usize {
    let mut batch = oxideterm_audit::AuditOperation::begin(
        oxideterm_audit::AuditCategory::Automation,
        "quick_command_batch",
        None,
        Some(command_id),
    );
    let parent_id = batch.id().map(str::to_string);
    let mut sent_count = 0usize;
    for (pane_id, command) in targets {
        let source = if Some(pane_id) == active_pane_id {
            TerminalCommandMarkDetectionSource::QuickCommand
        } else {
            TerminalCommandMarkDetectionSource::Broadcast
        };
        if send(pane_id, &command, source, parent_id.as_deref()) {
            sent_count += 1;
        }
    }
    batch.summary(&format!(
        "config={command_id}; targets={target_count}; sent={sent_count}"
    ));
    batch.finish(
        if sent_count == target_count && target_count > 0 {
            oxideterm_audit::AuditOutcome::Sent
        } else if sent_count > 0 {
            oxideterm_audit::AuditOutcome::Partial
        } else {
            oxideterm_audit::AuditOutcome::Failed
        },
        oxideterm_audit::AuditEvidence::Dispatch,
        None,
        None,
    );
    sent_count
}

#[derive(Default)]
pub struct BatchLookup {
    profiles: std::collections::HashMap<
        oxideterm_settings::TerminalBroadcastTargetKind,
        std::collections::HashMap<String, usize>,
    >,
    names: std::cell::OnceCell<std::collections::HashMap<uuid::Uuid, String>>,
}
impl BatchLookup {
    pub fn group_name(
        &self,
        id: uuid::Uuid,
        groups: &[oxideterm_settings::TerminalBroadcastGroup],
    ) -> Option<String> {
        self.names
            .get_or_init(|| groups.iter().map(|g| (g.id, g.name.clone())).collect())
            .get(&id)
            .cloned()
    }
}
pub fn apply_saved_quick_command_context(
    batch: Option<&mut BatchLookup>,
    store: &ConnectionStore,
    saved: &oxideterm_settings::TerminalBroadcastTargetRef,
    values: &mut QuickCommandContextValues,
) {
    use oxideterm_settings::TerminalBroadcastTargetKind;
    macro_rules! profile {
        ($profiles:ident) => {{
            let rows = store.$profiles();
            if let Some(batch) = batch {
                let index = batch.profiles.entry(saved.kind).or_insert_with(|| {
                    let mut by_id = std::collections::HashMap::new();
                    for (i, p) in rows.iter().enumerate() {
                        by_id.entry(p.id.clone()).or_insert(i);
                    }
                    by_id
                });
                index
                    .get(&saved.saved_connection_id)
                    .and_then(|&i| rows.get(i))
            } else {
                rows.iter().find(|p| p.id == saved.saved_connection_id)
            }
        }};
    }
    match saved.kind {
        TerminalBroadcastTargetKind::Ssh => {
            if let Some(connection) = store.get(&saved.saved_connection_id) {
                values.host = Some(Zeroizing::new(connection.host.clone()));
                values.username = Some(Zeroizing::new(connection.username.clone()));
                values.port = Some(connection.port);
                values.connection = Some(Zeroizing::new(connection.name.clone()));
                values.group = connection
                    .group
                    .clone()
                    .map(Zeroizing::new)
                    .or_else(|| values.group.clone());
            }
        }
        TerminalBroadcastTargetKind::Mosh => {
            if let Some(profile) = profile!(mosh_profiles) {
                values.host = Some(Zeroizing::new(profile.host.clone()));
                values.username = Some(Zeroizing::new(profile.username.clone()));
                values.port = Some(profile.ssh_port);
                values.connection = Some(Zeroizing::new(profile.name.clone()));
                values.group = profile
                    .group
                    .clone()
                    .map(Zeroizing::new)
                    .or_else(|| values.group.clone());
            }
        }
        TerminalBroadcastTargetKind::Et => {
            if let Some(profile) = profile!(et_profiles) {
                values.host = Some(Zeroizing::new(profile.host.clone()));
                values.username = Some(Zeroizing::new(profile.username.clone()));
                values.port = Some(profile.ssh_port);
                values.connection = Some(Zeroizing::new(profile.name.clone()));
                values.group = profile
                    .group
                    .clone()
                    .map(Zeroizing::new)
                    .or_else(|| values.group.clone());
            }
        }
        TerminalBroadcastTargetKind::Telnet => {
            if let Some(profile) = profile!(telnet_profiles) {
                values.host = Some(Zeroizing::new(profile.host.clone()));
                values.port = Some(profile.port);
                values.connection = Some(Zeroizing::new(profile.name.clone()));
                values.group = profile
                    .group
                    .clone()
                    .map(Zeroizing::new)
                    .or_else(|| values.group.clone());
            }
        }
        TerminalBroadcastTargetKind::Serial => {
            if let Some(profile) = profile!(serial_profiles) {
                values.host = Some(Zeroizing::new(profile.port_path.clone()));
                values.connection = Some(Zeroizing::new(profile.name.clone()));
                values.group = profile
                    .group
                    .clone()
                    .map(Zeroizing::new)
                    .or_else(|| values.group.clone());
            }
        }
        TerminalBroadcastTargetKind::Ble => {
            if let Some(profile) = profile!(ble_profiles) {
                values.connection = Some(Zeroizing::new(profile.name.clone()));
                values.group = profile
                    .group
                    .clone()
                    .map(Zeroizing::new)
                    .or_else(|| values.group.clone());
            }
        }
    }
}
pub fn terminal_command_executable(command: &str) -> Option<String> {
    let segment = command
        .trim()
        .split("&&")
        .flat_map(|part| part.split("||"))
        .flat_map(|part| part.split(';'))
        .find(|part| !part.trim().is_empty())?;
    let tokens = shell_words(segment);
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index].trim();
        if token.is_empty()
            || token.starts_with('-')
            || token
                .split_once('=')
                .is_some_and(|(name, _)| is_shell_assignment_name(name))
        {
            index += 1;
            continue;
        }
        if matches!(token, "sudo" | "command" | "exec" | "env") {
            index += 1;
            continue;
        }
        return token.rsplit('/').next().map(|name| name.to_lowercase());
    }
    None
}

fn shell_words(segment: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in segment.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if let Some(active_quote) = quote {
            if ch == active_quote {
                quote = None;
            } else {
                current.push(ch);
            }
            continue;
        }
        if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch.is_whitespace() {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

fn is_shell_assignment_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first == '_' || first.is_ascii_alphabetic())
        && chars.all(|ch| ch == '_' || ch.is_ascii_alphanumeric())
}
