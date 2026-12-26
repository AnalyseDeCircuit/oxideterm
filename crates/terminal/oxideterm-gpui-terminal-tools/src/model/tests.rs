// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use gpui::TestAppContext;
use gpui::{AppContext, Entity, Subscription};
use oxideterm_environment::{GitBranchListOutcome, GitBranchReference};
use oxideterm_ssh::{ConnectionPoolConfig, SshConnectionRegistry};
use terminal_git::TerminalGitPanelSection;
struct TerminalEventRecorder {
    git_metadata_changes: usize,
    project_metadata_changes: usize,
    _subscription: Subscription,
}

fn record_terminal_events(
    terminal: &Entity<TerminalTools>,
    cx: &mut TestAppContext,
) -> Entity<TerminalEventRecorder> {
    cx.new(|cx| {
        let subscription = cx.subscribe(
            terminal,
            |recorder: &mut TerminalEventRecorder, _terminal, event, _cx| match event {
                ToolEvent::GitMetadataChanged => {
                    recorder.git_metadata_changes += 1;
                }
                ToolEvent::ProjectMetadataChanged => {
                    recorder.project_metadata_changes += 1;
                }
            },
        );
        TerminalEventRecorder {
            git_metadata_changes: 0,
            project_metadata_changes: 0,
            _subscription: subscription,
        }
    })
}

pub(crate) fn new_terminal_entity(cx: &mut TestAppContext) -> Entity<TerminalTools> {
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("create test runtime"),
    );
    let registry = SshConnectionRegistry::new(ConnectionPoolConfig::default());
    let node_router = NodeRouter::new(registry);
    cx.new(|cx| TerminalTools::new(runtime, node_router, cx))
}

#[gpui::test]
fn project_probe_state_and_delivery_are_entity_owned(cx: &mut TestAppContext) {
    let terminal = new_terminal_entity(cx);
    let recorder = record_terminal_events(&terminal, cx);
    let key = ProjectProbeKey::new(ProjectProbeScope::Local, "/missing-project")
        .expect("project probe key");
    let (generation, sender) = terminal.update(cx, |terminal, cx| {
        terminal.set_project_tasks_enabled(true, cx);
        let generation = terminal
            .project_store
            .mark_loading(key.clone(), terminal_project_now_ms());
        terminal.set_metadata_targets(None, Some(key.clone()), cx);
        (generation, terminal.project_tx.clone())
    });

    sender
        .send(terminal_project::TerminalProjectDelivery::Probe {
            key: key.clone(),
            generation,
            outcome: ProjectProbeOutcome::NoProject,
        })
        .expect("project delivery");
    cx.run_until_parked();

    let state = terminal.read_with(cx, |terminal, _cx| {
        terminal
            .project_store
            .get(&key)
            .map(|entry| entry.state().clone())
    });
    assert_eq!(
        state,
        Some(oxideterm_environment::ProjectProbeState::NoProject)
    );
    assert_eq!(
        recorder.read_with(cx, |recorder, _cx| recorder.project_metadata_changes),
        1
    );
}

