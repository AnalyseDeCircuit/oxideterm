use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use gpui::{AppContext, TestAppContext};
use oxideterm_ssh::{
    HostKeyStatus, KeyboardInteractivePrompt, KeyboardInteractivePromptRequest,
    NativeSessionTreeConnectAction, NativeSessionTreeConnectPlan, NativeSessionTreeConnectStep,
    NodeId, SshConfig, SshPromptError,
};
use tokio::sync::oneshot;

use super::{ConnectionFlowEntity, ConnectionFlowEvent, NativeProxyConnectRun};
use crate::{
    HostKeyChallenge, NewConnectionField, NewConnectionForm, NewConnectionProxyHop,
    SavedConnectionPromptAction, SshConnectionIntent, SshConnectionWorkerResult,
};

fn unknown_host_key_challenge() -> HostKeyChallenge {
    HostKeyChallenge {
        presence: oxideterm_gpui_ui::motion::ExitPresence::visible(),
        config: SshConfig::default(),
        title: "Test".to_string(),
        status: HostKeyStatus::Unknown {
            fingerprint: "SHA256:test".to_string(),
            key_type: "ssh-ed25519".to_string(),
        },
        intent: SshConnectionIntent::Test,
        session_tree_challenge: false,
        checked_hop: None,
        host: "example.test".to_string(),
        port: 22,
    }
}

#[gpui::test]
fn discovery_jump_route_scopes_host_key_approvals_before_single_node_launch(
    cx: &mut TestAppContext,
) {
    use crate::preflight::{PreflightOutcome, RoutePreflight, VerifiedManualSshRoute};
    use crate::prompts::HostKeyApproval;
    let entity = cx.new(ConnectionFlowEntity::new);
    entity.update(cx, |entity, cx| {
        let i18n = Default::default();
        let mut config = SshConfig::password("app.example", 2222, "ops", "");
        config.proxy_chain = Some(vec![
            serde_json::from_value(serde_json::json!({
                "host": "app.example", "port": 2222, "username": "jump",
                "auth": {"type": "agent"}, "strict_host_key_checking": true
            }))
            .unwrap(),
        ]);
        let intent = SshConnectionIntent::Connect(Default::default());
        let ordinary = entity
            .plan_preflight(
                config.clone(),
                "target".into(),
                intent.clone(),
                false,
                &i18n,
                cx,
            )
            .unwrap();
        assert!(matches!(ordinary.route, RoutePreflight::Routed));

        config.discovery_origin = Some(oxideterm_discovery::DiscoveryOrigin::new(
            "source".into(),
            "alias".into(),
            uuid::Uuid::new_v4(),
        ));
        let plan = entity
            .plan_preflight(config, "target".into(), intent, false, &i18n, cx)
            .unwrap();
        assert!(matches!(plan.route, RoutePreflight::Direct));

        let key = |fingerprint: &str| HostKeyStatus::Unknown {
            fingerprint: fingerprint.into(),
            key_type: "ssh-ed25519".into(),
        };
        let hop_challenge = entity.resolve_preflight(
            plan.config,
            plan.title,
            plan.intent,
            "app.example".into(),
            2222,
            Some(0),
            key("SHA256:jump"),
            cx,
        );
        assert!(matches!(hop_challenge, PreflightOutcome::ConfirmHostKey));
        let Some(HostKeyApproval::Retry {
            config,
            title,
            intent,
        }) = entity.accept_host_key(false, &i18n, cx)
        else {
            panic!("expected to check the next endpoint");
        };
        let hop = &config.proxy_chain.as_ref().unwrap()[0];
        assert_eq!(
            hop.expected_host_key_fingerprint.as_deref(),
            Some("SHA256:jump")
        );
        assert_eq!(config.expected_host_key_fingerprint, None);

        let target_challenge = entity.resolve_preflight(
            config,
            title,
            intent,
            "app.example".into(),
            2222,
            None,
            key("SHA256:app"),
            cx,
        );
        assert!(matches!(target_challenge, PreflightOutcome::ConfirmHostKey));
        let Some(HostKeyApproval::Continue { config, .. }) =
            entity.accept_host_key(false, &i18n, cx)
        else {
            panic!("expected the verified route to be ready");
        };
        assert_eq!(
            config.expected_host_key_fingerprint.as_deref(),
            Some("SHA256:app")
        );
        assert!(matches!(
            entity.prepare_verified_manual_terminal(&config, cx),
            VerifiedManualSshRoute::Direct
        ));
    });
}

