// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::{Context, EntityId, Task, Timer, WeakEntity};
use oxideterm_gpui_terminal::TerminalPane;
#[cfg(test)]
use oxideterm_terminal_triggers::SavedConnectionKind;
use oxideterm_terminal_triggers::{
    CompiledTriggerSet, ExpandedLocalProcessSpec, ExpandedTriggerAction, SavedConnectionRef,
    TerminalTrigger, TerminalTriggerAction, TerminalTriggerError, TerminalTriggerScope,
    TerminalTriggersSnapshot, TriggerMatched, TriggerRuleCache,
};
use oxideterm_workspace::{PaneId, TerminalSessionId};
use std::{collections::HashMap, path::Path, process::Stdio, sync::Arc, time::Duration};
use tokio::process::Command;
use zeroize::Zeroizing;

#[cfg(windows)]
const TERMINAL_TRIGGER_PROCESS_CREATE_NO_WINDOW: u32 = 0x08000000;
const MAX_PENDING_TRIGGER_ACTIONS: usize = 128;
pub enum TriggerActivation {
    Output,
    Link,
    Menu(usize),
}
impl TriggerActivation {
    pub fn expand(
        self,
        trigger: &TerminalTrigger,
        matched: &TriggerMatched,
    ) -> Option<ExpandedTriggerAction> {
        let configured_action = match (&trigger.action, self) {
            (TerminalTriggerAction::CustomLink { action }, TriggerActivation::Link) => {
                action.as_ref()
            }
            (TerminalTriggerAction::CustomMenu { items }, TriggerActivation::Menu(index)) => {
                let item = items.get(index)?;
                &item.action
            }
            (action, TriggerActivation::Output) if !action.is_interactive() => action,
            _ => return None,
        };
        configured_action.expand(matched).ok()
    }
}
#[derive(Clone)]
pub struct TerminalTriggerActionTarget {
    pub pane_id: PaneId,
    pub session_id: TerminalSessionId,
    pub pane: WeakEntity<TerminalPane>,
}

impl TerminalTriggerActionTarget {
    pub fn entity_id(&self) -> Option<EntityId> {
        self.pane.upgrade().map(|pane| pane.entity_id())
    }
}

pub trait TriggerHost: Sized + 'static {
    fn scheduler(&mut self) -> &mut TriggerScheduler;
    fn deliver(
        &mut self,
        target: TerminalTriggerActionTarget,
        matched: TriggerMatched,
        cx: &mut Context<Self>,
    );
    fn process_failed(&self, cx: &mut Context<Self>);
}

pub struct TriggerScheduler {
    generation: u64,
    next_action_id: u64,
    session_overrides: HashMap<TerminalSessionId, HashMap<String, bool>>,
    delayed_tasks: HashMap<u64, (TerminalSessionId, Task<()>)>,
    process_tasks: HashMap<u64, LocalTriggerProcessTask>,
    rules: TriggerRuleCache,
}
impl Default for TriggerScheduler {
    fn default() -> Self {
        Self {
            generation: 0,
            next_action_id: 1,
            session_overrides: HashMap::new(),
            delayed_tasks: HashMap::new(),
            process_tasks: HashMap::new(),
            rules: TriggerRuleCache::default(),
        }
    }
}

struct LocalTriggerProcessTask {
    _completion: Task<()>,
    abort_handle: tokio::task::AbortHandle,
}

impl Drop for LocalTriggerProcessTask {
    fn drop(&mut self) {
        // Workspace shutdown owns cancellation of every process it launched.
        self.abort_handle.abort();
    }
}
impl TriggerScheduler {
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn refresh(&mut self) {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.delayed_tasks.clear();
        self.rules = TriggerRuleCache::default();
    }
    pub fn shutdown(&mut self) {
        self.delayed_tasks.clear();
        self.process_tasks.clear();
        self.rules = TriggerRuleCache::default();
    }
    pub fn enabled(&self, session_id: TerminalSessionId, trigger_id: &str) -> bool {
        self.session_overrides
            .get(&session_id)
            .and_then(|overrides| overrides.get(trigger_id))
            .copied()
            .unwrap_or(true)
    }
    pub fn set_enabled(
        &mut self,
        session_id: TerminalSessionId,
        trigger_id: String,
        enabled: bool,
    ) {
        self.session_overrides
            .entry(session_id)
            .or_default()
            .insert(trigger_id, enabled);
    }
    pub fn clear_session(&mut self, session_id: TerminalSessionId) {
        self.session_overrides.remove(&session_id);
        self.delayed_tasks
            .retain(|_, (owner, _)| *owner != session_id);
    }

