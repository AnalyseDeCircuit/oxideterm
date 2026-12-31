// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use gpui::{AppContext, Entity, TestAppContext};
use oxideterm_ssh::NodeEventEmitter;
use oxideterm_ssh::{ConnectionPoolConfig, NodeRuntimeStore};
use std::sync::atomic::{AtomicBool, Ordering};

#[test]
fn remote_shell_gate_installs_only_when_requested_or_enabled_and_missing() {
    use oxideterm_terminal::RemoteShellIntegrationState;

    for mode in [
        RemoteShellIntegrationMode::Ask,
        RemoteShellIntegrationMode::Enabled,
        RemoteShellIntegrationMode::Disabled,
    ] {
        for force in [false, true] {
            assert!(!should_install_remote_shell_integration(
                force,
                mode,
                RemoteShellIntegrationState::NewerVersion
            ));
        }
    }

    assert!(should_install_remote_shell_integration(
        true,
        RemoteShellIntegrationMode::Ask,
        RemoteShellIntegrationState::Installed,
    ));
    assert!(should_install_remote_shell_integration(
        false,
        RemoteShellIntegrationMode::Enabled,
        RemoteShellIntegrationState::NotInstalled,
    ));
    assert!(!should_install_remote_shell_integration(
        false,
        RemoteShellIntegrationMode::Enabled,
        RemoteShellIntegrationState::Installed,
    ));
    assert!(!should_install_remote_shell_integration(
        false,
        RemoteShellIntegrationMode::Ask,
        RemoteShellIntegrationState::NotInstalled,
    ));
    assert!(!should_install_remote_shell_integration(
        false,
        RemoteShellIntegrationMode::Disabled,
        RemoteShellIntegrationState::NotInstalled,
    ));
}

fn test_task_runtime() -> Arc<tokio::runtime::Runtime> {
    Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("test runtime"),
    )
}

fn test_runtime_entity(cx: &mut TestAppContext) -> Entity<WorkspaceRuntimeEntity> {
    let ssh_registry = SshConnectionRegistry::new(ConnectionPoolConfig::default());
    let node_router = NodeRouter::new(ssh_registry.clone());
    let task_runtime = test_task_runtime();
    cx.new(|cx| {
        WorkspaceRuntimeEntity::new(
            ssh_registry,
            node_router,
            task_runtime,
            true,
            ReconnectTiming::default(),
            3,
            cx,
        )
    })
}

fn unavailable_managed_key_resolver() -> ManagedKeyResolver {
    Arc::new(|_| {
        Err(oxideterm_ssh::SshTransportError::AuthenticationFailed(
            "managed key unavailable in test".to_string(),
        ))
    })
}

#[gpui::test]
fn terminal_sessions_on_one_node_unregister_independently(cx: &mut TestAppContext) {
    let entity = test_runtime_entity(cx);
    let node_id = NodeId::new("node-a");
    let first_session = TerminalSessionId(1);
    let second_session = TerminalSessionId(2);

    entity.update(cx, |entity, _cx| {
        assert!(entity.register_ssh_terminal_session(first_session, node_id.clone()));
        assert!(entity.register_ssh_terminal_session(second_session, node_id.clone()));
        assert_eq!(
            entity.unregister_ssh_terminal_session(first_session),
            Some(node_id.clone())
        );
        assert_eq!(entity.ssh_terminal_node_id(first_session), None);
        assert_eq!(
            entity.ssh_terminal_node_id(second_session),
            Some(node_id.clone())
        );
        assert_eq!(
            entity.unregister_ssh_terminal_session(second_session),
            Some(node_id)
        );
    });
}

fn take_trace_effects(
    entity: &mut WorkspaceRuntimeEntity,
    cx: &mut Context<WorkspaceRuntimeEntity>,
) -> Vec<ConnectionTraceEvent> {
    entity
        .take_runtime_effects(cx)
        .into_iter()
        .filter_map(|effect| match effect {
            WorkspaceRuntimeEffect::ConnectionTrace(event) => Some(event),
            _ => None,
        })
        .collect()
}

fn take_reconnect_effects(
    entity: &mut WorkspaceRuntimeEntity,
    cx: &mut Context<WorkspaceRuntimeEntity>,
) -> Vec<ReconnectRuntimeEffect> {
    entity
        .take_runtime_effects(cx)
        .into_iter()
        .filter_map(|effect| match effect {
            WorkspaceRuntimeEffect::Reconnect(effect) => Some(effect),
            _ => None,
        })
        .collect()
}

fn register_test_node_transport_attempt(
    entity: &mut WorkspaceRuntimeEntity,
    node_id: &NodeId,
    connection_id: &str,
) -> NodeTransportAttemptId {
    let attempt_id = entity.next_node_transport_attempt_id();
    // A pending task models authentication work that remains cancellable.
    let task = entity.task_runtime.spawn(std::future::pending::<()>());
    entity.node_transport_attempts.insert(
        node_id.clone(),
        NodeTransportAttempt {
            auth_receipt: None,
            progress: None,
            observer_cleanup: None,
            discovery_restore: None,
            interactive_proxy_step: false,
            id: attempt_id,
            connection_id: connection_id.to_string(),
            abort_handle: task.abort_handle(),
        },
    );
    attempt_id
}

#[gpui::test]
fn connected_node_defers_detection_for_a_pending_terminal_or_interactive_proxy(
    cx: &mut TestAppContext,
) {
    let entity = test_runtime_entity(cx);
    entity.update(cx, |runtime, cx| {
        runtime
            .ssh_registry
            .set_task_runtime(runtime.task_runtime.handle().clone());
        for (host, terminal, proxy) in [
            ("tools.test", false, false),
            ("terminal.test", true, false),
            ("proxy.test", false, true),
        ] {
            let node = NodeId::new(host);
            let config = SshConfig::password(host, 22, "fixture", "");
            runtime
                .node_router
                .upsert_node(node.clone(), config.clone());
            if terminal {
                runtime.queue_ssh_terminal_open(
                    PendingSshTerminalOpen {
                        origin: TerminalLaunchOrigin::Other,
                        node_id: node.clone(),
                        title: host.into(),
                        reconnect_session_id: None,
                        post_connect_command: None,
                        mark_used_connection_id: None,
                        save_after_open: None,
                        cleanup_node_id: None,
                        open_sftp_on_connect: false,
                    },
                    cx,
                );
            }
            let handle = runtime
                .ssh_registry
                .acquire(config, ConnectionConsumer::NodeRouter(node.0.clone()));
            let id = handle.connection_id();
            let attempt_id = register_test_node_transport_attempt(runtime, &node, id);
            let receipt = AuthReceipt::default();
            runtime.node_transport_attempts.get_mut(&node).unwrap().auth_receipt =
                Some(receipt.clone());
            let handler = NativeSshPromptHandler::new(runtime.ssh_worker_tx.clone())
                .for_node(node.clone())
                .with_auth_receipt(Some(receipt.clone()));
            oxideterm_ssh::SshPromptHandler::authentication_completed(&handler, true);
            assert_eq!(runtime.node_router.connection_id_for_node(&node), None);
            if proxy {
                runtime.mark_interactive_proxy_step(&node);
            }
            handle.set_physical(Arc::new(()));
            runtime.ssh_registry.mark_state(id, ConnectionState::Active);
            let effect = runtime.reduce_reconnect_worker_result(
                ReconnectWorkerResult::NodeConnected {
                    node_id: node,
                    connection_id: id.into(),
                    attempt_id,
                    job_id: None,
                },
                cx,
            );
            assert!(matches!(
                effect,
                Some(ReconnectRuntimeEffect::NodeConnected {
                    auth_receipt: Some(ref accepted), ref connection, ..
                }) if accepted.same_attempt(&receipt) && accepted.confirmed() && connection.connection_id() == id
            ));
            // The current-thread runtime has not polled the background job yet.
            if terminal || proxy {
                assert!(!handle.remote_env_detection_running(), "{host}");
                runtime.ssh_registry.mark_visible_terminal_ready(id);
            }
            assert!(handle.remote_env_detection_running(), "{host}");
        }
    });
}

#[gpui::test]
fn discovery_reconnect_binds_only_the_authorized_replacement_to_the_original_node(
    cx: &mut TestAppContext,
) {
    let entity = test_runtime_entity(cx);
    entity.update(cx, |runtime, cx| {
        for (case, identity, remove) in [
            ("same", Some("operator"), false),
            ("other", Some("readonly"), false),
            ("unknown", None, false),
            ("removed", Some("operator"), true),
        ] {
            let node = NodeId::new(case);
            let epoch = uuid::Uuid::new_v4();
            let origin = |identity: Option<&str>| {
                oxideterm_discovery::DiscoveryOrigin::new("source".into(), "asset".into(), epoch)
                    .with_session_identity(identity.map(str::to_owned))
            };
            let old = origin(Some("operator"));
            runtime.node_router.upsert_node(node.clone(), SshConfig {
                discovery_origin: Some(old.clone()), ..Default::default()
            });
            let owner = Arc::new(());
            let validity = runtime.begin_discovery_reconnect(&node, &owner).unwrap();
            assert!(runtime.begin_discovery_reconnect(&node, &Arc::new(())).is_none());
            let mut next = origin(identity).with_instance(format!("new-{case}"), validity.clone(), Arc::new(()));
            next.reconnect_from = Some((node.0.clone(), old.instance_id.clone()));
            let config = SshConfig {
                host: "resolved.example".into(), discovery_origin: Some(next.clone()), ..Default::default()
            };
            let handle = runtime.ssh_registry.acquire(config, ConnectionConsumer::NodeRouter(node.0.clone()));
            let connection = handle.connection_id();
            let attempt = register_test_node_transport_attempt(runtime, &node, connection);
            let panes = vec![ReconnectNodeTerminalSnapshot {
                node_id: node.0.clone(), old_terminal_session_ids: vec!["31".into(), "42".into()],
            }];
            runtime.node_transport_attempts.get_mut(&node).unwrap().discovery_restore = Some(
                ReconnectSnapshot { terminal_sessions_by_node: panes, ..Default::default() }
            );
            next.connected();
            handle.set_physical(Arc::new(()));
            runtime.ssh_registry.mark_state(connection, ConnectionState::Active);
            if remove {
                runtime.remove_node_runtime_subtree(&node, cx);
                assert!(validity.is_cancelled());
            }
            let effect = runtime.reduce_reconnect_worker_result(ReconnectWorkerResult::NodeConnected {
                node_id: node.clone(), connection_id: connection.into(), attempt_id: attempt, job_id: None,
            }, cx);
            if remove {
                assert!(effect.is_none());
                assert!(!runtime.node_router.contains_node(&node));
            } else if case == "same" {
                assert!(matches!(effect, Some(ReconnectRuntimeEffect::NodeConnected { ref node_id, reconnecting: true, .. }) if node_id == &node));
                assert_eq!(runtime.node_router.connection_id_for_node(&node).as_deref(), Some(connection));
                assert_eq!(runtime.reconnect_terminal_session_ids(&node), ["31", "42"]);
                assert_eq!(runtime.node_router.runtime_store().discovery_origin(&node), Some(next));
            } else {
                assert!(matches!(effect, Some(ReconnectRuntimeEffect::NodeConnectFailed { .. })));
                assert_eq!(runtime.node_router.connection_id_for_node(&node), None);
                assert_eq!(runtime.node_router.runtime_store().discovery_origin(&node), Some(old));
            }
        }
    });
}

