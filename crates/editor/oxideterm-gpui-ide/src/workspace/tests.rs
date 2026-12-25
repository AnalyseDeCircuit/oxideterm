// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use gpui::TestAppContext;
use oxideterm_ssh::{NodeRouter, SshConnectionRegistry};
use std::time::Duration;

fn test_runtime() -> Arc<tokio::runtime::Runtime> {
    Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("build IDE registry test runtime"),
    )
}

fn test_file_system() -> NodeAgentIdeFileSystem {
    NodeAgentIdeFileSystem::new(
        NodeRouter::new(SshConnectionRegistry::default()),
        NodeAgentMode::Ask,
    )
}

fn test_registry(cx: &mut TestAppContext) -> Entity<IdeWorkspaceEntity> {
    let fs = test_file_system();
    let backend_runtime = test_runtime();
    cx.new(move |_| IdeWorkspaceEntity::new(fs, backend_runtime))
}

fn test_surface(cx: &mut TestAppContext) -> Entity<IdeSurface> {
    let fs = test_file_system();
    let backend_runtime = test_runtime();
    cx.new(move |cx| {
        IdeSurface::new(
            fs,
            oxideterm_theme::default_tokens(),
            IdeLabels::default(),
            IdeRuntimeSettings::default(),
            backend_runtime,
            cx,
        )
    })
}

#[gpui::test]
async fn ide_ssh_picker_keeps_sftp_available_while_waiting_for_channel_verification(
    cx: &mut TestAppContext,
) {
    use oxideterm_ssh::{ConnectionConsumer, ConnectionState, SshConfig};

    let registry = SshConnectionRegistry::default();
    let router = NodeRouter::new(registry.clone());
    let node = NodeId::new("shared");
    let config = SshConfig::default();
    router.upsert_node(node.clone(), config.clone());
    let runtime = test_runtime();
    let fs = NodeAgentIdeFileSystem::new(router.clone(), NodeAgentMode::Ask);
    let workspace = cx.new(|_| IdeWorkspaceEntity::new(fs, runtime.clone()));
    let window: gpui::AnyWindowHandle = cx.add_window(|_, _| gpui::EmptyView).into();
    let result = window
        .update(cx, |_, window, cx| {
            let result = workspace.update(cx, |workspace, cx| {
                workspace.choose_access(
                    node.clone(),
                    oxideterm_theme::default_tokens(),
                    IdeLabels::default(),
                    window,
                    cx,
                )
            });
            window.draw(cx).clear(cx);
            result
        })
        .unwrap();
    let mut view = gpui::VisualTestContext::from_window(window, cx);
    assert!(view.debug_bounds("choice-issue-message").is_some());

    let terminal = ConnectionConsumer::Terminal("foreground".into());
    let foreground = registry.acquire(config, terminal.clone());
    foreground.set_physical(Arc::new(()));
    registry.mark_state(foreground.connection_id(), ConnectionState::Active);
    router
        .bind_connection(&node, foreground.connection_id())
        .unwrap();
    workspace.update(cx, |w, cx| w.access_route_changed(&node, cx));
    cx.run_until_parked();
    view.update(|window, cx| window.draw(cx).clear(cx));
    assert!(view.debug_bounds("choice-issue-message").is_some());
    assert!(view.debug_bounds("choice-details").is_none());
    cx.simulate_keystrokes(window, "down enter");
    assert_eq!(result.await, Some(oxideterm_ide_fs::RemoteAccess::Sftp));
    assert_eq!(foreground.info().consumers, [terminal]);
}

#[gpui::test]
fn ide_ssh_restore_failure_stays_in_the_ide_and_skips_only_its_phase(cx: &mut TestAppContext) {
    let runtime = test_runtime();
    let registry = cx.new(|_| IdeWorkspaceEntity::new(test_file_system(), runtime.clone()));
    let (send, mut receive) = tokio::sync::mpsc::unbounded_channel();
    let target = NodeId::new("missing");
    let parent = NodeId::new("jump");
    let _subscription = registry.update(cx, |workspace, cx| {
        let subscription = cx.subscribe_self(move |_, event: &IdeWorkspaceEvent, _| {
            if let IdeWorkspaceEvent::ReconnectRestoreCompleted {
                reconnect_node_id,
                result,
                ..
            } = event
            {
                send.send((reconnect_node_id.clone(), *result)).unwrap();
            }
        });
        workspace
            .reconnect_access_by_node
            .insert(target.clone(), oxideterm_ide_fs::RemoteAccess::Commands);
        workspace.create_reconnect_surface(
            TabId(1),
            &parent,
            target.clone(),
            ReconnectIdeSnapshot {
                connection_id: target.0.clone(),
                project_path: "/project".into(),
                tab_paths: vec![],
                dirty_contents: Default::default(),
                file_formats: Default::default(),
            },
            oxideterm_theme::default_tokens(),
            IdeLabels::default(),
            IdeRuntimeSettings::default(),
            cx,
        );
        subscription
    });
    runtime.block_on(tokio::task::yield_now());
    cx.run_until_parked();
    assert_eq!(receive.try_recv().unwrap(), (parent, PhaseResult::Skipped));
    registry.read_with(cx, |workspace, cx| {
        let surface = workspace.surface_for_node(&target).unwrap();
        assert!(matches!(surface.read(cx).load_state(), crate::IdeLoadState::Error(text) if text == &IdeLabels::default().ssh_unavailable));
    });
}

