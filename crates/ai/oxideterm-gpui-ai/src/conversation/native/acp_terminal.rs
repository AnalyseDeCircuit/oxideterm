use std::hash::Hash;

use gpui::{App, AppContext, Window};
use oxideterm_ai::{
    AcpClientEvent, acp_internal_error, acp_kill_terminal_request_id, acp_kill_terminal_response,
    acp_method_not_found, acp_release_terminal_request_id, acp_release_terminal_response,
    acp_terminal_create_spec, acp_terminal_created_response, acp_terminal_not_found_error,
    acp_terminal_output_request_id, acp_terminal_output_response, acp_wait_terminal_request_id,
    acp_wait_terminal_response, next_acp_terminal_id, resolve_acp_terminal_working_directory,
};

use crate::conversation::{
    AiConversationController,
    acp_terminal::{AcpTerminalBridge, AcpTerminalLaunch, AcpTerminalStatus},
};

fn resolve_terminal_launch(
    spec: oxideterm_ai::AcpTerminalCreateSpec,
    cwd: std::path::PathBuf,
) -> Option<AcpTerminalLaunch> {
    // ConPTY merges environment names case-insensitively. Unix keeps Path and PATH distinct.
    let path = spec
        .env
        .iter()
        .find_map(|(key, value)| {
            (key == "PATH" || (cfg!(windows) && key.eq_ignore_ascii_case("PATH"))).then_some(value)
        })
        .cloned()
        .or_else(oxideterm_terminal::local_terminal_search_path);
    let program = which::which_in(&spec.command, path, &cwd).ok()?;
    Some(AcpTerminalLaunch { spec, cwd, program })
}

impl AcpTerminalBridge<oxideterm_gpui_terminal::SharedTerminalSession> {
    pub fn for_native_terminal(
        launch: impl Fn(
            oxideterm_terminal::LocalPtyConfig,
            String,
            &mut gpui::Window,
            &mut gpui::App,
        ) -> Option<oxideterm_gpui_terminal::SharedTerminalSession>
        + 'static,
    ) -> Self {
        use oxideterm_terminal::{LocalCommand, LocalPtyConfig, TerminalLifecycle};

        fn status(lifecycle: TerminalLifecycle) -> AcpTerminalStatus {
            match lifecycle {
                TerminalLifecycle::Running => AcpTerminalStatus::Running,
                TerminalLifecycle::Exited(exit_code) => AcpTerminalStatus::Exited(exit_code),
                TerminalLifecycle::Closed => AcpTerminalStatus::Closed,
            }
        }

        Self {
            launch: Box::new(move |request, window, cx| {
                // ACP supplies a complete argv even when the program is a known shell.
                let AcpTerminalLaunch {
                    mut spec,
                    cwd,
                    program,
                } = request;
                let title = std::path::Path::new(&spec.command)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .filter(|name| !name.is_empty())
                    .unwrap_or("ACP")
                    .to_string();
                let config = LocalPtyConfig {
                    command: Some(LocalCommand {
                        program,
                        args: zeroize::Zeroizing::new(std::mem::take(&mut spec.args)),
                    }),
                    cwd: Some(cwd),
                    env: std::mem::take(&mut spec.env),
                    load_profile: false,
                    ..Default::default()
                };
                launch(config, title, window, cx)
            }),
            read_output: |session| {
                let mut session = session.lock();
                session.read_pending();
                (session.buffer_text(), status(session.lifecycle()))
            },
            status: |session| status(session.lock().lifecycle()),
            stop: |session| session.lock().shutdown(),
        }
    }
}