fn keyboard_interactive_request(flow_id: &str) -> KeyboardInteractivePromptRequest {
    KeyboardInteractivePromptRequest {
        flow_id: flow_id.to_string(),
        name: "Authentication".to_string(),
        instructions: String::new(),
        prompts: vec![KeyboardInteractivePrompt {
            prompt: "Password".to_string(),
            echo: false,
        }],
        chained: false,
    }
}

fn proxy_connect_run() -> NativeProxyConnectRun {
    NativeProxyConnectRun {
        parent_lease: None,
        generation: 0,
        plan: NativeSessionTreeConnectPlan {
            target_node_id: NodeId::new("target"),
            cleanup_node_id: Some(NodeId::new("target")),
            steps: vec![NativeSessionTreeConnectStep {
                node_id: NodeId::new("target"),
                host: "target.example.test".to_string(),
                port: 22,
                trust_host_key: None,
                expected_host_key_fingerprint: None,
                host_key_replacement: None,
                preflight_verified: false,
            }],
            current_index: 0,
        },
        title: "Target".to_string(),
        intent: SshConnectionIntent::Connect(Default::default()),
        save_after_open: None,
        upstream_proxy: None,
    }
}

#[gpui::test]
fn ssh_worker_delivery_and_release_lifecycle_are_entity_owned(cx: &mut TestAppContext) {
    let entity = cx.new(ConnectionFlowEntity::new);
    let worker_results_ready = Arc::new(AtomicBool::new(false));
    let event_flag = worker_results_ready.clone();
    let _subscription = entity.update(cx, |_, cx| {
        cx.subscribe(&entity, move |_, _, event: &ConnectionFlowEvent, _cx| {
            if *event == ConnectionFlowEvent::WorkerResultsReady {
                event_flag.store(true, Ordering::Release);
            }
        })
    });
    let sender = cx.read(|cx| entity.read(cx).ssh_worker_sender());
    let wake = sender.wake();

    sender
        .send(SshConnectionWorkerResult::Test { result: Ok(()) })
        .expect("SSH worker delivery");
    cx.run_until_parked();

    entity.update(cx, |entity, _cx| {
        assert!(matches!(
            entity.take_worker_results().front(),
            Some(SshConnectionWorkerResult::Test { result: Ok(()) })
        ));
    });
    assert!(worker_results_ready.load(Ordering::Acquire));

    drop(entity);
    cx.update(|_cx| {});
    assert!(wake.is_stopped());
}

#[gpui::test]
fn form_close_releases_drafts_and_moves_proxy_run_to_cleanup(cx: &mut TestAppContext) {
    let entity = cx.new(ConnectionFlowEntity::new);

    entity.update(cx, |entity, cx| {
        let mut form = NewConnectionForm::default();
        form.password = "secret".to_string();
        entity.form.replace_with_new_form(form);
        entity.form.editing_saved_connection_id = Some("saved-id".to_string());
        entity.form.saved_connection_prompt_action = Some(SavedConnectionPromptAction::Connect);
        assert!(
            entity
                .start_proxy_connect_run(proxy_connect_run(), cx)
                .is_ok()
        );
        assert!(entity.has_active_proxy_connect_run());

        assert!(entity.begin_connection_form_exit(Duration::ZERO, cx));
        assert!(!entity.has_active_proxy_connect_run());
        assert!(entity.form.form.is_none());
        assert!(entity.form.editing_saved_connection_id.is_none());
        assert!(entity.form.saved_connection_prompt_action.is_none());
        let cancelled = entity.take_cancelled_proxy_connect_runs();
        assert_eq!(cancelled.len(), 1);
        assert_eq!(cancelled[0].generation, 1);
    });
}