    pub fn rules_for(
        &mut self,
        snapshot: &Arc<TerminalTriggersSnapshot>,
        session_id: TerminalSessionId,
        is_local: bool,
        saved: Option<&SavedConnectionRef>,
        versions: oxideterm_terminal_triggers::CommandVersions,
    ) -> Result<Option<Arc<CompiledTriggerSet>>, TerminalTriggerError> {
        self.rules.command_versions = Some(versions);
        let overrides = self.session_overrides.get(&session_id);
        self.rules.rules_for(snapshot, self.generation, |trigger| {
            overrides
                .and_then(|map| map.get(&trigger.id))
                .copied()
                .unwrap_or(true)
                && terminal_trigger_scope_applies(&trigger.scope, is_local, saved)
        })
    }
    fn next_terminal_trigger_action_id(&mut self) -> u64 {
        let action_id = self.next_action_id;
        self.next_action_id = action_id.wrapping_add(1).max(1);
        action_id
    }
    pub fn dispatch<H: TriggerHost>(
        host: &mut H,
        target: TerminalTriggerActionTarget,
        matches: Vec<TriggerMatched>,
        cx: &mut Context<H>,
    ) {
        for matched in matches {
            if matched.generation() != host.scheduler().generation {
                continue;
            }
            if matched.delay_ms() == 0 {
                host.deliver(target.clone(), matched, cx);
                continue;
            }
            let scheduler = host.scheduler();
            if scheduler.delayed_tasks.len() >= MAX_PENDING_TRIGGER_ACTIONS {
                continue;
            }
            let action_id = scheduler.next_terminal_trigger_action_id();
            let delay = Duration::from_millis(matched.delay_ms());
            let target = target.clone();
            let owner = target.session_id;
            let task = cx.spawn(async move |weak, cx| {
                Timer::after(delay).await;
                let _ = weak.update(cx, |workspace, cx| {
                    workspace.deliver(target, matched, cx);
                    workspace.scheduler().delayed_tasks.remove(&action_id);
                });
            });
            scheduler.delayed_tasks.insert(action_id, (owner, task));
        }
    }

    pub fn launch<H: TriggerHost>(
        &mut self,
        process: ExpandedLocalProcessSpec,
        explicit_shell_enabled: bool,
        runtime: &tokio::runtime::Runtime,
        cx: &mut Context<H>,
    ) {
        if self.process_tasks.len() >= MAX_PENDING_TRIGGER_ACTIONS {
            return;
        }
        let (launch, explicit_shell) = LocalTriggerProcessLaunch::from_expanded(process);
        if explicit_shell && !explicit_shell_enabled {
            return;
        }
        let action_id = self.next_terminal_trigger_action_id();
        let worker = runtime.spawn(run_local_trigger_process(launch));
        let abort_handle = worker.abort_handle();
        let completion = cx.spawn(async move |weak, cx| {
            let result = worker.await;
            let _ = weak.update(cx, |workspace, cx| {
                workspace.scheduler().process_tasks.remove(&action_id);
                if !matches!(result, Ok(Ok(()))) {
                    workspace.process_failed(cx);
                }
            });
        });
        self.process_tasks.insert(
            action_id,
            LocalTriggerProcessTask {
                _completion: completion,
                abort_handle,
            },
        );
    }
}
pub fn terminal_trigger_scope_applies(
    scope: &TerminalTriggerScope,
    is_local: bool,
    saved_connection: Option<&SavedConnectionRef>,
) -> bool {
    match scope {
        TerminalTriggerScope::AllTerminals => true,
        TerminalTriggerScope::LocalTerminals => is_local,
        TerminalTriggerScope::SavedConnections { connections } => {
            saved_connection.is_some_and(|source| connections.contains(source))
        }
    }
}

struct LocalTriggerProcessLaunch {
    executable: Zeroizing<String>,
    arguments: Vec<Zeroizing<String>>,
    working_directory: Option<Zeroizing<String>>,
}