impl<Node, Terminal> AiConversationController<Node, Terminal>
where
    Node: Clone + Eq + Hash + 'static,
    Terminal: Clone + Send + 'static,
{
    pub fn handle_acp_terminal_event(
        &self,
        agent_id: String,
        event: AcpClientEvent,
        bridge: AcpTerminalBridge<Terminal>,
        window: &mut Window,
        cx: &mut App,
    ) {
        use AcpClientEvent::*;
        match event {
            CreateTerminal {
                request,
                mut response_tx,
            } => {
                let session_id = request.session_id.to_string();
                let Some((root, policy)) =
                    self.acp.read(cx).session_context(&agent_id, &session_id)
                else {
                    let _ = response_tx.send(Err(acp_internal_error(
                        "ACP session context is unavailable",
                    )));
                    return;
                };
                if !policy.terminal {
                    let _ = response_tx.send(Err(acp_method_not_found("terminal/create")));
                    return;
                }
                let spec = match acp_terminal_create_spec(&request) {
                    Ok(spec) => spec,
                    Err(error) => {
                        let _ = response_tx.send(Err(error));
                        return;
                    }
                };
                let window = window.window_handle();
                let runtime = self.state.read(cx).task_runtime().clone();
                self.acp.update(cx, |_, cx| {
                    cx.spawn(async move |acp, cx| {
                        let cwd = match resolve_acp_terminal_working_directory(
                            &root,
                            spec.cwd.as_deref(),
                        )
                        .await
                        {
                            Ok(cwd) => cwd,
                            Err(error) => {
                                let _ = response_tx.send(Err(error));
                                return;
                            }
                        };
                        // PATH can contain network mounts. The worker only resolves paths;
                        // it never launches a process after cancellation.
                        let lookup =
                            runtime.spawn_blocking(move || resolve_terminal_launch(spec, cwd));
                        let result = tokio::select! {
                            _ = response_tx.closed() => return,
                            result = lookup => result,
                        };
                        let Ok(Some(launch)) = result else {
                            let _ = response_tx.send(Err(acp_internal_error(
                                "ACP terminal program could not be resolved",
                            )));
                            return;
                        };
                        let _ = cx.update_window(window, |_, window, cx| {
                            if response_tx.is_closed() {
                                return;
                            }
                            let Some(acp) = acp.upgrade() else { return };
                            // The session may have closed or changed roots during lookup.
                            if !acp
                                .read(cx)
                                .session_context(&agent_id, &session_id)
                                .is_some_and(|(current, policy)| current == root && policy.terminal)
                            {
                                let _ =
                                    response_tx.send(Err(acp_method_not_found("terminal/create")));
                                return;
                            }
                            let output_limit = launch.spec.output_byte_limit;
                            let terminal_id = next_acp_terminal_id();
                            let Some(session) = (bridge.launch)(launch, window, cx) else {
                                let _ = response_tx.send(Err(acp_internal_error(
                                    "ACP terminal could not be created",
                                )));
                                return;
                            };
                            acp.update(cx, |acp, _| {
                                acp.register_terminal(
                                    terminal_id.clone(),
                                    agent_id,
                                    session_id,
                                    session,
                                    output_limit,
                                );
                            });
                            let _ =
                                response_tx.send(Ok(acp_terminal_created_response(&terminal_id)));
                        });
                    })
                    .detach();
                });
            }
            TerminalOutput {
                request,
                response_tx,
            } => {
                let terminal = self.acp.read(cx).terminal(
                    &acp_terminal_output_request_id(&request),
                    &agent_id,
                    &request.session_id.to_string(),
                );
                let response = terminal
                    .ok_or_else(acp_terminal_not_found_error)
                    .map(|terminal| {
                        let (output, status) = (bridge.read_output)(&terminal.session);
                        acp_terminal_output_response(
                            output,
                            terminal.output_byte_limit,
                            status.exit_code(),
                        )
                    });
                let _ = response_tx.send(response);
            }
            ReleaseTerminal {
                request,
                response_tx,
            } => {
                let terminal = self.acp.update(cx, |acp, _| {
                    acp.release_terminal(
                        &acp_release_terminal_request_id(&request),
                        &agent_id,
                        &request.session_id.to_string(),
                    )
                });
                let response = terminal
                    .ok_or_else(acp_terminal_not_found_error)
                    .map(|terminal| {
                        (bridge.stop)(&terminal.session);
                        acp_release_terminal_response()
                    });
                let _ = response_tx.send(response);
            }
            KillTerminal {
                request,
                response_tx,
            } => {
                let terminal = self.acp.read(cx).terminal(
                    &acp_kill_terminal_request_id(&request),
                    &agent_id,
                    &request.session_id.to_string(),
                );
                let response = terminal
                    .ok_or_else(acp_terminal_not_found_error)
                    .map(|terminal| {
                        (bridge.stop)(&terminal.session);
                        acp_kill_terminal_response()
                    });
                let _ = response_tx.send(response);
            }
            WaitForTerminalExit {
                request,
                mut response_tx,
            } => {
                let Some(terminal) = self.acp.read(cx).terminal(
                    &acp_wait_terminal_request_id(&request),
                    &agent_id,
                    &request.session_id.to_string(),
                ) else {
                    let _ = response_tx.send(Err(acp_terminal_not_found_error()));
                    return;
                };
                let status = bridge.status;
                self.state.read(cx).task_runtime().spawn(async move {
                    loop {
                        let current = status(&terminal.session);
                        if !matches!(current, AcpTerminalStatus::Running) {
                            let _ = response_tx
                                .send(Ok(acp_wait_terminal_response(current.exit_code())));
                            return;
                        }
                        tokio::select! {
                            _ = tokio::time::sleep(std::time::Duration::from_millis(50)) => {}
                            _ = response_tx.closed() => return,
                        }
                    }
                });
            }
            _ => unreachable!("non-terminal ACP requests are handled before terminal dispatch"),
        }
    }
}