#[gpui::test]
fn superseded_preflight_cannot_change_a_retry_or_open_a_host_key_prompt(cx: &mut TestAppContext) {
    use crate::views::ConnectionsWindowRequest as Request;

    let flow = cx.new(ConnectionFlowEntity::new);
    flow.update(cx, |flow, cx| {
        flow.replace_form(NewConnectionForm::default(), cx);
        let i18n = Default::default();
        let mut start = || {
            let mut intent = SshConnectionIntent::Connect(Default::default());
            flow.begin_terminal_preflight(&mut intent, &SshConfig::default(), "draft", &i18n, None)
                .unwrap();
            intent
        };
        let old = start();
        let retry = start();
        let draft = flow.form.draft_generation;
        flow.set_form_feedback(Some(true), Some("retry".into()), cx);
        let result = |intent, status| SshConnectionWorkerResult::Preflight {
            config: SshConfig::default(),
            upstream_proxy: None,
            title: "draft".into(),
            intent,
            host: "example.test".into(),
            port: 22,
            checked_hop: None,
            status,
        };
        for status in [
            HostKeyStatus::Verified,
            unknown_host_key_challenge().status,
            HostKeyStatus::Error { message: "late failure".into() },
        ] {
            assert!(matches!(
                flow.apply_ssh_worker_result(result(old.clone(), status), &i18n, cx),
                Some(Request::RetirePreflight(id)) if Some(id.as_str()) == old.preflight_attempt_id()
            ));
        }
        assert!(!flow.has_host_key_challenge());
        assert!(flow.form.form.as_ref().unwrap().pending);
        assert!(matches!(
            flow.apply_ssh_worker_result(result(retry.clone(), HostKeyStatus::Verified), &i18n, cx),
            Some(Request::VerifiedSsh { intent, .. }) if intent == retry
        ));

        // A completed SFTP transport for the previous editor must not adopt
        // a tab or consume a different form's credentials.
        let mut replacement = NewConnectionForm::default();
        replacement.host = "next.example".into();
        flow.replace_form(replacement, cx);
        let registry = oxideterm_ssh::SshConnectionRegistry::default();
        let consumer = oxideterm_ssh::ConnectionConsumer::Sftp("stale".into());
        let stale = registry.acquire_dedicated(SshConfig::default(), consumer.clone());
        let id = stale.connection_id().to_owned();
        let delivery = flow.apply_ssh_worker_result(
            SshConnectionWorkerResult::StandaloneSftpConnected {
                owner: Arc::new(Some(draft)),
                registry: registry.clone(),
                endpoint_id: "old".into(),
                saved_profile_id: None,
                title: "Old".into(),
                initial_remote_path: None,
                consumer,
                result: Ok(stale),
            },
            &i18n,
            cx,
        );
        assert!(delivery.is_none());
        assert_eq!(flow.form.form.as_ref().unwrap().host, "next.example");
        assert!(
            registry.get(&id).is_none(),
            "stale SFTP consumer retained its dedicated connection"
        );
    });
}

