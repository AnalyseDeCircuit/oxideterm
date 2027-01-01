use super::mux_user::{
    MuxSudoSpec, mux_sudo_output_failure, mux_sudo_output_failure_for_result, wrap_mux_sudo_target,
};
use super::*;
use oxideterm_connection_monitor::multiplexer::Multiplexer;
use oxideterm_connection_monitor::mux_user::MuxSudoFailure;
use oxideterm_ssh::{ConnectionConsumer, RemoteEnvInfo, SshCommandOutput, SshConfig};
use std::sync::Mutex;
use zeroize::Zeroizing;

fn fixture_entity_with_remote(
    cx: &mut gpui::TestAppContext,
    os_type: &str,
) -> (gpui::Entity<HostToolsEntity>, String) {
    let registry = SshConnectionRegistry::default();
    let handle = registry.acquire(
        SshConfig {
            host: format!("{os_type}.example"),
            ..Default::default()
        },
        ConnectionConsumer::NodeRouter(format!("node-{os_type}")),
    );
    let id = handle.connection_id().to_owned();
    handle.set_remote_env(RemoteEnvInfo {
        os_type: os_type.to_owned(),
        ..RemoteEnvInfo::unknown()
    });
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| HostToolsEntity::new(tx, rx, registry, cx));
    entity.update(cx, |host, cx| {
        host.select_tool(ContextSidebarTool::Tmux, cx);
        host.select_connection(id.clone(), None, cx);
        host.sync_mux_user_host(&id, cx);
        host.host_tmux.user.failed = false;
        host.host_tmux.user.login_user = Some("alice".to_owned());
        host.host_tmux.user.users = vec!["alice".into(), "root".into(), "bob".into()];
    });
    (entity, id)
}

#[gpui::test]
fn mux_user_switch_scopes_sudo_to_non_login_user_and_clears_password(
    cx: &mut gpui::TestAppContext,
) {
    let (entity, id) = fixture_entity_with_remote(cx, "Linux");
    let (win_entity, win_id) = fixture_entity_with_remote(cx, "Windows");

    entity.read_with(cx, |host, _| {
        assert!(host.mux_user_selector_supported(&id));
        assert_eq!(host.mux_selected_sudo_user(&id), None);
        assert!(host.mux_sudo_spec_for(&id).is_none());
        assert_eq!(
            host.wrap_mux_terminal_command(&id, "tmux attach -t main".into()),
            "tmux attach -t main"
        );
    });
    win_entity.read_with(cx, |host, _| {
        assert!(!host.mux_user_selector_supported(&win_id));
        assert!(!host.mux_user_selector_supported(LOCAL_HOST_CONNECTION_ID));
    });

    entity.update(cx, |host, cx| {
        host.select_mux_user("bob", cx);
        let spec = host.mux_sudo_spec_for(&id).expect("bob uses sudo");
        assert_eq!(spec.user, "bob");
        assert!(spec.password.is_none());

        host.host_tmux
            .user
            .sudo_passwords
            .insert("bob".to_owned(), Zeroizing::new("pw-bob-9".to_owned()));
        let spec = host
            .mux_sudo_spec_for(&id)
            .expect("bob spec with session password");
        assert_eq!(
            spec.password.as_deref().map(String::as_str),
            Some("pw-bob-9")
        );
        let terminal = host.wrap_mux_terminal_command(&id, "tmux attach -t main".into());
        assert!(terminal.starts_with("sudo -H -u bob -- /bin/sh -c "));
        assert!(terminal.contains(".local/bin:$HOME/.cargo/bin"));
        assert!(terminal.contains("tmux attach -t main"));
        assert!(!terminal.contains('\n'));
        assert!(!terminal.contains("pw-bob-9"));
        assert!(!terminal.contains("-S"));

        // Session cache keeps each user's verified password isolated: visiting
        // the login user or another user never reuses bob's password, and
        // returning to bob reuses it without prompting again.
        host.select_mux_user("alice", cx);
        assert!(host.mux_sudo_spec_for(&id).is_none());
        assert_eq!(host.host_tmux.user.selected_user, None);
        host.select_mux_user("root", cx);
        assert!(
            host.mux_sudo_spec_for(&id)
                .is_some_and(|s| s.password.is_none())
        );
        host.select_mux_user("bob", cx);
        assert!(host.ui.host_mux_sudo_dialog.is_none());
        assert_eq!(
            host.mux_sudo_spec_for(&id)
                .and_then(|s| s.password)
                .map(|p| p.as_str().to_owned()),
            Some("pw-bob-9".to_owned())
        );

        // Dismissing a fresh password dialog zeroizes its draft while preserving
        // other users' already-verified session passwords.
        host.select_mux_user("root", cx);
        host.open_mux_sudo_dialog_inner("root", None, cx);
        if let Some(dialog) = host.ui.host_mux_sudo_dialog.as_mut() {
            dialog.password = Zeroizing::new("unverified-draft".to_owned());
        }
        let epoch_before_dismiss = host.host_tmux.user.epoch;
        host.dismiss_mux_sudo_dialog(cx);
        assert!(host.host_tmux.user.epoch > epoch_before_dismiss);
        assert!(host.ui.host_mux_sudo_dialog.is_none());
        assert!(host.host_tmux.user.sudo_passwords.contains_key("bob"));
        assert!(!host.host_tmux.user.sudo_passwords.contains_key("root"));
        assert!(host.host_tmux.user.prompt_dismissed);
    });
}