#[gpui::test]
fn discovery_revocation_discards_only_its_queued_reconnect(cx: &mut TestAppContext) {
    let entity = test_runtime_entity(cx);
    entity.update(cx, |entity, cx| {
        let epoch = uuid::Uuid::new_v4();
        let mut queue_reconnect = |instance_id: &str| {
            let node = NodeId::new(instance_id);
            let origin = oxideterm_discovery::DiscoveryOrigin::new(
                "source".into(),
                "same-target".into(),
                epoch,
            )
            .with_instance(instance_id.into(), Default::default(), Arc::new(()));
            let config = SshConfig {
                host: "same.example.test".into(),
                discovery_origin: Some(origin.clone()),
                ..SshConfig::default()
            };
            entity.node_router.upsert_node(node.clone(), config.clone());
            let handle = entity
                .ssh_registry
                .acquire(config, ConnectionConsumer::NodeRouter(node.0.clone()));
            origin.connected();
            handle.set_physical(Arc::new(()));
            let connection_id = handle.connection_id().to_owned();
            entity
                .ssh_registry
                .mark_state(&connection_id, ConnectionState::Active);
            let job =
                entity.start_reconnect_job(&node, node.0.clone(), ReconnectSnapshot::default());
            let attempt_id = register_test_node_transport_attempt(entity, &node, &connection_id);
            entity
                .reconnect_worker_sender()
                .send(ReconnectWorkerResult::NodeConnected {
                    node_id: node.clone(),
                    connection_id: connection_id.clone(),
                    attempt_id,
                    job_id: Some(job.job_id),
                })
                .unwrap();
            (node, connection_id, origin)
        };
        let (revoked, old_connection, old_origin) = queue_reconnect("first-instance");
        let (sibling, sibling_connection, _) = queue_reconnect("second-instance");

        old_origin.invalidation().cancel();
        entity.drain_worker_results(cx);
        entity.cancel_discovery_reconnect(&old_origin.instance_id, cx);

        let effects = take_reconnect_effects(entity, cx);
        assert!(matches!(
            effects.as_slice(),
            [ReconnectRuntimeEffect::NodeConnected { node_id, reconnecting: true, .. }]
                if node_id == &sibling
        ));
        assert_eq!(
            entity
                .node_router
                .node_state(&revoked)
                .unwrap()
                .state
                .readiness,
            NodeReadiness::Disconnected
        );
        assert!(!entity.has_active_reconnect_job(&revoked));
        assert!(entity.ssh_registry.get(&old_connection).is_none());
        assert_eq!(
            entity.node_router.connection_id_for_node(&sibling),
            Some(sibling_connection)
        );
    });
}

#[gpui::test]
fn reconnect_worker_results_and_release_lifecycle_are_entity_owned(cx: &mut TestAppContext) {
    let entity = test_runtime_entity(cx);
    let job_id = entity.update(cx, |entity, _cx| {
        entity
            .start_reconnect_job(
                &NodeId::new("node-a"),
                "Node A".to_string(),
                ReconnectSnapshot::default(),
            )
            .job_id
    });
    let (reconnect_tx, wake) = cx.read(|cx| {
        let entity = entity.read(cx);
        (
            entity.reconnect_worker_sender(),
            entity.reconnect_worker_tx.wake(),
        )
    });
    reconnect_tx
        .send(ReconnectWorkerResult::GraceExpired {
            node_id: NodeId::new("node-a"),
            connection_id: "connection-a".to_string(),
            detail: "test timeout".to_string(),
            job_id,
        })
        .expect("reconnect worker delivery");

    cx.run_until_parked();

    entity.update(cx, |entity, cx| {
        let reconnect_results = take_reconnect_effects(entity, cx);
        assert!(matches!(
            reconnect_results.first(),
            Some(ReconnectRuntimeEffect::GraceExpired { .. })
        ));
    });

    drop(entity);
    cx.update(|_cx| {});
    assert!(wake.is_stopped());
}

#[gpui::test]
fn runtime_effect_delivery_is_exact_once_across_a_bounded_backlog(cx: &mut TestAppContext) {
    let entity = test_runtime_entity(cx);
    let ready_events = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let ready_event_count = Arc::clone(&ready_events);
    let _subscription = entity.update(cx, |_, cx| {
        cx.subscribe(&entity, move |_, _, event: &WorkspaceRuntimeEvent, _cx| {
            if *event == WorkspaceRuntimeEvent::EffectsReady {
                ready_event_count.fetch_add(1, Ordering::AcqRel);
            }
        })
    });

    entity.update(cx, |entity, cx| {
        for sequence in 0..65 {
            entity.push_runtime_effect(
                WorkspaceRuntimeEffect::ContinueConnectionChain {
                    node_id: NodeId::new(format!("node-{sequence}")),
                },
                cx,
            );
        }
    });
    assert_eq!(ready_events.load(Ordering::Acquire), 1);

    let first_batch = entity.update(cx, |entity, cx| entity.take_runtime_effects(cx));
    assert_eq!(first_batch.len(), 64);
    assert_eq!(ready_events.load(Ordering::Acquire), 2);
    let second_batch = entity.update(cx, |entity, cx| entity.take_runtime_effects(cx));
    assert_eq!(first_batch.len() + second_batch.len(), 65);
    assert!(!entity.read_with(cx, |entity, _cx| { entity.runtime_effect_delivery_pending }));
}

#[gpui::test]
fn node_connect_observers_share_progress_and_only_cancel_their_own_attempt(
    cx: &mut TestAppContext,
) {
    let entity = test_runtime_entity(cx);
    let node = NodeId::new("direct");
    let (owner, joined) = entity.update(cx, |entity, cx| {
        entity
            .node_router
            .upsert_node(node.clone(), SshConfig::default());
        assert!(entity.try_lock_connecting_node(&node));
        let attempt_id = register_test_node_transport_attempt(entity, &node, "unbound");
        let owner = entity.observe_node_attempt(&node, true, cx).unwrap();
        let joined = entity.observe_node_attempt(&node, false, cx).unwrap();
        entity.reduce_reconnect_worker_result(
            ReconnectWorkerResult::NodeConnectionProgress {
                node_id: node.clone(),
                stage: ConnectionTraceStage::Authentication,
                attempt_id,
            },
            cx,
        );
        (owner, joined)
    });
    assert_eq!(joined.borrow().stage, ConnectionTraceStage::Authentication);
    drop(owner);
    cx.run_until_parked();
    assert!(entity.read_with(cx, |runtime, _| runtime.node_has_in_flight_transport(&node)));
    drop(joined);
    cx.run_until_parked();
    let observer = entity.update(cx, |runtime, cx| {
        assert!(!runtime.has_session_connection_work(&node));
        register_test_node_transport_attempt(runtime, &node, "manual");
        runtime.observe_node_attempt(&node, false, cx).unwrap()
    });
    drop(observer);
    cx.run_until_parked();
    assert!(entity.read_with(cx, |runtime, _| runtime.node_has_in_flight_transport(&node)));

    // A deferred workspace consumer can join after MCP starts and before a lease exists.
    let adopted = NodeId::new("adopted");
    let owner = entity.update(cx, |runtime, cx| {
        register_test_node_transport_attempt(runtime, &adopted, "shared");
        let owner = runtime.observe_node_attempt(&adopted, true, cx).unwrap();
        runtime.retain_node_attempt_for_workspace(&adopted);
        owner
    });
    drop(owner);
    cx.run_until_parked();
    assert!(entity.read_with(cx, |runtime, _| {
        runtime.node_has_in_flight_transport(&adopted)
    }));

    let target = NodeId::new("forward-target");
    let (tx, rx) = tokio::sync::watch::channel(oxideterm_ssh::ConnectionChainProgress::queued(1));
    entity.update(cx, |runtime, cx| {
        let plan = runtime.new_connection_trace_plan(
            ConnectionTraceMode::Connect,
            vec![NodeId::new("jump"), target.clone()],
        );
        assert!(runtime.try_begin_connection_chain(plan, Some(tx)));
        runtime.cancel_chain_when_unobserved(cx);
        runtime.retain_node_attempt_for_workspace(&target);
    });
    drop(rx);
    cx.run_until_parked();
    assert!(entity.read_with(cx, |runtime, _| runtime.connection_chain_contains(&target)));
}

#[gpui::test]
fn reconnect_failure_is_redacted_before_it_becomes_a_typed_effect(cx: &mut TestAppContext) {
    let entity = test_runtime_entity(cx);
    entity.update(cx, |entity, cx| {
        let node_id = NodeId::new("node-a");
        let connection_id = "connection-a";
        let attempt_id = register_test_node_transport_attempt(entity, &node_id, connection_id);
        let progress = entity.observe_node_attempt(&node_id, false, cx).unwrap();
        let effect = entity
            .reduce_reconnect_worker_result(
                ReconnectWorkerResult::NodeConnectFailed {
                    diagnostic: None,
                    node_id,
                    connection_id: connection_id.to_string(),
                    error: "password=super-secret-value".to_string(),
                    attempt_id,
                    job_id: None,
                },
                cx,
            )
            .expect("current worker result");
        assert_eq!(progress.borrow().status, ConnectionTraceStatus::Failed);

        assert!(matches!(
            effect,
            ReconnectRuntimeEffect::NodeConnectFailed { error, .. }
                if !error.contains("super-secret-value") && error.contains("[REDACTED]")
        ));
    });
}

#[gpui::test]
fn active_probe_completion_stays_inside_runtime_entity(cx: &mut TestAppContext) {
    let entity = test_runtime_entity(cx);
    let changed_event_seen = Arc::new(AtomicBool::new(false));
    let changed_event_flag = changed_event_seen.clone();
    let _event_subscription = entity.update(cx, |_, cx| {
        cx.subscribe(&entity, move |_, _, event: &WorkspaceRuntimeEvent, _cx| {
            if *event == WorkspaceRuntimeEvent::EffectsReady {
                changed_event_flag.store(true, Ordering::Release);
            }
        })
    });
    let active_probe_sender = entity.update(cx, |entity, _cx| {
        entity.ssh_active_probe_in_flight = true;
        entity.active_probe_tx.clone()
    });
    active_probe_sender
        .send(0)
        .expect("active probe completion");

    cx.run_until_parked();

    entity.update(cx, |entity, cx| {
        let reconnect_results = entity.take_runtime_effects(cx);
        assert!(reconnect_results.is_empty());
        assert!(!entity.ssh_active_probe_in_flight);
    });
    assert!(!changed_event_seen.load(Ordering::Acquire));

    entity.update(cx, |entity, _cx| {
        entity.ssh_active_probe_in_flight = true;
    });
    active_probe_sender.send(1).expect("changed active probe");
    cx.run_until_parked();
    assert!(changed_event_seen.load(Ordering::Acquire));
}