#[gpui::test]
fn ide_open_count_tracks_hidden_and_detached_projects_and_excludes_pending_pickers(
    cx: &mut TestAppContext,
) {
    let registry = test_registry(cx);
    let picker = test_surface(cx);
    let loading = test_surface(cx);
    loading.update(cx, |surface, cx| {
        surface.open_remote_project("node", "/loading", cx)
    });
    registry.update(cx, |registry, cx| {
        registry.register_surface(TabId(1), NodeId::new("node"), picker, cx);
        registry.register_surface(TabId(2), NodeId::new("node"), loading, cx);
        assert_eq!(registry.open_project_count(cx), 0);
    });
    for (tab, mount) in [
        (3, IdeSurfaceMount::Hidden),
        (4, IdeSurfaceMount::DetachedWindow),
    ] {
        let mut project = oxideterm_ide_core::IdeWorkspace::new();
        project.open_project(
            oxideterm_ide_core::IdeLocation::remote("node", format!("/project-{tab}")),
            "Project",
        );
        let surface = test_surface(cx);
        surface.update(cx, |surface, cx| {
            surface.restore_snapshot(project.snapshot().unwrap(), cx);
            surface.set_mount(mount, cx);
        });
        registry.update(cx, |registry, cx| {
            registry.register_surface(TabId(tab), NodeId::new("node"), surface, cx)
        });
    }
    registry.update(cx, |registry, cx| {
        assert_eq!(registry.open_project_count(cx), 2);
        registry
            .surface(TabId(3))
            .unwrap()
            .update(cx, |surface, cx| surface.mark_connection_interrupted(cx));
        assert_eq!(registry.open_project_count(cx), 2);
        registry.close_surface(TabId(3), IdeSurfaceCloseReason::UserProjectClose, cx);
        assert_eq!(registry.open_project_count(cx), 1);
        registry.close_surface(TabId(4), IdeSurfaceCloseReason::UserProjectClose, cx);
        assert_eq!(registry.open_project_count(cx), 0);
    });
}

#[gpui::test]
fn closing_shell_surface_removes_only_the_exact_pane_binding(cx: &mut TestAppContext) {
    use oxideterm_workspace::PaneId;
    let registry = test_registry(cx);
    let first = test_surface(cx);
    let second = test_surface(cx);
    registry.update(cx, |registry, cx| {
        registry.register_surface(TabId(10), NodeId::new("shell:first"), first.clone(), cx);
        registry.register_surface(TabId(20), NodeId::new("shell:second"), second.clone(), cx);
        registry.shell_sources.insert(TabId(10), PaneId(1));
        registry.shell_sources.insert(TabId(20), PaneId(2));
        assert_eq!(
            registry
                .shell_surface_for_pane(PaneId(1))
                .map(|(_, s)| s.entity_id()),
            Some(first.entity_id()),
        );
        assert!(registry.shell_surface_for_pane(PaneId(3)).is_none());
        registry.close_surface(TabId(10), IdeSurfaceCloseReason::UserProjectClose, cx);
        assert!(registry.shell_surface_for_pane(PaneId(1)).is_none());
        assert_eq!(
            registry
                .shell_surface_for_pane(PaneId(2))
                .map(|(_, s)| s.entity_id()),
            Some(second.entity_id()),
        );
        assert_eq!(
            registry.node_for_tab(TabId(20)),
            Some(&NodeId::new("shell:second"))
        );
    });
}

#[test]
fn ide_editor_font_preferences_follow_terminal_or_use_independent_overrides() {
    let mut settings = PersistedSettings::default();
    assert_eq!(
        oxideterm_theme::default_tokens()
            .metrics
            .markdown_code_font_family,
        oxideterm_settings::JETBRAINS_MONO_SUBSET_FAMILY
    );
    assert_eq!(
        ide_editor_font_fallback(&settings).as_deref(),
        Some(oxideterm_settings::JETBRAINS_MONO_SUBSET_FAMILY)
    );

    settings.terminal.font_family = oxideterm_settings::FontFamily::Custom;
    settings.terminal.custom_font_family = "'等线', monospace".to_string();

    assert_eq!(
        ide_editor_font_fallback(&settings).as_deref(),
        Some("DengXian")
    );

    settings.terminal.custom_font_family = "Consolas".to_string();
    settings.terminal.cjk_font_family = "等线".to_string();
    assert_eq!(
        ide_editor_font_fallback(&settings).as_deref(),
        Some("DengXian")
    );
    settings.ide.font_family = Some(oxideterm_settings::FontFamily::Maple);
    settings.ide.cjk_font_family = Some("PingFang SC".into());
    assert_eq!(
        ide_editor_font_family(&settings),
        oxideterm_settings::MAPLE_MONO_SUBSET_FAMILY
    );
    assert_eq!(
        ide_editor_font_fallback(&settings).as_deref(),
        Some("PingFang SC")
    );
    settings.terminal.font_family = oxideterm_settings::FontFamily::Menlo;
    settings.terminal.cjk_font_family = "other".into();
    assert_eq!(
        ide_editor_font_family(&settings),
        oxideterm_settings::MAPLE_MONO_SUBSET_FAMILY
    );
    assert_eq!(
        ide_editor_font_fallback(&settings).as_deref(),
        Some("PingFang SC")
    );
    settings.ide.cjk_font_family = Some(String::new());
    assert_eq!(
        ide_editor_font_fallback(&settings).as_deref(),
        Some(oxideterm_settings::MAPLE_MONO_SUBSET_FAMILY)
    );
}