#[test]
fn mux_sudo_capture_decorator_uses_stdin_for_password_and_flags_stderr() {
    struct RecordingCapture {
        plain_calls: Mutex<Vec<String>>,
        secret_calls: Mutex<Vec<(String, Vec<u8>)>>,
    }

    impl HostCapture for RecordingCapture {
        fn run_command_capture<'a>(
            &'a self,
            command: &'a str,
            _timeout: Duration,
            _max_output_size: usize,
        ) -> HostCaptureFuture<'a, HostCommandOutput> {
            self.plain_calls.lock().unwrap().push(command.to_owned());
            Box::pin(async {
                Ok(HostCommandOutput {
                    stdout: "session-a\n".to_owned(),
                    stderr: String::new(),
                    exit_code: Some(0),
                    truncated: false,
                })
            })
        }

        fn run_secret_command_capture_with_stdin<'a>(
            &'a self,
            command: &'a str,
            stdin: Zeroizing<Vec<u8>>,
            _timeout: Duration,
            _max_output_size: usize,
        ) -> HostCaptureFuture<'a, HostSecretCommandOutput> {
            self.secret_calls
                .lock()
                .unwrap()
                .push((command.to_owned(), stdin.to_vec()));
            Box::pin(async {
                Ok(HostSecretCommandOutput {
                    stdout: Zeroizing::new(Vec::new()),
                    stderr: Zeroizing::new(b"sudo: a password is required\n".to_vec()),
                    exit_code: Some(1),
                    truncated: false,
                })
            })
        }
    }

    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let inner_recorder = std::sync::Arc::new(RecordingCapture {
        plain_calls: Mutex::new(Vec::new()),
        secret_calls: Mutex::new(Vec::new()),
    });
    let inner: HostCaptureTarget = inner_recorder.clone();

    let (plain_target, plain_info) = wrap_mux_sudo_target(
        inner.clone(),
        Some(MuxSudoSpec {
            connection_id: "conn-1".into(),
            user: "bob".into(),
            password: None,
            credential_generation: 0,
        }),
    );
    let plain_out = runtime.block_on(plain_target.capture_observed(
        "tmux list-sessions",
        Duration::from_secs(5),
        4096,
        &mut Default::default(),
    ));
    let plain_out = plain_out.expect("plain capture succeeds");
    assert_eq!(plain_out.stdout, "session-a\n");
    {
        let plain_calls = inner_recorder.plain_calls.lock().unwrap();
        assert_eq!(plain_calls.len(), 1);
        assert!(plain_calls[0].contains("sudo -n -H -u bob -- /bin/sh -c"));
    }
    assert!(mux_sudo_output_failure_for_result(&Ok(plain_out), &plain_info).is_none());

    let (pw_target, pw_info) = wrap_mux_sudo_target(
        inner,
        Some(MuxSudoSpec {
            connection_id: "conn-1".into(),
            user: "bob".into(),
            password: Some(Zeroizing::new("stdin-pw".to_owned())),
            credential_generation: 4,
        }),
    );
    let pw_out = runtime.block_on(pw_target.capture_observed(
        "tmux list-sessions",
        Duration::from_secs(5),
        4096,
        &mut Default::default(),
    ));
    let pw_out = pw_out.expect("capture output converts");
    {
        let secret_calls = inner_recorder.secret_calls.lock().unwrap();
        assert_eq!(secret_calls.len(), 1);
        assert!(secret_calls[0].0.starts_with("env LC_ALL=C sudo -S -p "));
        assert_eq!(secret_calls[0].1, b"stdin-pw\n");
    }
    assert_eq!(
        mux_sudo_output_failure(&pw_out, &pw_info),
        Some(MuxSudoFailureEvent {
            connection_id: "conn-1".into(),
            user: "bob".into(),
            kind: MuxSudoFailure::PasswordRequired,
            credential_generation: 4,
        })
    );
}