#[gpui::test]
fn active_probe_watch_tracks_pooled_transports_without_a_terminal(cx: &mut TestAppContext) {
    let entity = test_runtime_entity(cx);
    let initial_generation = cx.read(|cx| entity.read(cx).active_probe_timer_generation);

    entity.update(cx, |entity, cx| {
        assert!(entity.network_watch.is_none());
        entity.start_active_ssh_probe(cx);
        assert!(!entity.ssh_active_probe_in_flight);
        assert!(entity.active_probe_timer_task.is_none());
        assert_eq!(entity.active_probe_timer_generation, initial_generation);

        let mut reconnect_timing = ReconnectTiming::default();
        reconnect_timing.ssh_keepalive_interval = Duration::from_secs(37);
        entity.configure_reconnect(true, reconnect_timing, 4, cx);
        assert_eq!(
            entity.reconnect_timing.ssh_keepalive_interval,
            Duration::from_secs(37)
        );
        assert!(entity.network_watch.is_none());
        assert!(entity.active_probe_timer_task.is_none());

        let consumer = ConnectionConsumer::Sftp("file-browser".into());
        let connection = entity
            .ssh_registry
            .acquire(SshConfig::default(), consumer.clone());
        let id = connection.connection_id();
        connection.set_physical(Arc::new(()));
        entity.ssh_registry.mark_state(id, ConnectionState::Active);
        entity.sync_background_timers(cx);
        let pending = entity.network_watch.as_ref().unwrap().pending.clone();

        entity.ssh_registry.release(id, &consumer);
        entity.sync_background_timers(cx);
        assert_eq!(entity.ssh_registry.stats().idle, 1);
        assert!(Arc::ptr_eq(
            &pending,
            &entity.network_watch.as_ref().unwrap().pending
        ));

        // A completion may arrive after the last pooled connection has expired.
        entity.ssh_active_probe_in_flight = true;
        entity.ssh_registry.retire_connection(id);
        entity.active_probe_tx.send(0).unwrap();
        entity.drain_worker_results(cx);
        assert!(entity.network_watch.is_none());
        assert!(entity.active_probe_timer_task.is_none());
    });
}

#[gpui::test]
fn immediate_active_probe_coalesces_bursts_and_queues_follow_up_when_in_flight(
    cx: &mut TestAppContext,
) {
    let entity = test_runtime_entity(cx);
    let active_probe_sender = entity.update(cx, |entity, cx| {
        let handle = entity.ssh_registry.acquire(
            SshConfig::password("weak-net.example", 22, "alice", "pw"),
            ConnectionConsumer::Terminal("term-weak-net".into()),
        );
        handle.set_physical(Arc::new(()));
        entity
            .ssh_registry
            .mark_state(handle.connection_id(), ConnectionState::Active);

        // Duplicate wake/network events before the scheduled probe fires
        // must coalesce onto the same pending immediate timer.
        entity.request_immediate_active_ssh_probe(cx);
        assert!(entity.active_probe_immediate_scheduled);
        let scheduled_generation = entity.active_probe_timer_generation;
        entity.request_immediate_active_ssh_probe(cx);
        assert_eq!(entity.active_probe_timer_generation, scheduled_generation);
        assert!(!entity.pending_immediate_active_probe);

        // An event arriving while a sweep is already in flight must record
        // a single pending follow-up instead of launching a second sweep.
        entity.active_probe_immediate_scheduled = false;
        entity.ssh_active_probe_in_flight = true;
        entity.last_immediate_active_probe_at = Some(std::time::Instant::now());
        entity.request_immediate_active_ssh_probe(cx);
        assert!(entity.pending_immediate_active_probe);
        entity.active_probe_tx.clone()
    });

    active_probe_sender.send(0).expect("probe completion");
    cx.run_until_parked();

    entity.update(cx, |entity, cx| {
        assert!(!entity.ssh_active_probe_in_flight);
        assert!(!entity.pending_immediate_active_probe);
        assert!(entity.active_probe_immediate_scheduled);
        assert!(entity.active_probe_timer_task.is_some());

        // Background network-change signal wakes the runtime entity and
        // feeds into the same coalesced immediate-probe path.
        entity.active_probe_immediate_scheduled = false;
        entity.ssh_active_probe_in_flight = true;
        entity
            .network_watch
            .as_ref()
            .unwrap()
            .pending
            .store(true, Ordering::Release);
        entity.reconnect_worker_tx.wake().mark();
        let _ = cx;
    });

    cx.run_until_parked();

    entity.update(cx, |entity, cx| {
        assert!(
            !entity
                .network_watch
                .as_ref()
                .unwrap()
                .pending
                .load(Ordering::Acquire)
        );
        assert!(entity.pending_immediate_active_probe);

        entity.shutdown_workspace_runtime();
        assert!(entity._system_wake_subscription.is_none());
        assert!(entity.network_watch.is_none());
        assert!(!entity.pending_immediate_active_probe);
        assert!(!entity.active_probe_immediate_scheduled);
        entity.request_immediate_active_ssh_probe(cx);
        assert!(!entity.active_probe_immediate_scheduled);
    });
}

#[gpui::test]
fn reconnect_jobs_and_configuration_are_entity_owned(cx: &mut TestAppContext) {
    let entity = test_runtime_entity(cx);
    let node_id = NodeId::new("node-a");

    entity.update(cx, |entity, cx| {
        entity.configure_reconnect(true, ReconnectTiming::default(), 4, cx);
        let job = entity.start_reconnect_job(
            &node_id,
            "Node A".to_string(),
            ReconnectSnapshot::default(),
        );

        assert_eq!(job.max_attempts, 4);
        assert!(entity.has_active_reconnect_job(&node_id));
        assert!(entity.reconnect_job_is_current(&node_id, &job.job_id));
        assert_eq!(entity.active_reconnect_node_ids(), vec![node_id.clone()]);
        let first_trace = entity.connection_trace_plan_for_open(
            ConnectionTraceMode::Reconnect,
            vec![node_id.clone()],
            Some("concurrent-open"),
        );
        let retry_trace =
            entity.new_connection_trace_plan(ConnectionTraceMode::Reconnect, vec![node_id.clone()]);
        assert_eq!(first_trace.attempt_id, retry_trace.attempt_id);
        assert_eq!(
            first_trace.attempt_id,
            format!("native-reconnect-{}", job.job_id)
        );

        entity.finish_reconnect_job_state(&node_id, Ok(0), None);
        assert!(!entity.has_active_reconnect_job(&node_id));
    });
}

#[gpui::test]
fn connection_chain_state_and_locks_are_entity_owned(cx: &mut TestAppContext) {
    let entity = test_runtime_entity(cx);
    let parent_node_id = NodeId::new("node-parent");
    let child_node_id = NodeId::new("node-child");

    entity.update(cx, |entity, cx| {
        assert!(entity.try_lock_connecting_node(&parent_node_id));
        assert!(!entity.try_lock_connecting_node(&parent_node_id));
        entity.unlock_connecting_node(&parent_node_id);

        let trace_plan = ConnectionTracePlan {
            attempt_id: "attempt-a".to_string(),
            mode: ConnectionTraceMode::Connect,
            node_ids: vec![parent_node_id.clone(), child_node_id.clone()],
        };
        let (tx, rx) =
            tokio::sync::watch::channel(oxideterm_ssh::ConnectionChainProgress::queued(1));
        assert!(entity.try_begin_connection_chain(trace_plan, Some(tx)));
        let waiting = NodeId::new("offline-node");
        let job = entity.start_reconnect_job(&waiting, "Offline".into(), ReconnectSnapshot::default());
        assert!(entity.defer_reconnect_until_chain_release(&waiting));
        assert!(entity.has_active_connection_chain());
        assert!(entity.connection_chain_contains(&parent_node_id));
        assert_eq!(
            entity.connection_chain_position(&child_node_id),
            Some((1, 2))
        );
        assert!(
            entity.any_connecting_node_is_locked(&[
                parent_node_id.clone(),
                child_node_id.clone()
            ])
        );

        let first_step = entity.connection_chain_next_step().unwrap();
        assert_eq!(first_step.node_id, parent_node_id);
        assert_eq!(first_step.trace_plan.attempt_id, "attempt-a");
        assert_eq!(
            entity.advance_connection_chain(&child_node_id, cx),
            ConnectionChainAdvance::Ignored
        );
        assert_eq!(
            entity.advance_connection_chain(&parent_node_id, cx),
            ConnectionChainAdvance::Continue
        );
        assert!(entity.connection_chain_waits_after_node(&parent_node_id));
        assert_eq!(rx.borrow().hop, 2);
        assert_eq!(rx.borrow().status, ConnectionTraceStatus::Running);
        assert!(entity.take_runtime_effects(cx).is_empty());
        assert_eq!(
            entity.connection_chain_next_step().unwrap().node_id,
            child_node_id
        );
        assert_eq!(
            entity.advance_connection_chain(&child_node_id, cx),
            ConnectionChainAdvance::Complete
        );
        assert_eq!(rx.borrow().status, ConnectionTraceStatus::Ready);
        assert!(matches!(entity.take_runtime_effects(cx).as_slice(),
            [WorkspaceRuntimeEffect::ResumeReconnectAfterChain { node_id, job_id }] if node_id == &waiting && job_id == &job.job_id));
        assert!(!entity.has_active_connection_chain());

        // Completing the chain releases every lock for future user or reconnect actions.
        assert!(entity.try_lock_connecting_node(&parent_node_id));
        entity.unlock_connecting_node(&parent_node_id);
        assert!(entity.try_lock_connecting_node(&child_node_id));
        entity.unlock_connecting_node(&child_node_id);
    });
}