#[test]
fn ide_mount_tracks_main_hidden_detaching_and_detached_locations() {
    assert_eq!(
        ide_surface_mount_for_location(true, false, false),
        IdeSurfaceMount::MainWindow
    );
    assert_eq!(
        ide_surface_mount_for_location(false, false, false),
        IdeSurfaceMount::Hidden
    );
    assert_eq!(
        ide_surface_mount_for_location(false, true, false),
        IdeSurfaceMount::Hidden
    );
    assert_eq!(
        ide_surface_mount_for_location(false, true, true),
        IdeSurfaceMount::DetachedWindow
    );
}

#[gpui::test]
fn ide_registry_owns_surfaces_node_index_and_deterministic_target(cx: &mut TestAppContext) {
    let registry = test_registry(cx);
    let later_surface = test_surface(cx);
    let earlier_surface = test_surface(cx);
    let later_tab_id = TabId(9);
    let earlier_tab_id = TabId(3);
    let later_node_id = NodeId::new("node-b");
    let earlier_node_id = NodeId::new("node-a");

    registry.update(cx, |registry, cx| {
        registry.register_surface(
            later_tab_id,
            later_node_id.clone(),
            later_surface.clone(),
            cx,
        );
        registry.register_surface(
            earlier_tab_id,
            earlier_node_id.clone(),
            earlier_surface.clone(),
            cx,
        );
        assert_eq!(registry.tab_for_node(&later_node_id), Some(later_tab_id));
        assert_eq!(
            registry.tab_for_node(&earlier_node_id),
            Some(earlier_tab_id)
        );
        assert_eq!(
            registry
                .surface_for_effect(None, None)
                .map(|surface| surface.entity_id()),
            Some(earlier_surface.entity_id())
        );
        assert_eq!(
            registry
                .surface_for_effect(None, Some("node-b"))
                .map(|surface| surface.entity_id()),
            Some(later_surface.entity_id())
        );
    });
}

#[gpui::test]
fn same_node_close_only_suppresses_restore_after_final_surface(cx: &mut TestAppContext) {
    let registry = test_registry(cx);
    let first_surface = test_surface(cx);
    let second_surface = test_surface(cx);
    let node_id = NodeId::new("shared-node");
    let snapshot_at = SystemTime::UNIX_EPOCH + Duration::from_secs(10);
    let closed_at = snapshot_at + Duration::from_secs(1);

    registry.update(cx, |registry, cx| {
        registry.register_surface(TabId(2), node_id.clone(), first_surface, cx);
        registry.register_surface(TabId(1), node_id.clone(), second_surface, cx);

        assert!(registry.close_surface_at(
            TabId(1),
            IdeSurfaceCloseReason::UserProjectClose,
            closed_at,
            cx,
        ));
        assert_eq!(registry.tab_for_node(&node_id), Some(TabId(2)));
        assert!(!ide_restore_was_closed_after_snapshot(
            registry.last_closed_at_by_node.get(&node_id).copied(),
            Some(snapshot_at),
        ));

        assert!(registry.close_surface_at(
            TabId(2),
            IdeSurfaceCloseReason::UserProjectClose,
            closed_at,
            cx,
        ));
        assert!(ide_restore_was_closed_after_snapshot(
            registry.last_closed_at_by_node.get(&node_id).copied(),
            Some(snapshot_at),
        ));
        for snapshot in [Some(closed_at + Duration::from_secs(1)), None] {
            assert!(!ide_restore_was_closed_after_snapshot(
                registry.last_closed_at_by_node.get(&node_id).copied(),
                snapshot,
            ));
        }
    });
}

#[gpui::test]
fn transient_surface_close_does_not_record_reconnect_suppression(cx: &mut TestAppContext) {
    let registry = test_registry(cx);
    let surface = test_surface(cx);
    let node_id = NodeId::new("picker-node");

    registry.update(cx, |registry, cx| {
        registry.register_surface(TabId(7), node_id.clone(), surface, cx);
        assert!(registry.close_surface_at(
            TabId(7),
            IdeSurfaceCloseReason::TransientFolderPickerCancel,
            SystemTime::now(),
            cx,
        ));
        assert!(!registry.last_closed_at_by_node.contains_key(&node_id));
        assert!(registry.surface(TabId(7)).is_none());
    });
}