#[gpui::test]
fn mux_sudo_stale_failure_keeps_new_run_and_current_failure_opens_prompt_once(
    cx: &mut gpui::TestAppContext,
) {
    let (entity, id) = fixture_entity_with_remote(cx, "Linux");
    let sender = entity.update(cx, |host, cx| {
        host.select_mux_user("bob", cx);
        host.host_tmux.mux.provider = Some(Multiplexer::Zellij);
        host.host_tmux
            .user
            .sudo_passwords
            .insert("bob".into(), Zeroizing::new("cached-pw".into()));
        let running = MuxSnapshotRequest {
            provider: Multiplexer::Zellij,
            connection_id: id.clone(),
            target_user: Some("bob".into()),
            feedback: HostSnapshotFeedback::Silent,
            generation: 12,
        };
        host.host_tmux.mux.snapshot_running = Some(running);
        host.reliable_delivery_tx.clone()
    });

    let stale_request = MuxSnapshotRequest {
        generation: 11,
        ..host_request(&id)
    };
    sender
        .send(crate::delivery::HostToolsReliableDelivery::MuxSnapshot(
            MuxSnapshotDelivery {
                request: stale_request,
                result: Ok(SshCommandOutput {
                    stdout: "stale-stdout".into(),
                    stderr: "sudo: a password is required\n".into(),
                    exit_code: Some(1),
                    truncated: false,
                }),
                sudo_failure: Some(MuxSudoFailureEvent {
                    connection_id: id.clone(),
                    user: "bob".into(),
                    kind: MuxSudoFailure::PasswordRequired,
                    credential_generation: 0,
                }),
            },
        ))
        .unwrap();
    cx.run_until_parked();

    entity.read_with(cx, |host, _| {
        let running = host.host_tmux.mux.snapshot_running.as_ref().unwrap();
        assert_eq!(
            running.generation, 12,
            "stale failure must not free newer slot"
        );
        assert!(host.ui.host_mux_sudo_dialog.is_none());
        assert_eq!(
            host.host_tmux
                .user
                .sudo_passwords
                .get("bob")
                .map(|p| p.as_str()),
            Some("cached-pw")
        );
    });

    sender
        .send(crate::delivery::HostToolsReliableDelivery::MuxSnapshot(
            MuxSnapshotDelivery {
                request: host_request(&id),
                result: Ok(SshCommandOutput {
                    stdout: "sudo failed body".into(),
                    stderr: "sudo: a password is required\n".into(),
                    exit_code: Some(1),
                    truncated: false,
                }),
                sudo_failure: Some(MuxSudoFailureEvent {
                    connection_id: id.clone(),
                    user: "bob".into(),
                    kind: MuxSudoFailure::PasswordRequired,
                    credential_generation: 0,
                }),
            },
        ))
        .unwrap();
    cx.run_until_parked();

    entity.read_with(cx, |host, _| {
        assert!(host.host_tmux.mux.snapshot_running.is_none());
        assert!(!host.host_tmux.user.sudo_passwords.contains_key("bob"));
        let dialog = host.ui.host_mux_sudo_dialog.as_ref().unwrap();
        assert_eq!(dialog.target_user, "bob");
        assert_eq!(
            host.ui.focused_input,
            Some(HostToolsTextInput::MuxSudoPassword)
        );
        assert!(host.host_tmux.mux.snapshot.is_none());
    });

    // Dismissing once suppresses repeated auto-prompts from polling failures.
    entity.update(cx, |host, cx| {
        host.dismiss_mux_sudo_dialog(cx);
        host.host_tmux.snapshot_running = Some(host_tmux_request(&id));
        host.host_tmux.snapshot_in_flight = true;
        let delivery = HostTmuxSnapshotDelivery {
            request: host_tmux_request(&id),
            result: Ok(SshCommandOutput {
                stdout: String::new(),
                stderr: "sudo: a password is required".into(),
                exit_code: Some(1),
                truncated: false,
            }),
            sudo_failure: Some(MuxSudoFailureEvent {
                connection_id: id.clone(),
                user: "bob".into(),
                kind: MuxSudoFailure::PasswordRequired,
                credential_generation: 0,
            }),
        };
        let mut wrapped = crate::delivery::HostToolsReliableDelivery::TmuxSnapshot(delivery);
        assert!(host.consume_mux_sudo_delivery(&mut wrapped, cx));
        assert!(host.ui.host_mux_sudo_dialog.is_none());
        assert!(host.host_tmux.snapshot_running.is_none());
        assert!(!host.host_tmux.snapshot_in_flight);
    });
}

#[gpui::test]
fn mux_sudo_dialog_redacts_debug_and_typing_clears_saved_credential_choice(
    cx: &mut gpui::TestAppContext,
) {
    let (entity, _id) = fixture_entity_with_remote(cx, "Linux");
    entity.update(cx, |host, cx| {
        host.select_mux_user("bob", cx);
        host.host_tmux
            .user
            .sudo_passwords
            .insert("bob".into(), Zeroizing::new("session-topsecret".into()));
        assert!(!format!("{:?}", host.host_tmux.user).contains("session-topsecret"));

        host.open_mux_sudo_dialog_inner("bob", None, cx);
        if let Some(dialog) = host.ui.host_mux_sudo_dialog.as_mut() {
            dialog.credentials = vec![MuxSudoCredentialChoice {
                scope_id: "scope".into(),
                credential_id: "cred".into(),
                label: "Saved root".into(),
                username_hint: Some("bob".into()),
            }];
            dialog.selected_credential = Some(0);
            dialog.error = Some(MuxSudoFailure::AuthFailed);
        }
        assert!(host.replace_text_input(
            HostToolsTextInput::MuxSudoPassword,
            None,
            "typed-draft-secret",
        ));
        let dialog = host.ui.host_mux_sudo_dialog.as_ref().unwrap();
        assert_eq!(dialog.password.as_str(), "typed-draft-secret");
        assert_eq!(dialog.selected_credential, None);
        assert_eq!(dialog.error, None);
        assert!(!format!("{:?}", dialog).contains("typed-draft-secret"));
        assert_eq!(
            host.ui.input_value(HostToolsTextInput::MuxSudoPassword),
            Some("typed-draft-secret")
        );
        assert_eq!(
            host.window_modal_snapshot(),
            Some(HostToolsWindowModalSnapshot::SudoPassword)
        );
        host.dismiss_mux_sudo_dialog(cx);
        assert!(host.ui.host_mux_sudo_dialog.is_none());
    });
}