#[gpui::test]
fn aborting_connection_chain_releases_only_the_owned_chain(cx: &mut TestAppContext) {
    let entity = test_runtime_entity(cx);
    let chain_node_id = NodeId::new("node-chain");
    let unrelated_node_id = NodeId::new("node-unrelated");

    entity.update(cx, |entity, cx| {
        assert!(entity.try_lock_connecting_node(&unrelated_node_id));
        assert!(entity.try_begin_connection_chain(
            ConnectionTracePlan {
                attempt_id: "attempt-a".to_string(),
                mode: ConnectionTraceMode::Reconnect,
                node_ids: vec![chain_node_id.clone()],
            },
            None
        ));
        assert!(!entity.abort_connection_chain_for_node(&unrelated_node_id, cx));
        assert!(entity.connection_chain_contains(&chain_node_id));
        let waiting = NodeId::new("cancelled-reconnect");
        entity.start_reconnect_job(&waiting, "Offline".into(), ReconnectSnapshot::default());
        assert!(entity.defer_reconnect_until_chain_release(&waiting));
        entity.disconnect_node_runtime_subtree(&waiting, cx);
        assert!(entity.abort_connection_chain_for_node(&chain_node_id, cx));
        assert!(!entity.has_active_connection_chain());
        assert!(!entity.take_runtime_effects(cx).iter().any(|effect| matches!(effect,
            WorkspaceRuntimeEffect::ResumeReconnectAfterChain { node_id, .. } if node_id == &waiting)));
        assert!(entity.try_lock_connecting_node(&chain_node_id));
        assert!(!entity.try_lock_connecting_node(&unrelated_node_id));
    });
}

#[gpui::test]
fn connection_trace_transitions_and_delivery_are_entity_owned(cx: &mut TestAppContext) {
    let entity = test_runtime_entity(cx);
    let node_id = NodeId::new("node-a");
    let ready_events = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let ready_event_count = Arc::clone(&ready_events);
    let _subscription = entity.update(cx, |_, cx| {
        cx.subscribe(&entity, move |_, _, event: &WorkspaceRuntimeEvent, _cx| {
            if *event == WorkspaceRuntimeEvent::EffectsReady {
                ready_event_count.fetch_add(1, Ordering::AcqRel);
            }
        })
    });

    entity.update(cx, |entity, cx| {
        let plan =
            entity.new_connection_trace_plan(ConnectionTraceMode::Connect, vec![node_id.clone()]);
        entity.begin_connection_trace(
            &node_id,
            Some("Node A".to_string()),
            Some("user@node-a:22".to_string()),
            Some(&plan),
            None,
            cx,
        );
    });
    assert_eq!(ready_events.load(Ordering::Acquire), 1);

    let started_events = entity.update(cx, |entity, cx| take_trace_effects(entity, cx));
    assert_eq!(started_events.len(), 2);
    assert_eq!(
        started_events.first().map(|event| event.stage),
        Some(ConnectionTraceStage::Queued)
    );
    assert_eq!(
        started_events.last().map(|event| event.stage),
        Some(ConnectionTraceStage::Preparing)
    );

    entity.update(cx, |entity, cx| {
        entity.finish_connection_trace_success(&node_id, cx);
    });
    let finished_events = entity.update(cx, |entity, cx| take_trace_effects(entity, cx));
    assert_eq!(finished_events.len(), 1);
    assert_eq!(
        finished_events.last().map(|event| event.status),
        Some(ConnectionTraceStatus::Ready)
    );

    entity.update(cx, |entity, cx| {
        entity.finish_connection_trace_success(&node_id, cx);
    });
    assert!(
        entity
            .update(cx, |entity, cx| take_trace_effects(entity, cx))
            .is_empty()
    );
}

#[gpui::test]
fn connection_trace_failure_and_cancel_are_terminal_once(cx: &mut TestAppContext) {
    let entity = test_runtime_entity(cx);
    let failed_node_id = NodeId::new("node-failed");
    let cancelled_node_id = NodeId::new("node-cancelled");

    entity.update(cx, |entity, cx| {
        entity.begin_connection_trace(&failed_node_id, None, None, None, None, cx);
        entity.begin_connection_trace(&cancelled_node_id, None, None, None, None, cx);
        let _ = take_trace_effects(entity, cx);
        entity.push_connection_trace_event(
            &failed_node_id,
            ConnectionTraceStage::Authentication,
            ConnectionTraceStatus::Running,
            connection_trace_progress(ConnectionTraceStage::Authentication),
            None,
            cx,
        );
        let _ = take_trace_effects(entity, cx);
        entity.finish_connection_trace_failed(
            &failed_node_id,
            Some("connection timed out".to_string()),
            cx,
        );
        entity.cancel_connection_trace(&cancelled_node_id, cx);
    });

    let terminal_events = entity.update(cx, |entity, cx| take_trace_effects(entity, cx));
    assert_eq!(terminal_events.len(), 2);
    assert!(terminal_events.iter().any(|event| {
        event.node_id == failed_node_id
            && event.status == ConnectionTraceStatus::Failed
            && event.stage == ConnectionTraceStage::Authentication
    }));
    assert!(terminal_events.iter().any(|event| {
        event.node_id == cancelled_node_id && event.status == ConnectionTraceStatus::Cancelled
    }));
}

#[gpui::test]
fn closing_last_terminal_consumer_preserves_node_and_registry(cx: &mut TestAppContext) {
    let ssh_registry = SshConnectionRegistry::new(ConnectionPoolConfig::default());
    let node_id = NodeId::new("test-node");
    let node_consumer = ConnectionConsumer::NodeRouter(node_id.0.clone());
    let config = SshConfig::default();
    let connection_handle = ssh_registry.acquire(config.clone(), node_consumer.clone());
    let connection_id = connection_handle.connection_id().to_string();
    let _ = ssh_registry.mark_state(&connection_id, ConnectionState::Active);
    let node_router = NodeRouter::new(ssh_registry.clone());
    node_router.upsert_node(node_id.clone(), config);
    node_router
        .bind_connection(&node_id, connection_id.clone())
        .expect("bind node connection");
    let task_runtime = test_task_runtime();
    let entity = cx.new(|cx| {
        WorkspaceRuntimeEntity::new(
            ssh_registry.clone(),
            node_router.clone(),
            task_runtime,
            true,
            ReconnectTiming::default(),
            3,
            cx,
        )
    });
    let (endpoint_event_tx, endpoint_event_rx) = std::sync::mpsc::channel();
    node_router.emitter().subscribe(endpoint_event_tx);

    let session_id = TerminalSessionId(7);
    let terminal_session: SharedTerminalSession = Arc::new(parking_lot::Mutex::new(
        oxideterm_terminal::TerminalSession::recording_playback(
            80,
            24,
            oxideterm_terminal::GraphicsOptions::default(),
            1_000,
        ),
    ));
    let terminal_session_weak = Arc::downgrade(&terminal_session);
    entity.update(cx, |entity, _cx| {
        assert!(entity.register_ssh_terminal_session(session_id, node_id.clone()));
        assert!(entity.retain_terminal_endpoint_session(session_id, terminal_session.clone()));
        entity.bind_ssh_terminal_endpoint(
            &node_id,
            TerminalEndpoint {
                ws_port: 0,
                ws_token: zeroize::Zeroizing::new("terminal-token".to_string()),
                session_id: session_id.0.to_string(),
            },
        );
        assert_eq!(entity.terminal_session_lifecycles().len(), 1);
    });
    drop(terminal_session);
    assert!(
        terminal_session_weak.upgrade().is_some(),
        "runtime must retain the terminal after its tab-side handoff"
    );
    entity.update(cx, |entity, _cx| {
        assert_eq!(
            entity.unregister_ssh_terminal_session(session_id),
            Some(node_id.clone())
        );
    });
    assert!(
        terminal_session_weak.upgrade().is_none(),
        "terminal unregister must release the retained endpoint session"
    );
    assert!(matches!(
        endpoint_event_rx.try_recv(),
        Ok(NodeStateEvent::TerminalEndpointChanged {
            node_id: event_node_id,
            available: true,
            ..
        }) if event_node_id == node_id.0
    ));
    assert!(matches!(
        endpoint_event_rx.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));

    let connection_info = ssh_registry
        .get(&connection_id)
        .expect("closing the terminal must retain the node connection")
        .info();
    assert_eq!(connection_info.ref_count, 1);
    assert_eq!(connection_info.consumers, vec![node_consumer]);
    assert_eq!(
        node_router.connection_id_for_node(&node_id),
        Some(connection_id)
    );
    assert!(
        node_router.terminal_url(&node_id).is_err(),
        "closing a terminal removes only its endpoint"
    );
}

#[gpui::test]
fn first_terminal_requests_coalesce_and_publish_once_with_their_runtime_owner(
    cx: &mut TestAppContext,
) {
    let entity = test_runtime_entity(cx);
    let node_id = NodeId::new("node-a");
    entity.update(cx, |entity, cx| {
        let first = entity.queue_ssh_terminal_open(
            PendingSshTerminalOpen {
                origin: TerminalLaunchOrigin::Other,
                node_id: node_id.clone(),
                reconnect_session_id: None,
                post_connect_command: None,
                mark_used_connection_id: None,
                save_after_open: None,
                cleanup_node_id: None,
                title: "First terminal".to_string(),
                open_sftp_on_connect: false,
            },
            cx,
        );
        let second = entity.queue_ssh_terminal_open(
            PendingSshTerminalOpen {
                origin: TerminalLaunchOrigin::Other,
                node_id: node_id.clone(),
                reconnect_session_id: None,
                post_connect_command: Some("pwd".to_string()),
                mark_used_connection_id: Some("saved-a".to_string()),
                save_after_open: None,
                cleanup_node_id: None,
                title: "Ignored duplicate".to_string(),
                open_sftp_on_connect: true,
            },
            cx,
        );

        assert_eq!(first, QueueSshTerminalOpenOutcome::Queued);
        assert_eq!(second, QueueSshTerminalOpenOutcome::Coalesced);
        assert_eq!(entity.pending_ssh_terminal_opens.len(), 1);
        let pending = entity
            .pending_ssh_terminal_opens
            .get(&node_id)
            .and_then(|queue| queue.get(&None))
            .expect("coalesced terminal request");
        assert_eq!(pending.title, "First terminal");
        assert_eq!(pending.post_connect_command.as_deref(), Some("pwd"));
        assert_eq!(pending.mark_used_connection_id.as_deref(), Some("saved-a"));
        assert!(pending.open_sftp_on_connect);

        let cancelled_session = TerminalSessionId(42);
        let restored_session = TerminalSessionId(43);
        for session_id in [cancelled_session, restored_session, restored_session] {
            entity.register_ssh_terminal_session(session_id, node_id.clone());
            entity.queue_ssh_terminal_open(
                PendingSshTerminalOpen {
                    origin: TerminalLaunchOrigin::Other,
                    node_id: node_id.clone(),
                    reconnect_session_id: Some(session_id),
                    post_connect_command: None,
                    mark_used_connection_id: None,
                    save_after_open: None,
                    cleanup_node_id: None,
                    title: String::new(),
                    open_sftp_on_connect: false,
                },
                cx,
            );
        }
        entity.unregister_ssh_terminal_session(cancelled_session);
        let config = SshConfig::default();
        entity
            .node_router
            .upsert_node(node_id.clone(), config.clone());
        let handle = entity
            .ssh_registry
            .acquire(config, ConnectionConsumer::NodeRouter(node_id.0.clone()));
        handle.set_physical(Arc::new(()));
        entity
            .ssh_registry
            .mark_state(handle.connection_id(), ConnectionState::Active)
            .unwrap();
        entity
            .node_router
            .bind_connection(&node_id, handle.connection_id().to_owned())
            .unwrap();
        assert_eq!(
            entity
                .node_router
                .node_state(&node_id)
                .unwrap()
                .state
                .readiness,
            NodeReadiness::Ready
        );
        // A has reached the registry but its connected event has not been delivered.
        let other = NodeId::new("node-b");
        assert_eq!(
            entity.queue_ssh_terminal_open(
                PendingSshTerminalOpen {
                    origin: TerminalLaunchOrigin::Other,
                    node_id: other.clone(),
                    reconnect_session_id: None,
                    post_connect_command: None,
                    mark_used_connection_id: None,
                    save_after_open: None,
                    cleanup_node_id: None,
                    title: "Other".into(),
                    open_sftp_on_connect: false
                },
                cx
            ),
            QueueSshTerminalOpenOutcome::Queued
        );
        assert!(entity.remove_pending_ssh_terminal_opens_for_node(&other));

        entity.publish_ssh_terminal_opens_for_connected_node(&node_id, cx);
        assert!(entity.pending_ssh_terminal_opens.is_empty());

        let effects = entity.take_runtime_effects(cx);
        assert_eq!(effects.len(), 1);
        let WorkspaceRuntimeEffect::OpenReadySshTerminals { requests, .. } =
            effects.into_iter().next().expect("typed open effect")
        else {
            panic!("expected typed SSH terminal open effect");
        };
        assert_eq!(
            requests
                .iter()
                .map(|request| request.reconnect_session_id)
                .collect::<Vec<_>>(),
            [None, Some(restored_session)]
        );
        assert_eq!(requests[0].node_id, node_id);
        assert_eq!(requests[0].title, "First terminal");
        assert_eq!(requests[0].post_connect_command.as_deref(), Some("pwd"));
        assert_eq!(
            requests[0].mark_used_connection_id.as_deref(),
            Some("saved-a")
        );
        assert!(entity.take_runtime_effects(cx).is_empty());
    });
}