#[gpui::test]
fn proxy_run_transitions_and_host_key_state_stay_inside_entity(cx: &mut TestAppContext) {
    let entity = cx.new(ConnectionFlowEntity::new);
    let target_node_id = NodeId::new("target");

    entity.update(cx, |entity, cx| {
        let router = oxideterm_ssh::NodeRouter::new(oxideterm_ssh::SshConnectionRegistry::default());
        let config = SshConfig {
            host: "target.example.test".into(),
            port: 22,
            ..Default::default()
        };
        router.upsert_node(target_node_id.clone(), config.clone());
        let mut intent = SshConnectionIntent::ConnectSaved {
            preflight_attempt_id: None,
            origin: Default::default(),
            id: "saved-target".into(),
            auth_save_target: None,
            open_sftp_on_connect: false,
        };
        let initial = entity
            .begin_terminal_preflight(
                &mut intent,
                &config,
                "Target",
                &Default::default(),
                None,
            )
            .unwrap();
        entity.claim_terminal_preflight(&mut intent).unwrap();
        assert!(entity.stage_existing_proxy_chain(
            &router, target_node_id.clone(), "Target".into(), intent, &mut None,
            false, |_| false,
            |id| router.node_metadata(id).map(|node| {
                oxideterm_ssh::NativeSessionTreeConnectEndpoint::new(node.host, node.port)
            }), cx,
        ).unwrap());
        assert!(matches!(
            entity.proxy_connect_next_action(),
            Some(NativeSessionTreeConnectAction::Preflight { step })
                if step.node_id == target_node_id && step.host == "target.example.test" && step.port == 22
        ));
        let (_, attempt) = entity.active_proxy_step().unwrap();
        assert_eq!(attempt, initial.attempt_id);

        let context = entity
            .take_proxy_connect_preflight_context(cx)
            .expect("preflight context");
        assert!(!entity.join_saved_proxy_open("other", &target_node_id, true));
        assert!(!entity.join_saved_proxy_open("saved-target", &NodeId::new("other"), true));
        assert!(entity.join_saved_proxy_open("saved-target", &target_node_id, true));
        assert_eq!(context.generation, 1);
        assert_eq!(context.step_index, 0);
        assert!(entity.restore_proxy_connect_preflight_context(context, cx));

        let replacement = oxideterm_ssh::HostKeyReplacement {
            host: "target.example.test".to_string(),
            port: 22,
            key_type: "ssh-ed25519".to_string(),
            previous_fingerprint: "SHA256:old".to_string(),
            fingerprint: "SHA256:test".to_string(),
        };
        assert!(entity.open_active_proxy_host_key_challenge(
            HostKeyStatus::Changed {
                expected_fingerprint: "SHA256:old".to_string(),
                actual_fingerprint: "SHA256:test".to_string(),
                key_type: "ssh-ed25519".to_string(),
            },
            cx,
        ));
        assert_eq!(
            entity.host_key_preflight_attempt_id().as_ref(),
            Some(&attempt)
        );
        let challenge = entity
            .take_host_key_challenge(cx)
            .expect("proxy host-key challenge");
        assert!(challenge.session_tree_challenge);

        entity
            .accept_active_proxy_connect_host_key(
                true,
                "SHA256:test".to_string(),
                Some(replacement.clone()),
                cx,
            )
            .expect("accepted host key");
        assert!(matches!(
            entity.proxy_connect_next_action(),
            Some(NativeSessionTreeConnectAction::Connect { step })
                if step.host_key_replacement == Some(replacement)
                    && step.expected_host_key_fingerprint.as_deref() == Some("SHA256:test")
        ));
        assert_eq!(entity.active_proxy_step().unwrap().1, attempt);
        assert!(entity.advance_active_proxy_connect_after_node_connected(&target_node_id, cx));
        assert!(matches!(
            entity.proxy_connect_next_action(),
            Some(NativeSessionTreeConnectAction::Complete { .. })
        ));
        assert!(entity.active_proxy_step().is_none());
        assert!(matches!(
            entity.take_active_proxy_connect_run(cx).unwrap().intent,
            SshConnectionIntent::ConnectSaved {
                open_sftp_on_connect: true,
                ..
            }
        ));
        assert!(
            entity
                .start_proxy_connect_run(proxy_connect_run(), cx)
                .is_ok()
        );
        let (retry, retry_attempt) = entity.active_proxy_step().unwrap();
        assert_eq!(retry.node_id, target_node_id);
        assert_ne!(
            retry_attempt, attempt,
            "a dismissed hop must not hide a later retry"
        );
    });
}

