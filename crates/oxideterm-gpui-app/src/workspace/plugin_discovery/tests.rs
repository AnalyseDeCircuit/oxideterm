use super::*;
use crate::workspace::session_manager::tests::isolated_workspace_fixture;
use gpui::TestAppContext;
use tokio_util::sync::CancellationToken;

#[gpui::test]
fn discovery_pty_reconnect_uses_the_original_pane_and_history(cx: &mut TestAppContext) {
    let Some(_fixture) = isolated_workspace_fixture(cx, "OXIDETERM_DISCOVERY_RECONNECT_TEST_DIR")
    else {
        return;
    };
    cx.executor().allow_parking();
    let (shell, cx) = cx.add_window_view(|window, cx| {
        let workspace = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
        WorkspaceWindowShell::new(workspace, window, cx)
    });
    let workspace = shell.read_with(cx, |shell, _| shell.session_entity());
    let config = || {
        #[cfg(unix)]
        let shell = oxideterm_terminal::ShellInfo::new("fixture", "Fixture", "/bin/sh");
        #[cfg(windows)]
        let shell = oxideterm_terminal::ShellInfo::new("fixture", "Fixture", "cmd.exe")
            .with_args(vec!["/D".into(), "/Q".into()]);
        LocalPtyConfig {
            shell: Some(shell),
            load_profile: false,
            ..Default::default()
        }
    };
    let (session, pane_id, original, sibling, sibling_pane, tab_count) = cx.update(|window, cx| {
        workspace.update(cx, |ws, cx| {
            let source = DiscoverySource {
                id: "fixture".into(),
                name: "Fixture".into(),
                ..Default::default()
            };
            let (session, original) = ws
                .create_discovery_terminal_tab(
                    config(),
                    &source,
                    "web".into(),
                    "Fixture · web".into(),
                    window,
                    cx,
                )
                .unwrap();
            let pane_id = ws.active_pane_id(cx).unwrap();
            ws.tab_host.read(cx).panes()[&pane_id]
                .clone()
                .update(cx, |pane, cx| {
                    pane.set_discovery_reopen_label("Reopen".into(), cx)
                });
            let (_, sibling) = ws
                .create_discovery_terminal_tab(
                    config(),
                    &source,
                    "web".into(),
                    "Fixture · web".into(),
                    window,
                    cx,
                )
                .unwrap();
            (
                session,
                pane_id,
                original,
                sibling,
                ws.active_pane_id(cx).unwrap(),
                ws.tabs(cx).len(),
            )
        })
    });
    let exit = |terminal: &SharedTerminalSession, command: &[u8], code| {
        terminal.lock().write_input(command).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let mut term = terminal.lock();
            term.read_pending();
            if !term.lifecycle().is_running() {
                assert_eq!(
                    term.lifecycle(),
                    oxideterm_terminal::TerminalLifecycle::Exited(Some(code))
                );
                break;
            }
            drop(term);
            assert!(
                std::time::Instant::now() < deadline,
                "fixture shell did not exit"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    exit(&original, b"echo before-reconnect\rexit 17\r", 17);
    let next = workspace.update(cx, |ws, cx| {
        let pane = ws.tab_host.read(cx).panes()[&pane_id].clone();
        let broadcast_generation = pane.read(cx).ssh_reconnect_generation();
        assert!(matches!(
            ws.reconnect_discovery_terminal(sibling_pane, session, config(), cx),
            Err(DiscoveryFailure::StaleTarget)
        ));
        let next = ws
            .reconnect_discovery_terminal(pane_id, session, config(), cx)
            .unwrap();
        assert_ne!(
            pane.read(cx).ssh_reconnect_generation(),
            broadcast_generation
        );
        assert_eq!(ws.tabs(cx).len(), tab_count);
        let host = ws.tab_host.read(cx);
        assert!(Arc::ptr_eq(
            &host
                .terminal_pane_for_target(pane_id, session)
                .unwrap()
                .read(cx)
                .shared_session(),
            &next
        ));
        assert!(Arc::ptr_eq(
            &host.panes()[&sibling_pane].read(cx).shared_session(),
            &sibling
        ));
        assert_eq!(ws.active_pane_id(cx), Some(sibling_pane));
        next
    });
    exit(&next, b"echo after-reconnect\rexit 28\r", 28);
    let history = next.lock().buffer_text();
    assert!(history.contains("before-reconnect") && history.contains("after-reconnect"));
    assert!(sibling.lock().lifecycle().is_running());
}

#[gpui::test]
fn discovery_pty_survives_background_reattachment_and_releases_on_exit(cx: &mut TestAppContext) {
    let Some(_dir) = isolated_workspace_fixture(cx, "OXIDETERM_DISCOVERY_PTY_TEST_DIR") else {
        return;
    };
    cx.executor().allow_parking();
    let (shell, cx) = cx.add_window_view(|window, cx| {
        let workspace = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
        WorkspaceWindowShell::new(workspace, window, cx)
    });
    let workspace = shell.read_with(cx, |shell, _| shell.session_entity());
    let (session_id, terminal, exited, runtime) = cx.update(|window, cx| {
        workspace.update(cx, |ws, cx| {
            #[cfg(unix)]
            let shell = oxideterm_terminal::ShellInfo::new("fixture", "Fixture", "/bin/sh");
            #[cfg(windows)]
            let shell = oxideterm_terminal::ShellInfo::new("fixture", "Fixture", "cmd.exe")
                .with_args(vec!["/D".into(), "/Q".into()]);
            let (id, terminal) = ws
                .create_discovery_terminal_tab(
                    LocalPtyConfig {
                        shell: Some(shell),
                        load_profile: false,
                        ..Default::default()
                    },
                    &DiscoverySource {
                        id: "production".into(),
                        name: "Inventory".into(),
                        ..Default::default()
                    },
                    "Database".into(),
                    "Inventory · Database".into(),
                    window,
                    cx,
                )
                .unwrap();
            let exited = CancellationToken::new();
            ws.plugin_entity.update(cx, |plugin, _| {
                plugin.register_discovery_instance(
                    "open".into(),
                    OpenInstance {
                        plugin: "inventory".into(),
                        generation: 1,
                        provider: "hosts".into(),
                        source: "production".into(),
                        target: "db".into(),
                        cancel: exited.clone(),
                        terminal: Some(terminal.clone()),
                        cleanup: None,
                        owner: Default::default(),
                        host_ssh: None,
                    },
                );
            });

            ws.detach_active_local_terminal_from_palette(window, cx);
            assert!(ws.tab_host.read(cx).terminal_location(id).is_none());
            assert!(terminal.lock().lifecycle().is_running());
            assert!(!exited.is_cancelled());

            ws.attach_detached_local_terminal_session(id, window, cx);
            let pane = ws.tab_host.read(cx).panes()[&ws.active_pane_id(cx).unwrap()].read(cx);
            assert!(Arc::ptr_eq(&pane.shared_session(), &terminal));
            assert_eq!(ws.active_tab(cx).unwrap().title, "Inventory · Database");
            assert_eq!(
                ws.plugin_entity
                    .read(cx)
                    .discovery_terminal_target(&terminal),
                Some(("production".into(), "db".into()))
            );
            assert!(!ws.can_split_active_pane(cx));
            assert!(ws.active_terminal_cwd_scope_and_pane(cx).is_none());
            assert_eq!(
                ws.terminal_command_active_target_label(cx),
                "Inventory · Database"
            );

            let pane_id = ws.active_pane_id(cx).unwrap();
            let target = ws.quick_command_context_for_pane(pane_id, cx).unwrap();
            assert_eq!(target.label, "Inventory · Database");
            let mut command = oxideterm_quick_commands::default_quick_commands()
                .into_iter()
                .find(|command| command.id == "qc-uptime")
                .unwrap();
            command
                .availability
                .protocols
                .push(oxideterm_quick_commands::QuickCommandTargetProtocol::Local);
            assert!(
                !oxideterm_quick_commands::quick_command_available_for_target(&command, &target)
            );
            command.availability.protocols.clear();
            // The detached shell's exit code proves the run action delivered input to this PTY.
            #[cfg(unix)]
            let (body, exit) = (
                "OXIDE_FIXTURE_EXIT=23",
                "exit \"${OXIDE_FIXTURE_EXIT:-1}\"\r",
            );
            #[cfg(windows)]
            let (body, exit) = ("set OXIDE_FIXTURE_EXIT=23", "exit %OXIDE_FIXTURE_EXIT%\r");
            command.command = body.into();
            ws.run_quick_command_model(&command, window, cx);
            assert!(
                ws.terminal
                    .read(cx)
                    .quick_commands
                    .pending_execution
                    .is_none()
            );
            ws.detach_active_local_terminal_from_palette(window, cx);
            terminal.lock().write_input(exit.as_bytes()).unwrap();
            (id, terminal, exited, ws.forwarding_runtime.clone())
        })
    });
    let wait = runtime.spawn(async move {
        tokio::time::timeout(Duration::from_secs(5), exited.cancelled()).await
    });
    cx.foreground_executor()
        .block_test(wait)
        .unwrap()
        .expect("the provider instance must finish when its detached helper exits");
    assert_eq!(
        terminal.lock().lifecycle(),
        oxideterm_terminal::TerminalLifecycle::Exited(Some(23))
    );
    workspace.update(cx, |ws, cx| {
        ws.cleanup_dead_local_terminal_sessions_from_palette(cx);
        assert!(!ws.detached_local_terminals.contains_key(&session_id));
        assert_eq!(
            ws.plugin_entity
                .read(cx)
                .discovery_terminal_target(&terminal),
            None
        );
    });
}