fn host_request(id: &str) -> MuxSnapshotRequest {
    MuxSnapshotRequest {
        provider: Multiplexer::Zellij,
        connection_id: id.to_owned(),
        target_user: Some("bob".into()),
        feedback: HostSnapshotFeedback::Silent,
        generation: 12,
    }
}

fn host_tmux_request(id: &str) -> HostTmuxSnapshotRequest {
    HostTmuxSnapshotRequest {
        generation: 1,
        connection_id: id.to_owned(),
        target_user: Some("bob".into()),
        feedback: HostSnapshotFeedback::Silent,
        search_query: String::new(),
        failure_fallback: "failed".into(),
        unavailable_fallback: "unavailable".into(),
    }
}

#[gpui::test]
fn switching_back_after_unavailable_user_dispatches_fresh_sudo_snapshot(
    cx: &mut gpui::TestAppContext,
) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (entity, id) = fixture_entity_with_remote(cx, "Linux");
    entity.update(cx, |host, cx| {
        if let HostBackend::Desktop(desktop) = &host.backend {
            desktop
                .registry
                .mark_state_without_event(&id, oxideterm_ssh::ConnectionState::Active);
        }
        host.lifecycle_runtime = Some(runtime.handle().clone());
        host.messages = Some(HostToolsMessages::default());
        host.visibility = HostToolsVisibility::VisibleSidebar;
        host.test_snapshot_dispatches = Some(Vec::new());

        // User `bob` has no running tmux server: the snapshot is Unavailable,
        // which normally stops automatic polling for the shared tool key.
        host.host_tmux.snapshot = Some(Arc::new(ResourceTmuxSnapshot {
            status: ResourceTmuxStatus::Unavailable,
            ..Default::default()
        }));
        host.record_poll_result(ContextSidebarTool::Tmux, &id, false, cx);
        assert!(host.refresh_state().stopped);
        host.test_snapshot_dispatches.as_mut().unwrap().clear();

        // Switching back to `root` must not inherit `bob`'s stopped poll state:
        // a fresh snapshot targeting `root` has to be requested again.
        host.select_mux_user("root", cx);
        assert_eq!(host.mux_selected_sudo_user(&id).as_deref(), Some("root"));
        assert!(!host.refresh_state().stopped);
        assert_eq!(
            host.test_snapshot_dispatches.as_deref(),
            Some(&[ContextSidebarTool::Tmux][..])
        );
        assert!(host.host_tmux.snapshot.is_none());
    });
}

#[gpui::test]
fn tmux_snapshot_a_to_b_to_a_ignores_older_identical_target_capture(cx: &mut gpui::TestAppContext) {
    let (entity, id) = fixture_entity_with_remote(cx, "Linux");
    let sender = entity.update(cx, |host, cx| {
        host.select_mux_user("bob", cx);
        let running = HostTmuxSnapshotRequest {
            generation: 20,
            ..host_tmux_request(&id)
        };
        host.host_tmux.snapshot_running = Some(running);
        host.host_tmux.snapshot_in_flight = true;
        host.reliable_delivery_tx.clone()
    });

    // A previous A capture whose connection, user, feedback and search strings
    // all match the newer A capture, differing only in generation.
    let stale_request = HostTmuxSnapshotRequest {
        generation: 19,
        ..host_tmux_request(&id)
    };
    sender
        .send(crate::delivery::HostToolsReliableDelivery::TmuxSnapshot(
            HostTmuxSnapshotDelivery {
                request: stale_request,
                result: Err(()),
                sudo_failure: None,
            },
        ))
        .unwrap();
    cx.run_until_parked();

    entity.read_with(cx, |host, _| {
        assert_eq!(
            host.host_tmux
                .snapshot_running
                .as_ref()
                .map(|r| r.generation),
            Some(20),
            "older identical-target completion must not clear newer capture slot"
        );
        assert!(host.host_tmux.snapshot_in_flight);
        assert!(host.host_tmux.snapshot.is_none());
    });

    let current_request = HostTmuxSnapshotRequest {
        generation: 20,
        ..host_tmux_request(&id)
    };
    sender
        .send(crate::delivery::HostToolsReliableDelivery::TmuxSnapshot(
            HostTmuxSnapshotDelivery {
                request: current_request,
                result: Err(()),
                sudo_failure: None,
            },
        ))
        .unwrap();
    cx.run_until_parked();
    entity.read_with(cx, |host, _| {
        assert!(host.host_tmux.snapshot_running.is_none());
        assert!(!host.host_tmux.snapshot_in_flight);
    });
}