impl LocalTriggerProcessLaunch {
    fn from_expanded(process: ExpandedLocalProcessSpec) -> (Self, bool) {
        match process {
            ExpandedLocalProcessSpec::DirectProgram {
                executable,
                arguments,
                working_directory,
            } => (
                Self {
                    executable,
                    arguments,
                    working_directory,
                },
                false,
            ),
            ExpandedLocalProcessSpec::ExplicitShell {
                shell_executable,
                arguments,
                working_directory,
            } => (
                Self {
                    executable: shell_executable,
                    arguments,
                    working_directory,
                },
                true,
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LocalTriggerProcessError {
    SpawnFailed,
    WaitFailed,
}

async fn run_local_trigger_process(
    launch: LocalTriggerProcessLaunch,
) -> Result<(), LocalTriggerProcessError> {
    let mut command = build_local_trigger_process_command(&launch);
    drop(launch);
    let mut child = command
        .spawn()
        .map_err(|_| LocalTriggerProcessError::SpawnFailed)?;
    // The builder owns unavoidable OS argument copies; release them immediately after spawn.
    drop(command);
    child
        .wait()
        .await
        .map_err(|_| LocalTriggerProcessError::WaitFailed)?;
    Ok(())
}

fn build_local_trigger_process_command(launch: &LocalTriggerProcessLaunch) -> Command {
    let mut command = Command::new(launch.executable.as_str());
    command
        .args(launch.arguments.iter().map(|argument| argument.as_str()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    if let Some(working_directory) = launch
        .working_directory
        .as_deref()
        .filter(|working_directory| !working_directory.trim().is_empty())
    {
        command.current_dir(Path::new(working_directory));
    }
    configure_local_trigger_process(&mut command);
    command
}

fn configure_local_trigger_process(command: &mut Command) {
    #[cfg(windows)]
    {
        // Trigger processes run without a console owned by the GUI application.
        command.creation_flags(TERMINAL_TRIGGER_PROCESS_CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = command;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn launch(arguments: &[&str]) -> LocalTriggerProcessLaunch {
        LocalTriggerProcessLaunch {
            executable: Zeroizing::new("program".to_string()),
            arguments: arguments
                .iter()
                .map(|argument| Zeroizing::new((*argument).to_string()))
                .collect(),
            working_directory: None,
        }
    }

    #[test]
    fn direct_process_arguments_are_not_shell_split() {
        let launch = launch(&["value with spaces", "; touch unexpected", "$(whoami)"]);
        let command = build_local_trigger_process_command(&launch);
        let arguments = command
            .as_std()
            .get_args()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect::<Vec<_>>();

        assert_eq!(
            arguments,
            ["value with spaces", "; touch unexpected", "$(whoami)"]
        );
    }

    #[test]
    fn empty_working_directory_is_not_applied() {
        let mut launch = launch(&[]);
        launch.working_directory = Some(Zeroizing::new("   ".to_string()));

        assert!(
            build_local_trigger_process_command(&launch)
                .as_std()
                .get_current_dir()
                .is_none()
        );
    }

    #[test]
    fn explicit_shell_mode_remains_distinct_from_direct_program_mode() {
        let direct = ExpandedLocalProcessSpec::DirectProgram {
            executable: Zeroizing::new("program".to_string()),
            arguments: Vec::new(),
            working_directory: None,
        };
        let shell = ExpandedLocalProcessSpec::ExplicitShell {
            shell_executable: Zeroizing::new("shell".to_string()),
            arguments: Vec::new(),
            working_directory: None,
        };

        assert!(!LocalTriggerProcessLaunch::from_expanded(direct).1);
        assert!(LocalTriggerProcessLaunch::from_expanded(shell).1);
    }

    #[test]
    fn trigger_scope_uses_protocol_qualified_saved_connection_identity() {
        let ssh = SavedConnectionRef {
            kind: SavedConnectionKind::Ssh,
            id: "shared-id".to_string(),
        };
        let telnet = SavedConnectionRef {
            kind: SavedConnectionKind::Telnet,
            id: "shared-id".to_string(),
        };
        let scope = TerminalTriggerScope::SavedConnections {
            connections: vec![ssh.clone()],
        };

        assert!(terminal_trigger_scope_applies(&scope, false, Some(&ssh)));
        assert!(!terminal_trigger_scope_applies(
            &scope,
            false,
            Some(&telnet)
        ));
        assert!(!terminal_trigger_scope_applies(&scope, true, None));
        assert!(terminal_trigger_scope_applies(
            &TerminalTriggerScope::LocalTerminals,
            true,
            None
        ));
    }
}