#[gpui::test]
fn active_metadata_keys_replace_only_entity_owned_schedules(cx: &mut TestAppContext) {
    let terminal = new_terminal_entity(cx);
    let git_first =
        GitProbeKey::new(GitProbeScope::ssh_node("node-a"), "/repo-a").expect("git key");
    let git_second =
        GitProbeKey::new(GitProbeScope::ssh_node("node-b"), "/repo-b").expect("git key");
    let project_first = ProjectProbeKey::new(ProjectProbeScope::ssh_node("node-a"), "/project-a")
        .expect("project key");
    let project_second = ProjectProbeKey::new(ProjectProbeScope::ssh_node("node-b"), "/project-b")
        .expect("project key");

    terminal.update(cx, |terminal, cx| {
        terminal.set_project_tasks_enabled(true, cx);
        terminal.set_metadata_targets(Some(git_first.clone()), Some(project_first.clone()), cx);
        let generation = terminal.metadata_generation;
        assert!(terminal.metadata_task.is_some());

        terminal.set_metadata_targets(Some(git_second.clone()), Some(project_second.clone()), cx);
        assert_ne!(terminal.metadata_generation, generation);
        assert_eq!(terminal.active_git_probe_key.as_ref(), Some(&git_second));
        assert_eq!(
            terminal.active_project_probe_key.as_ref(),
            Some(&project_second)
        );
        // Switching the active context stops only future scheduling. The
        // previous key's cache and any in-flight delivery remain valid.
        assert!(terminal.git_store.get(&git_first).is_some());
        assert!(terminal.project_store.get(&project_first).is_some());

        terminal.set_metadata_targets(None, None, cx);
        assert!(terminal.metadata_task.is_none());
        assert!(terminal.git_store.get(&git_first).is_some());
        assert!(terminal.project_store.get(&project_first).is_some());
        terminal.forget_node_metadata(&NodeId::new("node-a".to_string()), cx);
        assert!(terminal.git_store.get(&git_first).is_none());
        assert!(terminal.project_store.get(&project_first).is_none());
        assert!(terminal.git_store.get(&git_second).is_some());
        assert!(terminal.project_store.get(&project_second).is_some());
    });
}

#[gpui::test]
fn git_probe_state_and_delivery_are_entity_owned(cx: &mut TestAppContext) {
    let terminal = new_terminal_entity(cx);
    let recorder = record_terminal_events(&terminal, cx);
    let key = GitProbeKey::new(GitProbeScope::Local, "/missing-repository").expect("git probe key");
    let (generation, sender) = terminal.update(cx, |terminal, cx| {
        let generation = terminal
            .git_store
            .mark_loading(key.clone(), terminal_git::terminal_git_now_ms());
        terminal.set_metadata_targets(Some(key.clone()), None, cx);
        (generation, terminal.git_tx.clone())
    });

    sender
        .send(TerminalGitProbeDelivery::Probe {
            key: key.clone(),
            generation,
            outcome: GitProbeOutcome::GitUnavailable,
        })
        .expect("git delivery");
    cx.run_until_parked();

    let state = terminal.read_with(cx, |terminal, _cx| {
        terminal
            .git_store
            .get(&key)
            .map(|entry| entry.state().clone())
    });
    assert_eq!(
        state,
        Some(oxideterm_environment::GitProbeState::GitUnavailable)
    );
    assert_eq!(
        recorder.read_with(cx, |recorder, _cx| recorder.git_metadata_changes),
        1
    );

    for active in [true, false] {
        let generation = terminal.update(cx, |terminal, cx| {
            let generation = terminal
                .git_store
                .mark_loading(key.clone(), terminal_git::terminal_git_now_ms());
            if !active {
                terminal.set_metadata_targets(None, None, cx);
            }
            generation
        });
        let outcome = if active {
            GitProbeOutcome::GitUnavailable
        } else {
            GitProbeOutcome::Ready(
                GitRepositorySnapshot::new(
                    "/repo",
                    oxideterm_environment::GitBranchIdentity::Branch("main".into()),
                )
                .unwrap(),
            )
        };
        sender
            .send(TerminalGitProbeDelivery::Probe {
                key: key.clone(),
                generation,
                outcome,
            })
            .unwrap();
        cx.run_until_parked();
        assert_eq!(
            recorder.read_with(cx, |recorder, _| recorder.git_metadata_changes),
            1
        );
    }
    assert_eq!(
        terminal
            .read_with(cx, |terminal, _| terminal.git_snapshot(&key))
            .unwrap()
            .branch
            .display_text(),
        "main"
    );
}