#[gpui::test]
fn stale_password_failure_keeps_new_verified_password_until_current_generation_fails(
    cx: &mut gpui::TestAppContext,
) {
    use super::mux_user::MuxSudoCaptureInfo;

    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let runtime_handle = runtime.handle().clone();
    let (entity, id) = fixture_entity_with_remote(cx, "Linux");
    let (sender, stale_delivery) = entity.update(cx, |host, cx| {
        host.visibility = HostToolsVisibility::VisibleSidebar;
        host.monitoring.tmux_enabled = true;
        host.messages = Some(HostToolsMessages::default());
        host.lifecycle_runtime = Some(runtime_handle);
        if let HostBackend::Desktop(desktop) = &host.backend {
            desktop
                .registry
                .mark_state_without_event(&id, oxideterm_ssh::ConnectionState::Active);
        }
        host.select_mux_user("bob", cx);
        host.host_tmux
            .user
            .sudo_passwords
            .insert("bob".into(), Zeroizing::new("old-pw".into()));
        let old_spec = host.mux_sudo_spec_for(&id).expect("bob sudo spec");
        assert_eq!(old_spec.credential_generation, 0);
        let old_info = MuxSudoCaptureInfo {
            connection_id: old_spec.connection_id,
            user: old_spec.user,
            password_supplied: true,
            credential_generation: old_spec.credential_generation,
        };

        // While the old capture runs with old-pw, the user verifies and caches
        // new-pw, advancing bob's credential generation to 1.
        host.host_tmux
            .user
            .sudo_passwords
            .insert("bob".into(), Zeroizing::new("new-pw".into()));
        host.host_tmux.user.bump_password_generation("bob");

        let failure_output = HostCommandOutput {
            stdout: String::new(),
            stderr: "Sorry, try again.\nsudo: 3 incorrect password attempts\n".into(),
            exit_code: Some(1),
            truncated: false,
        };
        let stale_failure = mux_sudo_output_failure(&failure_output, &Some(old_info))
            .expect("wrong-password stderr classifies as sudo failure");

        let running = HostTmuxSnapshotRequest {
            generation: 7,
            ..host_tmux_request(&id)
        };
        host.host_tmux.snapshot_running = Some(running.clone());
        host.host_tmux.snapshot_in_flight = true;
        host.test_snapshot_dispatches = Some(Vec::new());
        (
            host.reliable_delivery_tx.clone(),
            HostTmuxSnapshotDelivery {
                request: running,
                result: Ok(failure_output),
                sudo_failure: Some(stale_failure),
            },
        )
    });

    sender
        .send(crate::delivery::HostToolsReliableDelivery::TmuxSnapshot(
            stale_delivery,
        ))
        .unwrap();
    cx.run_until_parked();

    entity.read_with(cx, |host, _| {
        assert_eq!(
            host.host_tmux
                .user
                .sudo_passwords
                .get("bob")
                .map(|p| p.as_str()),
            Some("new-pw"),
            "failure from superseded password must not evict newly verified password"
        );
        assert!(host.ui.host_mux_sudo_dialog.is_none());
        assert!(
            host.host_tmux.snapshot_running.is_none(),
            "completed old capture still releases its own matching slot"
        );
    });
    entity.read_with(cx, |host, _| {
        assert_eq!(
            host.test_snapshot_dispatches.as_deref(),
            Some(&[ContextSidebarTool::Tmux][..]),
            "stale failure after verification must dispatch a fresh snapshot"
        );
    });

    // Control: a failure from the *current* credential generation still evicts
    // the cached password and prompts again.
    entity.update(cx, |host, _cx| {
        let current_request = HostTmuxSnapshotRequest {
            generation: 8,
            ..host_tmux_request(&id)
        };
        host.host_tmux.snapshot_running = Some(current_request);
        host.host_tmux.snapshot_in_flight = true;
    });
    sender
        .send(crate::delivery::HostToolsReliableDelivery::TmuxSnapshot(
            HostTmuxSnapshotDelivery {
                request: HostTmuxSnapshotRequest {
                    generation: 8,
                    ..host_tmux_request(&id)
                },
                result: Ok(SshCommandOutput {
                    stdout: String::new(),
                    stderr: "sudo: a password is required\n".into(),
                    exit_code: Some(1),
                    truncated: false,
                }),
                sudo_failure: Some(MuxSudoFailureEvent {
                    connection_id: id.clone(),
                    user: "bob".into(),
                    kind: MuxSudoFailure::PasswordRequired,
                    credential_generation: 1,
                }),
            },
        ))
        .unwrap();
    cx.run_until_parked();

    entity.read_with(cx, |host, _| {
        assert!(!host.host_tmux.user.sudo_passwords.contains_key("bob"));
        assert!(
            host.ui
                .host_mux_sudo_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.target_user == "bob")
        );
    });
}