#[gpui::test]
fn host_key_state_and_exit_lifecycle_are_entity_owned(cx: &mut TestAppContext) {
    let entity = cx.new(ConnectionFlowEntity::new);

    entity.update(cx, |entity, cx| {
        entity.open_host_key_challenge(unknown_host_key_challenge(), cx);
        let snapshot = entity
            .host_key_dialog_snapshot()
            .expect("host-key render snapshot");
        assert!(snapshot.visible);
        assert_eq!(snapshot.host, "example.test");
        let challenge = entity
            .take_host_key_challenge(cx)
            .expect("owned host-key challenge");
        assert!(!entity.has_host_key_challenge());
        entity.open_host_key_challenge(challenge, cx);
        assert!(entity.has_host_key_challenge());
        assert!(entity.begin_host_key_challenge_exit(Duration::ZERO, cx));
        assert!(!entity.has_host_key_challenge());
    });
}

#[gpui::test]
fn keyboard_interactive_responses_move_once_to_the_prompt_waiter(cx: &mut TestAppContext) {
    use std::{cell::Cell, rc::Rc};

    let entity = cx.new(ConnectionFlowEntity::new);
    let (response_tx, mut response_rx) = oneshot::channel();

    entity.update(cx, |entity, cx| {
        assert!(entity.open_keyboard_interactive_challenge(
            keyboard_interactive_request("flow-a"),
            response_tx,
            cx,
        ));
    });

    let form_notified = Rc::new(Cell::new(false));
    let auth_notified = Rc::new(Cell::new(false));
    let (_form_observation, _auth_subscription) = cx.update(|cx| {
        let observed_form = form_notified.clone();
        let observed_auth = auth_notified.clone();
        (
            cx.observe(&entity, move |_, _| observed_form.set(true)),
            cx.subscribe(&entity, move |_, _: &super::AuthenticationChanged, _| {
                observed_auth.set(true);
            }),
        )
    });
    entity.update(cx, |entity, cx| {
        assert!(entity.replace_keyboard_interactive_response(0, None, "secret", cx));
    });
    assert!(
        auth_notified.get(),
        "prompt text must repaint the auth surface"
    );
    assert!(
        !form_notified.get(),
        "typing must not notify form observers"
    );

    entity.update(cx, |entity, cx| {
        assert!(matches!(
            entity.submit_keyboard_interactive_challenge(cx),
            super::KeyboardInteractiveSubmitResult::Submitted
        ));
        assert!(!entity.has_keyboard_interactive_challenge());
    });

    let responses = response_rx
        .try_recv()
        .expect("prompt response delivery")
        .expect("submitted responses");
    assert_eq!(responses.as_slice(), ["secret"]);
}

#[gpui::test]
fn security_key_touch_wait_cannot_submit_and_releases_the_dialog_with_its_waiter(
    cx: &mut TestAppContext,
) {
    let entity = cx.new(ConnectionFlowEntity::new);
    let (response_tx, response_rx) = oneshot::channel();
    entity.update(cx, |entity, cx| {
        let mut request = keyboard_interactive_request("fido-touch");
        request.prompts.clear();
        assert!(entity.open_keyboard_interactive_challenge(request, response_tx, cx));
        entity.wait_for_security_key_touch("fido-touch", cx);
        assert!(matches!(
            entity.handle_keyboard_interactive_key("enter", false, false, cx),
            super::KeyboardInteractiveKeyAction::Handled
        ));
        assert!(matches!(
            entity.submit_keyboard_interactive_challenge(cx),
            super::KeyboardInteractiveSubmitResult::Blocked
        ));
        assert!(entity.has_keyboard_interactive_challenge());
    });
    drop(response_rx);
    entity.update(cx, |entity, cx| {
        entity.clear_inactive_keyboard_interactive_challenge(cx);
        assert!(!entity.has_keyboard_interactive_challenge());
    });
}

#[gpui::test]
fn password_prompt_requires_opt_in_before_transferring_save_consent(cx: &mut TestAppContext) {
    for remember in [false, true] {
        let entity = cx.new(ConnectionFlowEntity::new);
        let (response_tx, mut response_rx) = oneshot::channel();
        entity.update(cx, |entity, cx| {
            entity.open_keyboard_interactive_challenge(
                keyboard_interactive_request("password"),
                crate::prompts::NativeSshPromptSender::Password {
                    response_tx,
                    on_authenticated: Some(Box::new(|_| {})),
                },
                cx,
            );
            assert!(
                !entity
                    .keyboard_interactive_challenge()
                    .unwrap()
                    .remember_password
            );
            if remember {
                entity.toggle_prompt_password_remember(cx);
            }
            entity.replace_keyboard_interactive_response(0, None, "entered-password", cx);
            entity.submit_keyboard_interactive_challenge(cx);
        });
        let response = response_rx.try_recv().unwrap().unwrap();
        assert_eq!(response.password.as_str(), "entered-password");
        assert_eq!(response.on_authenticated.is_some(), remember);
    }
}