#[gpui::test]
fn cleanup_marker_stays_on_the_plain_open_when_a_reconnect_queues_first(cx: &mut TestAppContext) {
    let entity = test_runtime_entity(cx);
    let node_id = NodeId::new("node-a");
    let session_id = TerminalSessionId(7);
    let cleanup_node_id = NodeId::new("temp-root");
    entity.update(cx, |entity, cx| {
        entity.register_ssh_terminal_session(session_id, node_id.clone());
        // The pane reconnect queues before the saved-connection open, so a
        // node-only lookup would stamp the cleanup marker onto the reconnect.
        entity.queue_ssh_terminal_open(
            PendingSshTerminalOpen {
                origin: TerminalLaunchOrigin::Other,
                node_id: node_id.clone(),
                reconnect_session_id: Some(session_id),
                post_connect_command: None,
                mark_used_connection_id: None,
                save_after_open: None,
                cleanup_node_id: None,
                title: String::new(),
                open_sftp_on_connect: false,
            },
            cx,
        );
        entity.queue_ssh_terminal_open(
            PendingSshTerminalOpen {
                origin: TerminalLaunchOrigin::Other,
                node_id: node_id.clone(),
                reconnect_session_id: None,
                post_connect_command: None,
                mark_used_connection_id: None,
                save_after_open: None,
                cleanup_node_id: None,
                title: "Restored".to_string(),
                open_sftp_on_connect: false,
            },
            cx,
        );
        entity.mark_pending_ssh_terminal_open_cleanup(&node_id, cleanup_node_id.clone());

        // Closing the pane drops its queued reconnect; the marker has to survive
        // on the plain open so a failed dial still removes the temporary root.
        entity.unregister_ssh_terminal_session(session_id);
        assert_eq!(
            entity.pending_ssh_terminal_open_cleanup_for_node(&node_id),
            Some(cleanup_node_id)
        );
    });
}

#[gpui::test]
fn workspace_shutdown_invalidates_attempts_and_stops_nodes_and_registry_once(
    cx: &mut TestAppContext,
) {
    let ssh_registry = SshConnectionRegistry::new(ConnectionPoolConfig::default());
    let node_router = NodeRouter::new(ssh_registry.clone());
    let node_id = NodeId::new("node-a");
    let pending_id = NodeId::new("pending-node");
    let config = SshConfig::default();
    node_router.upsert_node(node_id.clone(), config.clone());
    node_router.upsert_node(pending_id.clone(), config.clone());
    ssh_registry.acquire(
        config.clone(),
        ConnectionConsumer::NodeRouter(pending_id.0.clone()),
    );
    let connection =
        ssh_registry.acquire(config, ConnectionConsumer::NodeRouter(node_id.0.clone()));
    let connection_id = connection.connection_id().to_string();
    let _ = ssh_registry.mark_state(&connection_id, ConnectionState::Active);
    node_router
        .bind_connection(&node_id, connection_id.clone())
        .expect("bind node connection");
    let task_runtime = test_task_runtime();
    let entity = cx.new(|cx| {
        WorkspaceRuntimeEntity::new(
            ssh_registry.clone(),
            node_router.clone(),
            task_runtime,
            true,
            ReconnectTiming::default(),
            3,
            cx,
        )
    });

    entity.update(cx, |entity, cx| {
        assert!(entity.register_ssh_terminal_session(TerminalSessionId(9), node_id.clone()));
        let attempt_id = register_test_node_transport_attempt(entity, &pending_id, &connection_id);
        entity
            .runtime_effects
            .push_back(WorkspaceRuntimeEffect::Reconnect(
                ReconnectRuntimeEffect::NodeConnected {
                    auth_receipt: None,
                    node_id: node_id.clone(),
                    connection: entity
                        .node_router
                        .lease_connection_handoff(&connection_id)
                        .unwrap(),
                    reconnecting: false,
                },
            ));
        let active_probe_task = entity.task_runtime.spawn(std::future::pending::<()>());
        entity.active_probe_task = Some(active_probe_task.abort_handle());
        entity.ssh_active_probe_in_flight = true;
        let grace_probe_task = entity.task_runtime.spawn(std::future::pending::<()>());
        entity.reconnect_grace_probe_tasks.insert(
            node_id.clone(),
            ("grace-job".to_string(), grace_probe_task.abort_handle()),
        );
        // Arm background timers so shutdown verifies canceling active timers.
        entity.schedule_active_probe_after(ACTIVE_PROBE_START_DELAY, cx);
        entity.schedule_latency_sampling(cx);
        assert!(entity.active_probe_timer_task.is_some());
        assert!(entity.latency_timer.is_some());
        entity.shutdown_workspace_runtime();
        entity.shutdown_workspace_runtime();
        assert_eq!(entity.lifecycle, WorkspaceRuntimeLifecycle::Stopped);
        assert!(entity.terminal_ssh_nodes.is_empty());
        assert!(entity.pending_ssh_terminal_opens.is_empty());
        assert!(entity.active_probe_task.is_none());
        assert!(entity.active_probe_timer_task.is_none());
        assert!(entity.latency_timer.is_none());
        assert!(!entity.ssh_active_probe_in_flight);
        assert!(entity.reconnect_grace_probe_tasks.is_empty());
        assert!(!entity.node_transport_result_is_current(&pending_id, attempt_id));
        assert!(entity.runtime_effects.is_empty());
    });

    assert!(ssh_registry.get(&connection_id).is_none());
    assert_eq!(
        connection.info().consumers,
        Vec::<ConnectionConsumer>::new()
    );
    assert!(node_router.connection_id_for_node(&node_id).is_none());
}

#[gpui::test]
fn disconnecting_reconnect_cancels_owned_work_and_rejects_late_transport_results(
    cx: &mut TestAppContext,
) {
    let ssh_registry = SshConnectionRegistry::new(ConnectionPoolConfig::default());
    let node_router = NodeRouter::new(ssh_registry.clone());
    let node_id = NodeId::new("node-a");
    let config = SshConfig {
        host: "node-a.example.test".to_string(),
        ..SshConfig::default()
    };
    node_router.upsert_node(node_id.clone(), config.clone());
    let connection =
        ssh_registry.acquire(config, ConnectionConsumer::NodeRouter(node_id.0.clone()));
    let connection_id = connection.connection_id().to_string();
    node_router
        .bind_connection(&node_id, connection_id.clone())
        .expect("node connection binding");
    let entity = cx.new(|cx| {
        WorkspaceRuntimeEntity::new(
            ssh_registry.clone(),
            node_router,
            test_task_runtime(),
            true,
            ReconnectTiming::default(),
            3,
            cx,
        )
    });

    let (sender, attempt_id) = entity.update(cx, |entity, cx| {
        entity.start_reconnect_job(&node_id, "Node A".to_string(), ReconnectSnapshot::default());
        let trace_plan =
            entity.new_connection_trace_plan(ConnectionTraceMode::Reconnect, vec![node_id.clone()]);
        entity.begin_connection_trace(
            &node_id,
            Some("Node A".to_string()),
            None,
            Some(&trace_plan),
            None,
            cx,
        );
        take_trace_effects(entity, cx);
        let attempt_id = register_test_node_transport_attempt(entity, &node_id, &connection_id);

        assert_eq!(
            entity.disconnect_node_runtime_subtree(&node_id, cx),
            vec![node_id.clone()]
        );
        assert!(!entity.has_active_reconnect_job(&node_id));
        assert!(!entity.node_transport_result_is_current(&node_id, attempt_id));
        assert_eq!(
            entity
                .node_router
                .node_runtime_snapshot(&node_id)
                .expect("node runtime")
                .state
                .readiness,
            NodeReadiness::Disconnected
        );
        assert!(take_trace_effects(entity, cx).iter().any(|event| {
            event.node_id == node_id && event.status == ConnectionTraceStatus::Cancelled
        }));
        (entity.reconnect_worker_sender(), attempt_id)
    });

    assert!(ssh_registry.get(&connection_id).is_none());
    sender
        .send(ReconnectWorkerResult::NodeConnected {
            node_id: node_id.clone(),
            connection_id: connection_id.clone(),
            attempt_id,
            job_id: None,
        })
        .expect("late worker result");
    entity.update(cx, |entity, cx| {
        entity.drain_worker_results(cx);
        assert!(take_reconnect_effects(entity, cx).is_empty());
        assert!(!entity.node_transport_result_is_current(&node_id, attempt_id));
        assert_eq!(
            entity
                .node_router
                .node_runtime_snapshot(&node_id)
                .expect("node runtime")
                .state
                .readiness,
            NodeReadiness::Disconnected
        );
    });
    assert!(ssh_registry.get(&connection_id).is_none());
    sender
        .send(ReconnectWorkerResult::NodeConnectFailed {
            diagnostic: None,
            node_id: node_id.clone(),
            connection_id,
            error: "late authentication failure".to_string(),
            attempt_id,
            job_id: None,
        })
        .expect("late worker result");
    entity.update(cx, |entity, cx| {
        entity.drain_worker_results(cx);
        assert!(take_reconnect_effects(entity, cx).is_empty());
        assert_eq!(
            entity
                .node_router
                .node_runtime_snapshot(&node_id)
                .expect("node runtime")
                .state
                .readiness,
            NodeReadiness::Disconnected
        );
    });
}