#[gpui::test]
fn git_panel_delivery_and_reopen_generation_are_entity_owned(cx: &mut TestAppContext) {
    let terminal = new_terminal_entity(cx);
    let key =
        GitProbeKey::new(GitProbeScope::ssh_node("missing-node"), "/repo").expect("git probe key");
    let sender = terminal.update(cx, |terminal, cx| {
        terminal.open_git_panel(key.clone(), TerminalGitPanelSection::Branches, cx);
        terminal.git_action_tx.clone()
    });
    sender
        .send(terminal_git::TerminalGitDelivery::BranchList {
            key: key.clone(),
            generation: 1,
            outcome: GitBranchListOutcome::Ready(vec![
                GitBranchReference::new("main", true).expect("branch"),
                GitBranchReference::new("feature/one", false).unwrap(),
                GitBranchReference::new("feature/two", false).unwrap(),
            ]),
        })
        .expect("branch delivery");
    cx.run_until_parked();
    terminal.read_with(cx, |terminal, _cx| {
        assert!(terminal.git_panel_open());
        assert_eq!(terminal.visible_git_branches()[0].name(), "main");
    });

    terminal.update(cx, |terminal, cx| {
        terminal.replace_git_panel_query(None, "FEATURE");
        terminal.step_git_branch_highlight(true);
        assert_eq!(
            terminal.selected_git_branch().unwrap().name(),
            "feature/two"
        );
        assert!(terminal.close_git_panel());
        terminal.open_git_panel(key.clone(), TerminalGitPanelSection::Branches, cx);
    });
    sender
        .send(terminal_git::TerminalGitDelivery::BranchList {
            key,
            generation: 1,
            outcome: GitBranchListOutcome::NotRepository,
        })
        .expect("stale branch delivery");
    cx.run_until_parked();
    terminal.read_with(cx, |terminal, _cx| {
        assert!(terminal.visible_git_branches().is_empty());
        assert_eq!(
            terminal.git_panel_error(),
            Some(&terminal_git::TerminalGitBranchError::NodeUnavailable)
        );
    });
}

#[gpui::test]
fn disabling_project_tasks_discards_late_probe_results(cx: &mut TestAppContext) {
    let terminal = new_terminal_entity(cx);
    let key = ProjectProbeKey::new(ProjectProbeScope::Local, "/disabled-project")
        .expect("project probe key");
    let (generation, sender) = terminal.update(cx, |terminal, cx| {
        terminal.set_project_tasks_enabled(true, cx);
        let generation = terminal
            .project_store
            .mark_loading(key.clone(), terminal_project_now_ms());
        let sender = terminal.project_tx.clone();
        terminal.set_project_tasks_enabled(false, cx);
        (generation, sender)
    });

    sender
        .send(terminal_project::TerminalProjectDelivery::Probe {
            key: key.clone(),
            generation,
            outcome: ProjectProbeOutcome::NoProject,
        })
        .expect("project delivery");
    cx.run_until_parked();

    assert!(terminal.read_with(cx, |terminal, _cx| {
        terminal.project_store.get(&key).is_none()
    }));
}

#[gpui::test]
fn local_project_probe_worker_completes_through_entity_delivery(cx: &mut TestAppContext) {
    let terminal = new_terminal_entity(cx);
    let key = ProjectProbeKey::new(ProjectProbeScope::Local, env!("CARGO_MANIFEST_DIR"))
        .expect("project probe key");
    terminal.update(cx, |terminal, cx| {
        terminal.set_project_tasks_enabled(true, cx);
        terminal.maybe_refresh_project(key.clone(), cx);
    });

    // The filesystem work runs on a blocking worker. Wait for actual delivery,
    // then return the notification to the foreground consumer.
    let (runtime, wake) = terminal.read_with(cx, |terminal, _cx| {
        (terminal.runtime.clone(), terminal.project_tx.wake())
    });
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), wake.wait())
            .await
            .expect("project worker delivery");
    });
    wake.mark();
    cx.run_until_parked();

    assert!(terminal.read_with(cx, |terminal, _cx| {
        terminal.project_store.snapshot(&key).is_some()
    }));
}