#[gpui::test]
fn keyboard_interactive_challenge_handles_competition_abandonment_expiry_and_cancel(
    cx: &mut TestAppContext,
) {
    let entity = cx.new(ConnectionFlowEntity::new);

    // A competing challenge is rejected without replacing the current owner.
    let (first_tx, first_rx) = oneshot::channel();
    let (competing_tx, mut competing_rx) = oneshot::channel();
    entity.update(cx, |entity, cx| {
        assert!(entity.open_keyboard_interactive_challenge(
            keyboard_interactive_request("flow-a"),
            first_tx,
            cx,
        ));
        assert!(!entity.open_keyboard_interactive_challenge(
            keyboard_interactive_request("flow-b"),
            competing_tx,
            cx,
        ));
        assert!(entity.has_keyboard_interactive_challenge());
    });
    assert!(matches!(
        competing_rx.try_recv(),
        Ok(Err(SshPromptError::Cancelled))
    ));

    // Dropping the transport waiter abandons the previous challenge so the next prompt can open.
    drop(first_rx);
    let (next_tx, mut next_rx) = oneshot::channel();
    entity.update(cx, |entity, cx| {
        assert!(entity.open_keyboard_interactive_challenge(
            keyboard_interactive_request("next-flow"),
            next_tx,
            cx,
        ));
        assert!(entity.replace_keyboard_interactive_response(0, None, "123456", cx));
        assert!(matches!(
            entity.submit_keyboard_interactive_challenge(cx),
            super::KeyboardInteractiveSubmitResult::Submitted
        ));
    });
    assert_eq!(next_rx.try_recv().unwrap().unwrap().as_slice(), ["123456"]);

    // An expired prompt times out its waiter and releases input focus.
    let (expired_tx, mut expired_rx) = oneshot::channel();
    entity.update(cx, |entity, cx| {
        assert!(entity.open_keyboard_interactive_challenge(
            keyboard_interactive_request("expired-flow"),
            expired_tx,
            cx,
        ));
        assert!(entity.replace_keyboard_interactive_response(0, None, "123456", cx));
        entity
            .keyboard_interactive_challenge
            .as_mut()
            .unwrap()
            .expires_at = std::time::Instant::now();
        entity.clear_inactive_keyboard_interactive_challenge(cx);
        assert!(!entity.has_keyboard_interactive_challenge());
        assert!(entity.focused_keyboard_interactive_prompt().is_none());
    });
    assert!(matches!(
        expired_rx.try_recv(),
        Ok(Err(SshPromptError::Timeout))
    ));

    // Explicit cancellation rejects the waiter and drops drafted answers.
    let (cancel_tx, mut cancel_rx) = oneshot::channel();
    entity.update(cx, |entity, cx| {
        assert!(entity.open_keyboard_interactive_challenge(
            keyboard_interactive_request("cancel-flow"),
            cancel_tx,
            cx,
        ));
        assert!(entity.replace_keyboard_interactive_response(0, None, "secret", cx));
        assert!(entity.cancel_keyboard_interactive_challenge(Duration::ZERO, cx));
        assert!(!entity.has_keyboard_interactive_challenge());
    });
    assert!(matches!(
        cancel_rx.try_recv(),
        Ok(Err(SshPromptError::Cancelled))
    ));
}