#[cfg(all(test, windows))]
#[test]
fn acp_terminal_resolves_mixed_case_path_before_the_inherited_path() {
    let cwd = tempfile::tempdir().unwrap();
    let bin = cwd.path().join("tools");
    std::fs::create_dir(&bin).unwrap();
    let expected = bin.join("cmd.exe");
    std::fs::copy(
        std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join(r"System32\cmd.exe"),
        &expected,
    )
    .unwrap();
    for key in ["Path", "PaTh"] {
        let spec = oxideterm_ai::AcpTerminalCreateSpec {
            command: "cmd.exe".into(),
            args: vec![],
            env: [(key.into(), bin.display().to_string())].into(),
            cwd: None,
            output_byte_limit: None,
        };
        let launch = resolve_terminal_launch(spec, cwd.path().to_owned()).unwrap();
        assert_eq!(launch.program, expected);
    }
}

#[cfg(all(test, unix))]
#[gpui::test]
fn acp_terminal_preserves_shell_named_program_and_arguments(cx: &mut gpui::TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    use oxideterm_gpui_terminal::{TerminalPane, TerminalUiPreferences};
    use oxideterm_terminal::TerminalCwdIntegrationLaunchState;

    let cwd = tempfile::tempdir().unwrap();
    let program = cwd.path().join("bash");
    std::fs::write(&program, "#!/bin/sh\nprintf '<%s>' \"$@\"\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let cx = cx.add_empty_window();
    for command in ["bash", "./bash", program.to_str().unwrap(), "sh"] {
        let bridge = AcpTerminalBridge::for_native_terminal(|config, _, _, _| {
            let preferences = TerminalUiPreferences {
                current_directory_awareness_enabled: true,
                command_marks_enabled: true,
                ..Default::default()
            };
            Some(TerminalPane::local_shared_session(config, &preferences).unwrap())
        });
        let mut args = vec!["-c".into(), "two words".into(), "".into()];
        let mut env = std::collections::HashMap::new();
        if command == "sh" {
            // Exercise the inherited search path with a real shell and its own argv.
            env.insert("Path".into(), ".".into());
            args.splice(
                0..0,
                ["-c".into(), "printf '<%s>' \"$@\"".into(), "probe".into()],
            );
        } else {
            env.insert("PATH".into(), ".".into());
        }
        let spec = oxideterm_ai::AcpTerminalCreateSpec {
            command: command.into(),
            args,
            env,
            cwd: None,
            output_byte_limit: None,
        };
        let launch = resolve_terminal_launch(spec, cwd.path().to_owned()).unwrap();
        let session = cx
            .update(|window, cx| (bridge.launch)(launch, window, cx))
            .unwrap();
        assert_eq!(
            session.lock().cwd_integration_launch_state(),
            TerminalCwdIntegrationLaunchState::NotRequested
        );
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let (output, status) = (bridge.read_output)(&session);
            if !matches!(status, AcpTerminalStatus::Running) {
                assert_eq!(output.trim(), "<-c><two words><>");
                break;
            }
            assert!(Instant::now() < deadline, "ACP program did not exit");
            std::thread::sleep(Duration::from_millis(10));
        }
        (bridge.stop)(&session);
    }
}