#[gpui::test]
fn node_transport_start_and_stale_cleanup_preserve_the_current_registry_owner(
    cx: &mut TestAppContext,
) {
    let ssh_registry = SshConnectionRegistry::new(ConnectionPoolConfig::default());
    let node_router = NodeRouter::new(ssh_registry.clone());
    let node_id = NodeId::new("node-a");
    node_router.upsert_node(node_id.clone(), SshConfig::default());
    let task_runtime = test_task_runtime();
    let entity = cx.new(|cx| {
        WorkspaceRuntimeEntity::new(
            ssh_registry.clone(),
            node_router,
            task_runtime,
            true,
            ReconnectTiming::default(),
            3,
            cx,
        )
    });

    entity.update(cx, |entity, cx| {
        assert!(matches!(
            entity.start_node_transport(
                &NodeId::new("missing-node"),
                unavailable_managed_key_resolver(),
                oxideterm_i18n::I18n::new(oxideterm_i18n::Locale::En),
            ),
            Err(NodeTransportStartError::MissingRuntime)
        ));
        entity
            .start_node_transport(
                &node_id,
                unavailable_managed_key_resolver(),
                oxideterm_i18n::I18n::new(oxideterm_i18n::Locale::En),
            )
            .expect("node transport start");
        let attempt = &entity.node_transport_attempts[&node_id];
        let attempt_id = attempt.id;
        let connection_id = attempt.connection_id.clone();
        assert!(
            entity
                .node_router
                .connection_id_for_node(&node_id)
                .is_none()
        );
        let connection = ssh_registry
            .get(&connection_id)
            .expect("registered connection");
        assert_eq!(connection.state(), ConnectionState::Connecting);
        assert!(
            connection
                .info()
                .consumers
                .contains(&ConnectionConsumer::NodeRouter(node_id.0.clone()))
        );
        connection.set_physical(Arc::new(()));
        ssh_registry
            .mark_state(&connection_id, ConnectionState::Active)
            .expect("terminal transport is active");
        let terminal = ConnectionConsumer::Terminal("independent-terminal".into());
        let _lease = ssh_registry
            .lease_consumer(&connection_id, terminal.clone())
            .expect("terminal shares the unbound attempt's transport");
        entity.cancel_node_transport_attempt(&node_id);
        assert!(
            entity
                .reduce_reconnect_worker_result(
                    ReconnectWorkerResult::NodeConnected {
                        node_id: node_id.clone(),
                        connection_id: connection_id.clone(),
                        attempt_id,
                        job_id: None,
                    },
                    cx,
                )
                .is_none()
        );
        let connection = ssh_registry
            .get(&connection_id)
            .expect("independent terminal keeps its transport");
        assert_eq!(connection.info().consumers, vec![terminal]);
        assert_eq!(connection.state(), ConnectionState::Active);
        assert!(connection.has_physical());
        assert!(
            entity
                .node_router
                .connection_id_for_node(&node_id)
                .is_none()
        );
    });
}

#[gpui::test]
fn replacement_attempt_rejects_old_completion_and_accepts_new_completion(cx: &mut TestAppContext) {
    let ssh_registry = SshConnectionRegistry::new(ConnectionPoolConfig::default());
    let node_router = NodeRouter::new(ssh_registry.clone());
    let node_id = NodeId::new("node-a");
    let config = SshConfig {
        host: "node-a.example.test".to_string(),
        ..SshConfig::default()
    };
    node_router.upsert_node(node_id.clone(), config.clone());
    let old_connection = ssh_registry.acquire(
        config.clone(),
        ConnectionConsumer::NodeRouter(node_id.0.clone()),
    );
    let old_connection_id = old_connection.connection_id().to_string();
    node_router
        .bind_connection(&node_id, old_connection_id.clone())
        .expect("old node connection binding");
    let entity = cx.new(|cx| {
        WorkspaceRuntimeEntity::new(
            ssh_registry.clone(),
            node_router,
            test_task_runtime(),
            true,
            ReconnectTiming::default(),
            3,
            cx,
        )
    });
    let receipt = AuthReceipt::default();
    let (sender, old_attempt_id, new_attempt_id, new_connection_id) =
        entity.update(cx, |entity, _cx| {
            let old_attempt_id =
                register_test_node_transport_attempt(entity, &node_id, &old_connection_id);
            entity.cancel_node_transport_attempt(&node_id);
            let new_connection =
                ssh_registry.acquire(config, ConnectionConsumer::NodeRouter(node_id.0.clone()));
            let new_connection_id = new_connection.connection_id().to_string();
            new_connection.set_physical(Arc::new(()));
            ssh_registry.mark_state(&new_connection_id, ConnectionState::Active);
            entity
                .node_router
                .bind_connection(&node_id, new_connection_id.clone())
                .expect("new node connection binding");
            let new_attempt_id =
                register_test_node_transport_attempt(entity, &node_id, &new_connection_id);
            entity
                .node_transport_attempts
                .get_mut(&node_id)
                .unwrap()
                .auth_receipt = Some(receipt.clone());
            (
                entity.reconnect_worker_sender(),
                old_attempt_id,
                new_attempt_id,
                new_connection_id,
            )
        });

    sender
        .send(ReconnectWorkerResult::NodeConnected {
            node_id: node_id.clone(),
            connection_id: old_connection_id,
            attempt_id: old_attempt_id,
            job_id: None,
        })
        .expect("old worker result");
    sender
        .send(ReconnectWorkerResult::NodeConnected {
            node_id: node_id.clone(),
            connection_id: new_connection_id.clone(),
            attempt_id: new_attempt_id,
            job_id: None,
        })
        .expect("new worker result");
    entity.update(cx, |entity, cx| {
        entity.drain_worker_results(cx);
        let results = take_reconnect_effects(entity, cx);
        assert_eq!(results.len(), 1);
        assert!(matches!(
            results.first(),
            Some(ReconnectRuntimeEffect::NodeConnected {
                connection,
                auth_receipt: Some(accepted),
                ..
            }) if connection.connection_id() == new_connection_id && accepted.same_attempt(&receipt) && !accepted.confirmed()
        ));
        assert!(!entity.node_transport_result_is_current(&node_id, new_attempt_id));
    });
    assert!(ssh_registry.get(&new_connection_id).is_some());
}

#[gpui::test]
fn child_reset_releases_only_ancestor_consumer(cx: &mut TestAppContext) {
    let ssh_registry = SshConnectionRegistry::new(ConnectionPoolConfig::default());
    let node_runtime_store = NodeRuntimeStore::default();
    let parent_id = NodeId::new("parent");
    let child_id = NodeId::new("child");
    let parent_config = SshConfig {
        host: "parent.example".to_string(),
        ..SshConfig::default()
    };
    let child_config = SshConfig {
        host: "child.example".to_string(),
        ..SshConfig::default()
    };
    node_runtime_store.upsert_node(parent_id.clone(), parent_config.clone());
    node_runtime_store
        .upsert_child_node(parent_id.clone(), child_id.clone(), child_config.clone())
        .expect("child runtime node");
    let node_router = NodeRouter::with_runtime_store(ssh_registry.clone(), node_runtime_store);
    let parent_consumer = ConnectionConsumer::NodeRouter(parent_id.0.clone());
    let parent_connection = ssh_registry.acquire(parent_config, parent_consumer.clone());
    let parent_connection_id = parent_connection.connection_id().to_string();
    node_router
        .bind_connection(&parent_id, parent_connection_id.clone())
        .expect("parent connection binding");
    let child_consumer = ConnectionConsumer::NodeRouter(child_id.0.clone());
    let child_connection = ssh_registry.acquire(child_config, child_consumer);
    let child_connection_id = child_connection.connection_id().to_string();
    node_router
        .bind_connection(&child_id, child_connection_id.clone())
        .expect("child connection binding");
    let ancestor_consumer =
        ConnectionConsumer::NodeRouter(format!("{child_connection_id}:ancestor"));
    ssh_registry
        .acquire_consumer_for_connection(&parent_connection_id, ancestor_consumer.clone())
        .expect("ancestor consumer");
    ssh_registry
        .set_parent_connection_ownership(
            &child_connection_id,
            parent_connection_id.clone(),
            ancestor_consumer.clone(),
        )
        .expect("parent connection ownership");
    let task_runtime = test_task_runtime();
    let entity = cx.new(|cx| {
        WorkspaceRuntimeEntity::new(
            ssh_registry.clone(),
            node_router,
            task_runtime,
            true,
            ReconnectTiming::default(),
            3,
            cx,
        )
    });

    entity.update(cx, |entity, _cx| {
        entity.reset_node_connection(&child_id);
    });

    assert!(ssh_registry.get(&child_connection_id).is_none());
    let parent_info = ssh_registry
        .get(&parent_connection_id)
        .expect("shared parent connection remains registered")
        .info();
    assert!(parent_info.consumers.contains(&parent_consumer));
    assert!(!parent_info.consumers.contains(&ancestor_consumer));
}

#[gpui::test]
fn connection_chain_reset_does_not_publish_stale_disconnect(cx: &mut TestAppContext) {
    let ssh_registry = SshConnectionRegistry::new(ConnectionPoolConfig::default());
    let node_router = NodeRouter::new(ssh_registry.clone());
    let node_id = NodeId::new("node-a");
    node_router.upsert_node(node_id.clone(), SshConfig::default());
    let (_, node_event_rx) = node_router.emitter().subscribe_bounded(8);
    let task_runtime = test_task_runtime();
    let entity = cx.new(|cx| {
        WorkspaceRuntimeEntity::new(
            ssh_registry,
            node_router,
            task_runtime,
            true,
            ReconnectTiming::default(),
            3,
            cx,
        )
    });

    entity.update(cx, |entity, _cx| {
        entity.reset_node_connection(&node_id);
    });

    assert!(matches!(
        node_event_rx.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));
}