#[gpui::test]
fn closing_form_cancels_entity_owned_picker_task(cx: &mut TestAppContext) {
    let entity = cx.new(ConnectionFlowEntity::new);
    let (_path_tx, path_rx) = oneshot::channel::<Result<Option<String>, String>>();

    entity.update(cx, |entity, cx| {
        entity
            .form
            .replace_with_new_form(NewConnectionForm::default());
        assert!(entity.start_path_picker(
            NewConnectionField::KeyPath,
            async move { path_rx.await.unwrap_or(Ok(None)) },
            cx,
        ));
        assert!(entity.path_picker_task.is_some());

        assert!(entity.begin_connection_form_exit(Duration::ZERO, cx));
        assert!(entity.path_picker_task.is_none());
        assert!(entity.form.form.is_none());
    });
}

#[gpui::test]
fn path_picker_surfaces_errors_and_applies_secondary_sftp_key(cx: &mut TestAppContext) {
    let entity = cx.new(ConnectionFlowEntity::new);

    entity.update(cx, |entity, cx| {
        entity
            .form
            .replace_with_new_form(NewConnectionForm::default());
        assert!(entity.start_path_picker(
            NewConnectionField::KeyPath,
            async { Err("No compatible file picker is available.".to_string()) },
            cx,
        ));
    });
    cx.run_until_parked();

    entity.update(cx, |entity, cx| {
        assert!(entity.path_picker_task.is_none());
        let form = entity.form.form.as_ref().expect("open form");
        assert_eq!(
            form.error.as_deref(),
            Some("No compatible file picker is available.")
        );
        assert!(entity.start_path_picker(
            NewConnectionField::StandaloneSftpSecondaryKeyPath,
            async { Ok(Some("/home/alice/.ssh/id_ed25519".to_string())) },
            cx,
        ));
    });
    cx.run_until_parked();

    entity.read_with(cx, |entity, _| {
        let form = entity.form.form.as_ref().expect("open form");
        assert_eq!(
            form.standalone_sftp_secondary.key_path,
            "/home/alice/.ssh/id_ed25519"
        );
        assert_eq!(form.error, None);
    });
}

#[gpui::test]
fn shared_login_jump_edit_retains_added_hop_on_cancel_and_unbinds_on_retarget(
    cx: &mut TestAppContext,
) {
    use crate::form_state::insert_text_into_current_connection_field;
    let entity = cx.new(ConnectionFlowEntity::new);
    entity.update(cx, |entity, cx| {
        let mut form = NewConnectionForm::default();
        let mut hop = NewConnectionProxyHop::new();
        hop.username = "alice".into();
        hop.select_login_credential(Some("gateway-login".into()));
        form.jump_server_form = Some(hop);
        form.focused_field = NewConnectionField::JumpHost;
        insert_text_into_current_connection_field(&mut form, "jump.example.test");
        entity.form.replace_with_new_form(form);
        assert!(entity.begin_jump_server_form_exit(true, Duration::ZERO, cx));

        let form = entity.form.form.as_mut().unwrap();
        form.focused_field = NewConnectionField::Name;
        insert_text_into_current_connection_field(form, "Application");
        let hop = &form.proxy_hops[0];
        assert_eq!(
            (hop.host.as_str(), hop.shared_credential_id.as_deref()),
            ("jump.example.test", Some("gateway-login"))
        );

        for replacement in [Some("other.example.test"), None] {
            let form = entity.form.form.as_mut().unwrap();
            form.jump_server_form = Some(form.proxy_hops.remove(0));
            form.jump_server_edit_index = Some(0);
            entity.form.jump_server_presence.reopen();
            if let Some(host) = replacement {
                form.focused_field = NewConnectionField::JumpHost;
                form.selected_field = Some(form.focused_field);
                insert_text_into_current_connection_field(form, host);
            }
            assert!(entity.begin_jump_server_form_exit(replacement.is_some(), Duration::ZERO, cx));
            let form = entity.form.form.as_ref().unwrap();
            let [hop] = form.proxy_hops.as_slice() else {
                panic!("the edited hop should remain in the route");
            };
            assert!(form.jump_server_form.is_none());
            assert_eq!(
                (hop.host.as_str(), hop.shared_credential_id.as_deref()),
                ("other.example.test", None)
            );
        }
    });
}