#[gpui::test]
fn switching_host_from_other_tool_clears_cached_mux_passwords(cx: &mut gpui::TestAppContext) {
    let registry = SshConnectionRegistry::default();
    let acquire_remote = |tag: &str| {
        let handle = registry.acquire(
            SshConfig {
                host: format!("{tag}.example"),
                ..Default::default()
            },
            ConnectionConsumer::NodeRouter(format!("node-{tag}")),
        );
        handle.set_remote_env(RemoteEnvInfo {
            os_type: "Linux".to_owned(),
            ..RemoteEnvInfo::unknown()
        });
        handle.connection_id().to_owned()
    };
    let id_a = acquire_remote("host-a");
    let id_b = acquire_remote("host-b");
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let entity = cx.new(|cx| HostToolsEntity::new(tx, rx, registry.clone(), cx));

    entity.update(cx, |host, cx| {
        host.select_tool(ContextSidebarTool::Tmux, cx);
        host.select_connection(id_a.clone(), None, cx);
        host.sync_mux_user_host(&id_a, cx);
        host.host_tmux.user.failed = false;
        host.host_tmux.user.login_user = Some("alice".to_owned());
        host.host_tmux.user.users = vec!["alice".into(), "root".into(), "bob".into()];
        host.select_mux_user("bob", cx);
        host.host_tmux
            .user
            .sudo_passwords
            .insert("bob".into(), Zeroizing::new("host-a-secret".into()));

        // Leave the multiplexer page before changing hosts: sync_mux_user_host
        // will not run on the Services page, so select_host must clear secrets.
        host.select_tool(ContextSidebarTool::Services, cx);
        host.select_connection(id_b.clone(), None, cx);
        assert!(host.host_tmux.user.sudo_passwords.is_empty());

        host.select_connection(id_a.clone(), None, cx);
        assert!(
            host.host_tmux.user.sudo_passwords.is_empty(),
            "host A password must not reappear when returning from host B"
        );
        assert!(!format!("{:?}", host.host_tmux.user).contains("host-a-secret"));
    });
}

#[test]
fn mux_verify_caches_only_passwords_sudo_actually_challenged() {
    use super::mux_user::classify_mux_sudo_verify_output;

    let sentinel = oxideterm_connection_monitor::mux_user::MUX_SUDO_PROMPT_SENTINEL;
    assert_eq!(
        classify_mux_sudo_verify_output(Some(0), &format!("{sentinel}verify\n")),
        Ok(true),
        "sudo prompt sentinel followed by success verifies the password"
    );
    assert_eq!(
        classify_mux_sudo_verify_output(Some(0), "alice\n"),
        Ok(false),
        "NOPASSWD or active timestamp must not mark input as verified"
    );
    assert_eq!(
        classify_mux_sudo_verify_output(
            Some(1),
            &format!(
                "{sentinel}Sorry, try again.\n{sentinel}sudo: 3 incorrect password attempts\n"
            ),
        ),
        Err(MuxSudoFailure::AuthFailed)
    );
    assert_eq!(
        classify_mux_sudo_verify_output(Some(1), "sudo: a password is required\n"),
        Err(MuxSudoFailure::PasswordRequired)
    );
}

#[gpui::test]
fn mux_prompt_cancel_and_transport_change_clear_sudo_dialog_and_passwords(
    cx: &mut gpui::TestAppContext,
) {
    // Keep both workers queued until the transport has been replaced.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let (entity, id) = fixture_entity_with_remote(cx, "Linux");
    entity.update(cx, |host, cx| {
        host.select_mux_user("bob", cx);
        host.host_tmux
            .user
            .sudo_passwords
            .insert("bob".into(), Zeroizing::new("cached-bob-pw".into()));
        host.open_mux_sudo_dialog_inner("bob", None, cx);
        if let Some(dialog) = host.ui.host_mux_sudo_dialog.as_mut() {
            dialog.password = Zeroizing::new("in-progress-draft".into());
        }
        assert!(host.ui.host_mux_sudo_dialog.is_some());

        host.cancel_page_prompts(cx);
        assert!(host.ui.host_mux_sudo_dialog.is_none());
        assert_ne!(
            host.ui.focused_input,
            Some(HostToolsTextInput::MuxSudoPassword)
        );

        host.host_tmux
            .user
            .sudo_passwords
            .insert("bob".into(), Zeroizing::new("second-pw".into()));
        host.lifecycle_runtime = Some(runtime.handle().clone());
        host.refresh_mux_user_list(cx);
        assert!(host.host_tmux.user.list_task.is_some());
        let list_epoch = host.host_tmux.user.list_epoch;
        host.open_mux_sudo_dialog_inner("bob", None, cx);
        host.ui.host_mux_sudo_dialog.as_mut().unwrap().password = Zeroizing::new("pending".into());
        host.submit_mux_sudo_password(cx);
        assert!(
            host.ui
                .host_mux_sudo_dialog
                .as_ref()
                .unwrap()
                .verify_task
                .is_some()
        );
        let epoch_before = host.host_tmux.user.epoch;
        host.invalidate_mux_sudo_for_transport_change(cx);
        assert!(host.host_tmux.user.sudo_passwords.is_empty());
        assert!(host.host_tmux.user.epoch > epoch_before);
        assert!(host.ui.host_mux_sudo_dialog.is_none());
        assert!(!host.host_tmux.user.prompt_dismissed);
        assert_eq!(host.host_tmux.user.selected_user.as_deref(), Some("bob"));
        assert!(host.host_tmux.user.list_task.is_none());
        assert_ne!(host.host_tmux.user.list_epoch, list_epoch);
        host.refresh_mux_user_list(cx);
        assert!(host.host_tmux.user.list_task.is_some());
        host.finish_mux_sudo_verify(
            &id,
            "bob",
            epoch_before,
            None,
            Some((Zeroizing::new("old-transport".into()), Ok(true))),
            cx,
        );
        assert!(!host.host_tmux.user.sudo_passwords.contains_key("bob"));
        host.pause_page_reads(cx);
        assert!(host.host_tmux.user.list_task.is_none());
    });
}