#[gpui::test]
fn grace_recovery_marks_only_connections_with_physical_transport_ready(cx: &mut TestAppContext) {
    let ssh_registry = SshConnectionRegistry::new(ConnectionPoolConfig::default());
    let node_runtime_store = NodeRuntimeStore::default();
    let root_id = NodeId::new("root");
    let child_id = NodeId::new("child");
    let root_config = SshConfig {
        host: "root.example".to_string(),
        ..SshConfig::default()
    };
    let child_config = SshConfig {
        host: "child.example".to_string(),
        ..SshConfig::default()
    };
    node_runtime_store.upsert_node(root_id.clone(), root_config.clone());
    node_runtime_store
        .upsert_child_node(root_id.clone(), child_id.clone(), child_config.clone())
        .expect("child runtime node");
    let node_router = NodeRouter::with_runtime_store(ssh_registry.clone(), node_runtime_store);
    let root_connection = ssh_registry.acquire(
        root_config,
        ConnectionConsumer::NodeRouter(root_id.0.clone()),
    );
    let root_connection_id = root_connection.connection_id().to_string();
    root_connection.set_physical(Arc::new(()));
    node_router
        .bind_connection(&root_id, root_connection_id.clone())
        .expect("root connection binding");
    let child_connection = ssh_registry.acquire(
        child_config,
        ConnectionConsumer::NodeRouter(child_id.0.clone()),
    );
    let child_connection_id = child_connection.connection_id().to_string();
    node_router
        .bind_connection(&child_id, child_connection_id.clone())
        .expect("child connection binding");
    let _ = ssh_registry.mark_state_without_event(&root_connection_id, ConnectionState::LinkDown);
    let _ = ssh_registry.mark_state_without_event(&child_connection_id, ConnectionState::LinkDown);
    let task_runtime = test_task_runtime();
    let entity = cx.new(|cx| {
        WorkspaceRuntimeEntity::new(
            ssh_registry.clone(),
            node_router,
            task_runtime,
            true,
            ReconnectTiming::default(),
            3,
            cx,
        )
    });

    entity.update(cx, |entity, _cx| {
        let recovered_node_ids = entity.apply_grace_recovery(
            &root_id,
            &root_connection_id,
            vec![(child_id.clone(), child_connection_id.clone())],
        );
        assert_eq!(recovered_node_ids, vec![root_id.clone()]);
        assert_eq!(
            entity
                .node_router
                .node_state(&root_id)
                .expect("root runtime state")
                .state
                .readiness,
            NodeReadiness::Ready
        );
        assert_ne!(
            entity
                .node_router
                .node_state(&child_id)
                .expect("child runtime state")
                .state
                .readiness,
            NodeReadiness::Ready
        );
        let job = entity.start_reconnect_job(&root_id, "Root".into(), ReconnectSnapshot::default());
        entity
            .reconnect_orchestrator
            .schedule_retry(&root_id.0)
            .unwrap();
        entity.schedule_reconnect_action(
            ReconnectScheduleAction::RetryNodeConnect {
                node_id: root_id.clone(),
                job_id: job.job_id.clone(),
            },
            Duration::ZERO,
            _cx,
        );
    });
    cx.run_until_parked();
    entity.update(cx,|entity,cx|{
        assert!(entity.take_runtime_effects(cx).into_iter().any(|effect|matches!(effect,WorkspaceRuntimeEffect::ReconnectRecoveredBeforeRetry{node_id,job_id} if node_id==root_id && entity.reconnect_job_is_current(&node_id,&job_id))));
        assert_eq!(entity.reconnect_active_progress(&root_id).unwrap().status,ReconnectPhase::SshConnect);
        entity.apply_grace_expiration(&root_connection_id);
    });

    assert_eq!(
        ssh_registry
            .get(&root_connection_id)
            .expect("root connection")
            .state(),
        ConnectionState::LinkDown
    );
    assert_eq!(
        ssh_registry
            .get(&child_connection_id)
            .expect("child connection")
            .state(),
        ConnectionState::LinkDown
    );
}

#[gpui::test]
fn node_event_delivery_filters_stale_generations_inside_entity(cx: &mut TestAppContext) {
    let ssh_registry = SshConnectionRegistry::new(ConnectionPoolConfig::default());
    let node_event_emitter = NodeEventEmitter::default();
    let entity_emitter = node_event_emitter.clone();
    let node_router = NodeRouter::with_runtime_store_and_emitter(
        ssh_registry.clone(),
        NodeRuntimeStore::default(),
        entity_emitter,
    );
    let task_runtime = test_task_runtime();
    let entity = cx.new(|cx| {
        WorkspaceRuntimeEntity::new(
            ssh_registry,
            node_router,
            task_runtime,
            true,
            ReconnectTiming::default(),
            3,
            cx,
        )
    });
    let node_events_ready = Arc::new(AtomicBool::new(false));
    let node_events_ready_flag = node_events_ready.clone();
    let _event_subscription = entity.update(cx, |_, cx| {
        cx.subscribe(&entity, move |_, _, event: &WorkspaceRuntimeEvent, _cx| {
            if *event == WorkspaceRuntimeEvent::EffectsReady {
                node_events_ready_flag.store(true, Ordering::Release);
            }
        })
    });

    node_event_emitter.emit(NodeStateEvent::ConnectionStateChanged {
        retired_connection_id: None,
        node_id: "node-a".to_string(),
        generation: 2,
        state: NodeReadiness::Ready,
        reason: String::new(),
    });
    node_event_emitter.emit(NodeStateEvent::SftpReady {
        node_id: "node-a".to_string(),
        generation: 1,
        ready: true,
        cwd: Some("/tmp".to_string()),
    });
    node_event_emitter.emit(NodeStateEvent::TerminalEndpointChanged {
        node_id: "node-a".to_string(),
        generation: 3,
        available: true,
    });

    cx.run_until_parked();
    assert!(node_events_ready.load(Ordering::Acquire));

    entity.update(cx, |entity, cx| {
        let events = entity
            .take_runtime_effects(cx)
            .into_iter()
            .filter_map(|effect| match effect {
                WorkspaceRuntimeEffect::Node(effect) => Some(effect),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(events.len(), 2);
        assert!(matches!(
            events.first(),
            Some(NodeRuntimeEffect::ConnectionStateChanged { .. })
        ));
        assert!(matches!(
            events.last(),
            Some(NodeRuntimeEffect::TerminalEndpointChanged)
        ));
        assert_eq!(
            entity.node_event_generations.get(&NodeId::new("node-a")),
            Some(&3)
        );
    });
}

#[gpui::test]
fn connection_status_reducer_updates_runtime_before_emitting_ui_effect(cx: &mut TestAppContext) {
    let ssh_registry = SshConnectionRegistry::new(ConnectionPoolConfig::default());
    let node_router = NodeRouter::new(ssh_registry.clone());
    let node_id = NodeId::new("node-a");
    let config = SshConfig::default();
    node_router.upsert_node(node_id.clone(), config.clone());
    let connection =
        ssh_registry.acquire(config, ConnectionConsumer::NodeRouter(node_id.0.clone()));
    let connection_id = connection.connection_id().to_string();
    node_router
        .bind_connection(&node_id, connection_id.clone())
        .expect("bind node connection");
    let _ = ssh_registry.mark_state_without_event(&connection_id, ConnectionState::LinkDown);
    let task_runtime = test_task_runtime();
    let entity = cx.new(|cx| {
        WorkspaceRuntimeEntity::new(
            ssh_registry,
            node_router,
            task_runtime,
            true,
            ReconnectTiming::default(),
            3,
            cx,
        )
    });

    entity.update(cx, |entity, _cx| {
        let effect = entity
            .reduce_node_event(NodeStateEvent::ConnectionStatusChanged {
                connection_id: connection_id.clone(),
                status: "link_down".to_string(),
                affected_children: Vec::new(),
                timestamp: 0,
            })
            .expect("typed connection status effect");
        assert!(matches!(
            effect,
            NodeRuntimeEffect::ConnectionStatusChanged {
                node_id: effect_node_id,
                state: NodeReadiness::Error,
                ..
            } if effect_node_id == node_id
        ));
        assert_eq!(
            entity
                .node_router
                .node_runtime_snapshot(&node_id)
                .expect("runtime snapshot")
                .state
                .readiness,
            NodeReadiness::Error
        );
    });
}

#[gpui::test]
fn reconnect_debounce_selects_minimal_runtime_subtrees(cx: &mut TestAppContext) {
    let ssh_registry = SshConnectionRegistry::new(ConnectionPoolConfig::default());
    let node_runtime_store = NodeRuntimeStore::default();
    let root = NodeId::new("root");
    let child = NodeId::new("child");
    node_runtime_store.upsert_node(root.clone(), SshConfig::default());
    node_runtime_store
        .upsert_child_node(root.clone(), child.clone(), SshConfig::default())
        .unwrap();
    let node_router = NodeRouter::with_runtime_store(ssh_registry.clone(), node_runtime_store);
    let task_runtime = test_task_runtime();
    let entity = cx.new(|cx| {
        WorkspaceRuntimeEntity::new(
            ssh_registry,
            node_router,
            task_runtime,
            true,
            ReconnectTiming::default(),
            3,
            cx,
        )
    });

    entity.update(cx, |entity, cx| {
        entity.pending_reconnect_node_ids.insert(child);
        entity.pending_reconnect_node_ids.insert(root.clone());
        entity.reconnect_debounce_generation = 7;
        entity.flush_reconnect_roots(6, cx);
        assert!(entity.runtime_effects.is_empty());
        entity.flush_reconnect_roots(7, cx);
        assert!(matches!(
            entity.take_runtime_effects(cx).as_slice(),
            [WorkspaceRuntimeEffect::StartReconnectRoot { node_id }] if node_id == &root
        ));
    });
}

#[gpui::test]
fn disabling_reconnect_clears_pending_debounce_state(cx: &mut TestAppContext) {
    let entity = test_runtime_entity(cx);
    entity.update(cx, |entity, cx| {
        entity.queue_reconnect_root(NodeId::new("node-a"), cx);
        let scheduled_generation = entity.reconnect_debounce_generation;
        assert!(!entity.pending_reconnect_node_ids.is_empty());
        assert!(entity.reconnect_debounce_task.is_some());

        entity.configure_reconnect(false, ReconnectTiming::default(), 3, cx);

        assert!(entity.pending_reconnect_node_ids.is_empty());
        assert!(entity.reconnect_debounce_task.is_none());
        assert!(entity.reconnect_debounce_generation > scheduled_generation);
    });
}

#[gpui::test]
fn reconnect_pipeline_limits_parallel_roots_and_wakes_waiters_in_order(cx: &mut TestAppContext) {
    let entity = test_runtime_entity(cx);
    entity.update(cx, |entity, cx| {
        entity.reconnect_enabled = true;
        let active: Vec<_> = (0..RECONNECT_PARALLELISM)
            .map(|n| NodeId::new(format!("root-{n}")))
            .collect();
        for id in &active {
            assert_eq!(
                entity.claim_reconnect_pipeline(id, None),
                ReconnectPipelineClaim::Acquired
            );
        }
        let first = NodeId::new("first");
        let second = NodeId::new("second");
        for id in [&first, &first, &second] {
            assert_eq!(
                entity.claim_reconnect_pipeline(id, None),
                ReconnectPipelineClaim::Requeued
            );
        }
        entity.release_reconnect_pipeline(&active[0], cx);
        entity.release_reconnect_pipeline(&active[1], cx);
        let resumed = entity
            .take_runtime_effects(cx)
            .into_iter()
            .filter_map(|effect| match effect {
                WorkspaceRuntimeEffect::StartReconnectPipeline { node_id } => Some(node_id),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(resumed, [first, second]);
    });
}

#[gpui::test]
fn reconnect_completion_fifo_and_cancellation_preserve_owned_work(cx: &mut TestAppContext) {
    let entity = test_runtime_entity(cx);
    entity.update(cx, |entity, cx| {
        let active_node_id = NodeId::new("node-a");
        let child_node_id = NodeId::new("node-b");
        entity.remember_ide_restore_transfer_count(active_node_id.clone(), 3);
        entity.complete_forward_restore(&active_node_id, 2);
        assert_eq!(
            entity.complete_reconnect_restore_counts(&active_node_id),
            (2, 3)
        );
        assert_eq!(
            entity.complete_reconnect_restore_counts(&active_node_id),
            (0, 0)
        );
        assert_eq!(
            entity.claim_reconnect_pipeline(&active_node_id, None),
            ReconnectPipelineClaim::Acquired
        );
        let other = NodeId::new("other");
        let sibling = NodeId::new("sibling");
        entity.replace_reconnect_cascade(&active_node_id, [child_node_id.clone()]);
        entity.replace_reconnect_cascade(&other, [sibling.clone()]);
        let generation = entity.reconnect_cascade_generation;
        assert!(
            entity
                .take_next_reconnect_cascade_node(generation)
                .is_none()
        );
        entity.schedule_next_reconnect_cascade(&other, cx);
        assert_eq!(
            entity
                .take_next_reconnect_cascade_node(generation)
                .map(|(id, _)| id),
            Some(sibling.clone())
        );
        entity.schedule_next_reconnect_cascade(&active_node_id, cx);
        assert_eq!(
            entity
                .take_next_reconnect_cascade_node(generation)
                .map(|(id, _)| id),
            Some(child_node_id.clone())
        );
        entity.schedule_next_reconnect_cascade(&sibling, cx);
        entity.take_runtime_effects(cx);
        entity.replace_reconnect_cascade(
            &active_node_id,
            [active_node_id.clone(), child_node_id.clone()],
        );
        entity
            .runtime_effects
            .push_back(WorkspaceRuntimeEffect::ContinueConnectionChain {
                node_id: child_node_id.clone(),
            });
        let grace_probe_task = entity.task_runtime.spawn(std::future::pending::<()>());
        entity.reconnect_grace_probe_tasks.insert(
            active_node_id.clone(),
            ("grace-job".to_string(), grace_probe_task.abort_handle()),
        );
        let cancellation = entity.begin_forward_restore(&active_node_id);
        entity.remember_ide_restore_transfer_count(active_node_id.clone(), 4);
        assert!(cancellation.load(Ordering::Acquire));

        entity.cancel_queued_reconnects(&[active_node_id.clone(), child_node_id], cx);

        assert!(entity.reconnect_roots.is_empty());
        assert!(entity.pending_reconnect_cascade_nodes.is_empty());
        assert!(entity.runtime_effects.is_empty());
        assert!(
            !entity
                .reconnect_grace_probe_tasks
                .contains_key(&active_node_id)
        );
        assert!(!cancellation.load(Ordering::Acquire));
        assert_eq!(
            entity.complete_reconnect_restore_counts(&active_node_id),
            (0, 0)
        );
    });
}

#[gpui::test]
fn reconnect_cascade_holds_the_jump_until_the_remaining_child_takes_over(cx: &mut TestAppContext) {
    let entity = test_runtime_entity(cx);
    let jump = NodeId::new("jump");
    let cancelled = NodeId::new("cancelled-child");
    let child = NodeId::new("child");
    let delay = Duration::from_millis(100);
    let (registry, runtime, connection_id) = entity.update(cx, |entity, cx| {
        let router = &entity.node_router;
        let registry = entity.ssh_registry.clone();
        registry.set_task_runtime(entity.task_runtime.handle().clone());
        registry.set_idle_timeout(Some(Duration::ZERO));
        let config = SshConfig::default();
        router.upsert_node(jump.clone(), config.clone());
        for target in [&cancelled, &child] {
            router
                .runtime_store()
                .upsert_child_node(jump.clone(), target.clone(), config.clone())
                .unwrap();
        }
        entity.replace_reconnect_cascade(&jump, [cancelled.clone(), child.clone()]);
        let handle = registry.acquire(config, ConnectionConsumer::NodeRouter(jump.0.clone()));
        handle.set_physical(Arc::new(()));
        let id = handle.connection_id();
        registry.mark_state(id, ConnectionState::Active);
        let attempt_id = register_test_node_transport_attempt(entity, &jump, id);
        let delivery = entity.reduce_reconnect_worker_result(
            ReconnectWorkerResult::NodeConnected {
                node_id: jump.clone(),
                connection_id: id.to_owned(),
                attempt_id,
                job_id: None,
            },
            cx,
        );
        assert!(matches!(
            delivery,
            Some(ReconnectRuntimeEffect::NodeConnected { .. })
        ));
        entity.schedule_next_reconnect_cascade(&NodeId::new("unrelated"), cx);
        drop(delivery);
        (registry, entity.task_runtime.clone(), id.to_owned())
    });
    cx.executor().advance_clock(delay);
    cx.run_until_parked();
    entity.update(cx, |entity, cx| {
        assert!(
            !entity
                .take_runtime_effects(cx)
                .iter()
                .any(|effect| matches!(
                    effect,
                    WorkspaceRuntimeEffect::ContinueReconnectCascade { .. }
                ))
        );
        entity.schedule_next_reconnect_cascade(&jump, cx);
        entity.disconnect_node_runtime_subtree(&cancelled, cx);
    });
    runtime.block_on(tokio::task::yield_now());
    cx.executor().advance_clock(delay);
    cx.run_until_parked();
    let ancestor = entity.update(cx, |entity, cx| {
        let generation = entity
            .take_runtime_effects(cx)
            .into_iter()
            .find_map(|effect| match effect {
                WorkspaceRuntimeEffect::ContinueReconnectCascade { generation } => Some(generation),
                _ => None,
            })
            .expect("the remaining child receives the delayed continuation");
        let (target, handoff) = entity.take_next_reconnect_cascade_node(generation).unwrap();
        assert_eq!(target, child);
        let parent = entity.node_router.resolve_connection_now(&jump).unwrap();
        assert_eq!(parent.connection_id, connection_id);
        let ancestor = registry
            .lease_consumer(
                &parent.connection_id,
                ConnectionConsumer::NodeRouter("child:ancestor".into()),
            )
            .unwrap();
        drop(handoff);
        ancestor
    });
    assert_eq!(ancestor.handle().state(), ConnectionState::Active);
    drop(ancestor);
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(2), async {
            while registry.get(&connection_id).is_some() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the jump retires after its last child releases it");
    });
}

#[gpui::test]
fn delayed_reconnect_actions_emit_without_worker_delivery(cx: &mut TestAppContext) {
    let entity = test_runtime_entity(cx);
    let schedule_event_seen = Arc::new(AtomicBool::new(false));
    let schedule_event_flag = schedule_event_seen.clone();
    let _event_subscription = entity.update(cx, |_, cx| {
        cx.subscribe(&entity, move |_, _, event: &WorkspaceRuntimeEvent, _cx| {
            if *event == WorkspaceRuntimeEvent::EffectsReady {
                schedule_event_flag.store(true, Ordering::Release);
            }
        })
    });
    entity.update(cx, |entity, cx| {
        entity.schedule_reconnect_action(
            ReconnectScheduleAction::ContinueConnectionChain {
                node_id: NodeId::new("node-a"),
            },
            Duration::ZERO,
            cx,
        );
        entity.schedule_reconnect_action(
            ReconnectScheduleAction::StartReconnectPipeline {
                node_id: NodeId::new("cancelled"),
                expected_connection_id: None,
            },
            Duration::ZERO,
            cx,
        );
        entity.clear_reconnect_queue();
    });

    cx.run_until_parked();

    entity.update(cx, |entity, cx| {
        assert!(matches!(
            entity.take_runtime_effects(cx).as_slice(),
            [WorkspaceRuntimeEffect::ContinueConnectionChain { .. }]
        ));
    });
    assert!(schedule_event_seen.load(Ordering::Acquire));
}

#[gpui::test]
fn reconnect_transfer_resume_state_deduplicates_and_completes(cx: &mut TestAppContext) {
    let entity = test_runtime_entity(cx);
    entity.update(cx, |entity, _cx| {
        let reconnect_node_id = NodeId::new("root");
        let transfer_node_id = NodeId::new("child");
        let requests = entity.begin_reconnect_transfer_resumes(
            &reconnect_node_id,
            [
                (transfer_node_id.clone(), "transfer-a".to_string()),
                (transfer_node_id.clone(), "transfer-a".to_string()),
                (transfer_node_id.clone(), "transfer-b".to_string()),
            ],
        );
        assert_eq!(requests.len(), 2);
        assert!(
            entity
                .finish_reconnect_transfer_resume(
                    &reconnect_node_id,
                    &reconnect_node_id,
                    "transfer-a",
                    None,
                    true
                )
                .is_empty()
        );
        assert!(
            entity
                .finish_reconnect_transfer_resume(
                    &reconnect_node_id,
                    &transfer_node_id,
                    "transfer-a",
                    Some(99),
                    true
                )
                .is_empty()
        );
        assert!(
            entity
                .finish_reconnect_transfer_resume(
                    &reconnect_node_id,
                    &transfer_node_id,
                    "transfer-a",
                    None,
                    true
                )
                .is_empty()
        );
        assert_eq!(
            entity.finish_reconnect_transfer_resume(
                &reconnect_node_id,
                &transfer_node_id,
                "transfer-b",
                None,
                false
            ),
            vec![ReconnectTransferResumeCompletion {
                node_id: reconnect_node_id,
                resumed: 1,
            }]
        );
    });
}