#[gpui::test]
fn ai_authorized_mux_route_bypasses_sidebar_sudo_target_replacement(cx: &mut gpui::TestAppContext) {
    struct RouteCapture;

    impl HostCapture for RouteCapture {
        fn run_command_capture<'a>(
            &'a self,
            command: &'a str,
            _timeout: Duration,
            _max_output_size: usize,
        ) -> HostCaptureFuture<'a, HostCommandOutput> {
            let stdout = command.to_owned();
            Box::pin(async move {
                Ok(HostCommandOutput {
                    stdout,
                    stderr: String::new(),
                    exit_code: Some(0),
                    truncated: false,
                })
            })
        }

        fn run_secret_command_capture_with_stdin<'a>(
            &'a self,
            _command: &'a str,
            _stdin: Zeroizing<Vec<u8>>,
            _timeout: Duration,
            _max_output_size: usize,
        ) -> HostCaptureFuture<'a, HostSecretCommandOutput> {
            Box::pin(async {
                Ok(HostSecretCommandOutput {
                    stdout: Zeroizing::new(Vec::new()),
                    stderr: Zeroizing::new(Vec::new()),
                    exit_code: Some(0),
                    truncated: false,
                })
            })
        }
    }

    let (entity, id) = fixture_entity_with_remote(cx, "Linux");
    entity.update(cx, |host, cx| {
        host.select_mux_user("bob", cx);
        host.host_tmux
            .user
            .sudo_passwords
            .insert("bob".into(), Zeroizing::new("bob-pw".into()));
        assert!(host.mux_sudo_spec_for(&id).is_some());

        let route_target: HostCaptureTarget = Arc::new(RouteCapture);
        let mut authorized = PendingHostCapture::new(Some(route_target.clone()), None).unwrap();
        authorized.authorized_route = true;
        let (wrapped, sudo_info) = host
            .wrap_mux_pending_capture(&id, authorized)
            .expect("authorized route must remain runnable");
        assert!(sudo_info.is_none());
        assert!(Arc::ptr_eq(&wrapped.target, &route_target));

        let sidebar = PendingHostCapture::new(Some(route_target.clone()), None).unwrap();
        let sidebar_kept_route = host
            .wrap_mux_pending_capture(&id, sidebar)
            .map(|(t, _)| Arc::ptr_eq(&t.target, &route_target))
            .unwrap_or(false);
        assert!(
            !sidebar_kept_route,
            "sidebar captures must not take the pre-authorized AI bypass"
        );
    });
}

#[gpui::test]
fn ai_snapshot_ignores_panel_tmux_snapshot_owned_by_sudo_user(cx: &mut gpui::TestAppContext) {
    let (entity, id) = fixture_entity_with_remote(cx, "Linux");
    entity.update(cx, |host, cx| {
        host.select_mux_user("root", cx);
        let root_request = HostTmuxSnapshotRequest {
            generation: 31,
            target_user: Some("root".into()),
            ..host_tmux_request(&id)
        };
        host.host_tmux.snapshot_running = Some(root_request.clone());
        host.host_tmux.snapshot_in_flight = true;
        host.finish_host_tmux_snapshot(
            HostTmuxSnapshotDelivery {
                request: root_request,
                result: Ok(SshCommandOutput {
                    stdout: "===TMUX===\nSESSION\t|\t$0\t|\troot-sess\t|\t1\t|\t0\t|\t1\t|\t1\n===TMUX_END===\n"
                        .into(),
                    stderr: String::new(),
                    exit_code: Some(0),
                    truncated: false,
                }),
                sudo_failure: None,
            },
            cx,
        );
        assert_eq!(host.host_tmux.snapshot_target_user.as_deref(), Some("root"));
        assert!(host.host_tmux.snapshot.is_some());
        assert_eq!(host.ai_snapshot(&id, "tmux"), serde_json::Value::Null);

        // Control: switching back to the login user drops the sudo snapshot and
        // a fresh login-user snapshot is shared with AI reads again.
        host.select_mux_user("alice", cx);
        assert!(host.host_tmux.snapshot_target_user.is_none());
        let login_request = HostTmuxSnapshotRequest {
            generation: 32,
            target_user: None,
            ..host_tmux_request(&id)
        };
        host.host_tmux.snapshot_running = Some(login_request.clone());
        host.host_tmux.snapshot_in_flight = true;
        host.finish_host_tmux_snapshot(
            HostTmuxSnapshotDelivery {
                request: login_request,
                result: Ok(SshCommandOutput {
                    stdout: "===TMUX===\nSESSION\t|\t$1\t|\tlogin-sess\t|\t1\t|\t0\t|\t1\t|\t1\n===TMUX_END===\n"
                        .into(),
                    stderr: String::new(),
                    exit_code: Some(0),
                    truncated: false,
                }),
                sudo_failure: None,
            },
            cx,
        );
        assert!(host.host_tmux.snapshot_target_user.is_none());
        let ai_value = host.ai_snapshot(&id, "tmux");
        assert_eq!(ai_value["sessions"][0]["name"], "login-sess");
        assert!(!ai_value.to_string().contains("root-sess"));
    });
}

#[gpui::test]
fn mux_sudo_submit_revalidates_saved_credential_eligibility(cx: &mut gpui::TestAppContext) {
    struct MutableBridge {
        eligible: std::sync::Mutex<Vec<MuxSudoCredentialChoice>>,
        calls: std::sync::Mutex<Vec<(String, String)>>,
    }

    impl HostToolsSudoCredentials for MutableBridge {
        fn saved_credentials(
            &self,
            _cx: &gpui::App,
            _connection_id: &str,
        ) -> Vec<MuxSudoCredentialChoice> {
            self.eligible.lock().unwrap().clone()
        }

        fn credential_password(
            &self,
            _cx: &gpui::App,
            scope_id: &str,
            credential_id: &str,
        ) -> Option<Zeroizing<String>> {
            self.calls
                .lock()
                .unwrap()
                .push((scope_id.to_owned(), credential_id.to_owned()));
            Some(Zeroizing::new("stored-secret-pw".to_owned()))
        }
    }

    let bridge = Arc::new(MutableBridge {
        eligible: std::sync::Mutex::new(Vec::new()),
        calls: std::sync::Mutex::new(Vec::new()),
    });
    let (entity, _id) = fixture_entity_with_remote(cx, "Linux");
    entity.update(cx, |host, cx| {
        bridge
            .eligible
            .lock()
            .unwrap()
            .push(MuxSudoCredentialChoice {
                scope_id: "scope-a".into(),
                credential_id: "cred-1".into(),
                label: "Saved sudo".into(),
                username_hint: Some("root".into()),
            });
        host.set_sudo_credentials_bridge(bridge.clone());
        host.select_mux_user("bob", cx);
        host.open_mux_sudo_dialog_inner("bob", None, cx);
        host.select_mux_sudo_credential(Some(0), cx);

        // Credential becomes ineligible (disabled or host pattern no longer
        // matches) after the dialog captured its choices.
        bridge.eligible.lock().unwrap().clear();
        host.submit_mux_sudo_password(cx);
        assert!(
            bridge.calls.lock().unwrap().is_empty(),
            "ineligible saved credential secret must never be fetched"
        );
        assert!(!host.host_tmux.user.sudo_passwords.contains_key("bob"));
        assert_eq!(
            host.ui.host_mux_sudo_dialog.as_ref().and_then(|d| d.error),
            Some(MuxSudoFailure::PasswordRequired)
        );

        // Control: once eligibility is restored, the selected credential is
        // fetched by its (scope_id, credential_id) pair.
        bridge
            .eligible
            .lock()
            .unwrap()
            .push(MuxSudoCredentialChoice {
                scope_id: "scope-a".into(),
                credential_id: "cred-1".into(),
                label: "Saved sudo".into(),
                username_hint: Some("root".into()),
            });
        host.submit_mux_sudo_password(cx);
        assert_eq!(
            bridge.calls.lock().unwrap().as_slice(),
            &[("scope-a".to_owned(), "cred-1".to_owned())]
        );
    });
}

#[gpui::test]
fn failed_mux_sudo_verify_worker_releases_only_current_dialog(cx: &mut gpui::TestAppContext) {
    let (entity, id) = fixture_entity_with_remote(cx, "Linux");
    entity.update(cx, |host, cx| {
        host.select_mux_user("bob", cx);
        host.open_mux_sudo_dialog_inner("bob", None, cx);
        if let Some(dialog) = host.ui.host_mux_sudo_dialog.as_mut() {
            dialog.submitting = true;
            dialog.password = Zeroizing::new("unverified-draft".into());
        }
        let epoch = host.host_tmux.user.epoch;
        let transport = host
            .page_command_handle()
            .and_then(|h| h.transport_identity());

        // `None` represents join.await returning Err (panic or cancellation).
        host.finish_mux_sudo_verify(&id, "bob", epoch, transport.clone(), None, cx);
        {
            let dialog = host.ui.host_mux_sudo_dialog.as_ref().unwrap();
            assert!(!dialog.submitting);
            assert!(dialog.error.is_some());
            assert!(dialog.password.is_empty());
        }

        // Stale failure for an older attempt must leave a newer submitting
        // dialog untouched.
        host.host_tmux.user.epoch = host.host_tmux.user.epoch.wrapping_add(1);
        if let Some(dialog) = host.ui.host_mux_sudo_dialog.as_mut() {
            dialog.submitting = true;
            dialog.error = None;
        }
        host.finish_mux_sudo_verify(&id, "bob", epoch, transport, None, cx);
        let dialog = host.ui.host_mux_sudo_dialog.as_ref().unwrap();
        assert!(dialog.submitting);
        assert_eq!(dialog.error, None);
    });
}
