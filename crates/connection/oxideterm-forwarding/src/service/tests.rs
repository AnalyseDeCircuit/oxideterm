// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::ForwardEvent;
use oxideterm_ssh::ConnectionState;

#[test]
fn saved_rules_remain_visible_without_a_runtime_manager() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("forwards.json");
    let store = crate::SavedForwardStore::load(&path).unwrap();
    let mut rule = ForwardRule::local("127.0.0.1", 8080, "localhost", 80);
    rule.id = "saved-rule".into();
    store
        .sync_persisted_forward_rule(
            &rule.id,
            "old-session",
            Some("saved-host".into()),
            rule.clone(),
        )
        .unwrap();
    let mut service = ForwardingRuntimeService::test_fixture();
    service.registry =
        ForwardingRegistry::new_with_store(crate::SavedForwardStore::load(&path).unwrap());
    let node = NodeId::new("new-node");
    service.node_router.upsert_node_with_origin(
        node.clone(),
        oxideterm_ssh::SshConfig::default(),
        oxideterm_ssh::NodeOrigin::Restored {
            saved_connection_id: "saved-host".into(),
        },
    );
    rule.status = ForwardStatus::Stopped;
    assert!(service.snapshot_for_node(&node).names.is_empty());
    service
        .registry
        .saved_store()
        .unwrap()
        .update_tunnel_profile(
            &rule.id,
            crate::SshTunnelProfile {
                name: "PROD MySQL".into(),
                group: None,
                connect_on_startup: false,
            },
        )
        .unwrap();
    let snapshot = service.snapshot_for_node(&node);
    assert_eq!(
        snapshot.names,
        HashMap::from([(rule.id.clone(), "PROD MySQL".into())])
    );
    assert_eq!(snapshot.rules, vec![rule]);
    assert!(
        service
            .snapshot_for_node(&NodeId::new("other-node"))
            .rules
            .is_empty()
    );
}

#[test]
fn reused_session_id_cannot_restore_another_hosts_listener() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("forwards.json");
    let reused = NodeId::new("ssh-1");
    let rule = ForwardRule::dynamic("127.0.0.1", 0);
    {
        let store = crate::SavedForwardStore::load(&path).unwrap();
        store
            .sync_persisted_forward_rule(
                &rule.id,
                &ForwardingRuntimeService::session_id_for_node(&reused),
                Some("saved-a".into()),
                rule.clone(),
            )
            .unwrap();
        store.update_auto_start(&rule.id, true).unwrap();
    }
    let ssh = SshConnectionRegistry::default();
    let service = ForwardingRuntimeService::test_fixture_with_registries(
        ForwardingRegistry::new_with_store(crate::SavedForwardStore::load(&path).unwrap()),
        ssh.clone(),
    );
    let config = |host: &str| oxideterm_ssh::SshConfig {
        host: host.into(),
        ..Default::default()
    };
    service
        .node_router
        .upsert_node(reused.clone(), config("b.invalid"));
    let saved = service
        .node_router
        .expand_manual_preset("saved-a", vec![config("jump.invalid")], config("a.invalid"))
        .unwrap();
    let temporary = || {
        service
            .node_router
            .expand_temporary_chain(vec![config("jump.invalid")], config("a.invalid"))
            .unwrap()
    };
    let first = temporary();
    let second = temporary();
    assert_ne!(first.target_node_id, second.target_node_id);
    for (node, expected) in [
        (reused, vec![]),
        (saved.path_node_ids[0].clone(), vec![]),
        (first.target_node_id, vec![]),
        (second.target_node_id, vec![]),
        (saved.target_node_id, vec![rule.id.clone()]),
    ] {
        let config = service
            .node_router
            .node_runtime_snapshot(&node)
            .unwrap()
            .config;
        let owner = service.saved_owner_for_node(&node);
        let host = config.host.clone();
        let handle = ssh.acquire(
            config.clone(),
            ConnectionConsumer::NodeRouter(node.0.clone()),
        );
        handle.set_physical(Arc::new(()));
        ssh.mark_state(handle.connection_id(), ConnectionState::Active)
            .unwrap();
        assert_eq!(
            service
                .snapshot_for_node(&node)
                .rules
                .into_iter()
                .map(|r| r.id)
                .collect::<Vec<_>>(),
            expected,
            "{host} offline rules"
        );
        service
            .node_router
            .bind_connection(&node, handle.connection_id())
            .unwrap();
        assert_eq!(
            service.node_has_restorable_rules(&node),
            !expected.is_empty()
        );
        service.task_runtime.block_on(async {
            let (manager, _lease) = service
                .manager_for_node_async(&node, owner.as_deref())
                .await
                .unwrap();
            let running = manager
                .list_forwards()
                .into_iter()
                .filter(|r| r.status == ForwardStatus::Active)
                .map(|r| r.id)
                .collect::<Vec<_>>();
            assert_eq!(running, expected, "{host} active listeners");
            manager.stop_all().await;
        });
    }
}

#[test]
fn single_channel_nodes_reject_forwarding_before_connection_acquisition() {
    let service = ForwardingRuntimeService::test_fixture();
    let node_id = NodeId::new("single-channel-node");
    service.node_router.upsert_node(
        node_id.clone(),
        oxideterm_ssh::SshConfig {
            ssh_channel_strategy: oxideterm_connections::SshChannelStrategy::DedicatedPerConsumer,
            ..oxideterm_ssh::SshConfig::default()
        },
    );

    let result = service
        .task_runtime
        .block_on(service.manager_for_node_async(&node_id, None));

    assert_eq!(
        result.err().as_deref(),
        Some("single-channel forwarding unavailable")
    );
}

#[test]
fn offline_rule_edits_are_durable_and_report_save_failures() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("forwards.json");
    let mut service = ForwardingRuntimeService::test_fixture();
    service.registry =
        ForwardingRegistry::new_with_store(crate::SavedForwardStore::load(&path).unwrap());
    let node = NodeId::new("offline-node");
    service.node_router.upsert_node_with_origin(
        node.clone(),
        oxideterm_ssh::SshConfig::default(),
        oxideterm_ssh::NodeOrigin::Restored {
            saved_connection_id: "saved-host".into(),
        },
    );
    let mut rule = ForwardRule::local("127.0.0.1", 8080, "localhost", 80);
    rule.id = "offline-rule".into();
    let run = |operation| {
        let result = service.task_runtime.block_on(service.execute_operation(
            node.clone(),
            Some("saved-host".into()),
            operation,
            None,
        ));
        result.unwrap();
    };
    run(ForwardingRuntimeOperation::Save { rule: rule.clone() });
    run(ForwardingRuntimeOperation::Update {
        forward_id: rule.id.clone(),
        update: ForwardUpdate {
            target_port: Some(443),
            ..Default::default()
        },
    });
    rule.target_port = 443;
    rule.status = ForwardStatus::Stopped;
    let reloaded = crate::SavedForwardStore::load(&path).unwrap();
    assert_eq!(reloaded.load_owned_forwards("saved-host")[0].rule, rule);
    service.registry.update_auto_start(&rule.id, true).unwrap();
    run(ForwardingRuntimeOperation::Stop {
        forward_id: rule.id.clone(),
    });
    assert!(
        !crate::SavedForwardStore::load(&path)
            .unwrap()
            .load_owned_forwards("saved-host")[0]
            .auto_start
    );
    run(ForwardingRuntimeOperation::Delete {
        forward_id: rule.id.clone(),
    });
    service.request_forward_stop(&rule.id, true);
    assert!(
        !service
            .persist_started_rule(
                &ForwardingRuntimeService::session_id_for_node(&node),
                Some("saved-host".into()),
                rule.clone(),
            )
            .unwrap()
    );
    assert!(
        crate::SavedForwardStore::load(&path)
            .unwrap()
            .load_owned_forwards("saved-host")
            .is_empty()
    );
    assert!(service.node_router.connection_id_for_node(&node).is_none());

    let blocked_parent = dir.path().join("blocked");
    service.registry = ForwardingRegistry::new_with_store(
        crate::SavedForwardStore::load(blocked_parent.join("forwards.json")).unwrap(),
    );
    std::fs::write(&blocked_parent, "not a directory").unwrap();
    let result = service.task_runtime.block_on(service.execute_operation(
        node.clone(),
        Some("saved-host".into()),
        ForwardingRuntimeOperation::Save { rule },
        None,
    ));
    assert!(
        result.is_err(),
        "failed durable save must reach the UI error path"
    );
    assert!(service.snapshot_for_node(&node).rules.is_empty());
}

#[test]
fn stop_and_delete_during_initial_restore_do_not_reopen_saved_listeners() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::SavedForwardStore::load(dir.path().join("forwards.json")).unwrap();
    let node = NodeId::new("restoring-node");
    let session = ForwardingRuntimeService::session_id_for_node(&node);
    for id in ["keep", "stop", "delete"] {
        let mut rule = ForwardRule::dynamic("127.0.0.1", 0);
        rule.id = id.into();
        store
            .sync_persisted_forward_rule(id, &session, Some("host".into()), rule)
            .unwrap();
        store.update_auto_start(id, true).unwrap();
    }
    let (events, first_status) = std::sync::mpsc::channel();
    let (resume, resumed) = std::sync::mpsc::channel();
    let resumed = Mutex::new(Some(resumed));
    let delivery = crate::ForwardEventDeliverySender::with_wake(
        events,
        Arc::new(move || {
            // Pause after reading the snapshot and starting the first real listener.
            if let Some(resumed) = resumed.lock().unwrap().take() {
                resumed.recv_timeout(Duration::from_secs(5)).unwrap();
            }
        }),
    );
    let ssh = SshConnectionRegistry::default();
    let service = ForwardingRuntimeService::test_fixture_with_registries(
        ForwardingRegistry::new_with_event_delivery_and_store(delivery, store),
        ssh.clone(),
    );
    let config = oxideterm_ssh::SshConfig::default();
    let handle = ssh.acquire(
        config.clone(),
        ConnectionConsumer::NodeRouter(node.0.clone()),
    );
    handle.set_physical(Arc::new(()));
    ssh.mark_state(handle.connection_id(), ConnectionState::Active)
        .unwrap();
    service.node_router.upsert_node_with_origin(
        node.clone(),
        config,
        oxideterm_ssh::NodeOrigin::Restored {
            saved_connection_id: "host".into(),
        },
    );
    service
        .node_router
        .bind_connection(&node, handle.connection_id())
        .unwrap();
    let restore_runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    std::thread::scope(|scope| {
        let restore = scope.spawn(|| {
            restore_runtime
                .block_on(service.manager_for_node_async(&node, Some("host")))
                .unwrap()
        });
        let first = first_status.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(
            matches!(first, ForwardEvent::StatusChanged { forward_id, status: ForwardStatus::Active, .. } if forward_id == "keep")
        );
        for operation in [
            ForwardingRuntimeOperation::Stop {
                forward_id: "stop".into(),
            },
            ForwardingRuntimeOperation::Delete {
                forward_id: "delete".into(),
            },
        ] {
            let (tx, rx) = delivery::ActiveDeliverySender::channel();
            let wake = tx.wake();
            service.submit_operation(
                TabId(1),
                node.clone(),
                Some("host".into()),
                "",
                false,
                operation,
                tx,
            );
            service.task_runtime.block_on(wake.wait());
            assert!(matches!(
                rx.try_recv().unwrap(),
                ForwardingWorkerResult::Operation { result: Ok(()), .. }
            ));
        }
        resume.send(()).unwrap();
        let (manager, _operation) = restore.join().unwrap();
        assert_eq!(manager.active_forward_count(), 1);
        let rows: Vec<_> = service
            .snapshot_for_node(&node)
            .rules
            .into_iter()
            .map(|rule| (rule.id, rule.status))
            .collect();
        assert_eq!(
            rows,
            [
                ("keep".into(), ForwardStatus::Active),
                ("stop".into(), ForwardStatus::Stopped)
            ]
        );
    });
}

#[test]
fn mcp_port_change_preserves_a_later_stop_or_delete() {
    use std::net::TcpListener;

    let ssh = SshConnectionRegistry::default();
    let router = NodeRouter::new(ssh.clone());
    let node = NodeId::new("edit-forward");
    let config = oxideterm_ssh::SshConfig::default();
    let handle = ssh.acquire(
        config.clone(),
        ConnectionConsumer::NodeRouter(node.0.clone()),
    );
    handle.set_physical(Arc::new(()));
    ssh.mark_state(handle.connection_id(), ConnectionState::Active)
        .unwrap();
    router.upsert_node(node.clone(), config);
    router
        .bind_connection(&node, handle.connection_id())
        .unwrap();
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .max_blocking_threads(1)
            .enable_all()
            .build()
            .unwrap(),
    );
    let (events, changes) = std::sync::mpsc::channel();
    let dir = tempfile::tempdir().unwrap();
    let store = crate::SavedForwardStore::load(dir.path().join("forwards.json")).unwrap();
    let service = ForwardingRuntimeService::new(
        ForwardingRegistry::new_with_event_sender_and_store(events, store),
        ssh,
        router,
        runtime.clone(),
        String::new(),
    );
    let occupied = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = occupied.local_addr().unwrap().port();
    // Cover both loopback families when localhost resolves to IPv6 as well.
    let _ipv6 = TcpListener::bind(("::1", port)).ok();
    runtime.block_on(async {
            for (intent, available) in [(None, false), (Some(false), false), (Some(true), false), (Some(false), true)] {
                let port = if available { TcpListener::bind(("127.0.0.1",0)).unwrap().local_addr().unwrap().port() } else { port };
                let original = service
                    .public_mcp_open_forward(
                        &node, Some("host"), ForwardRule::dynamic("127.0.0.1", 0), false, true,
                    )
                    .await
                    .unwrap()
                    .rule;
                // Hold Tokio's DNS worker so the new bind cannot finish before the user's command.
                let (resume, wait) = std::sync::mpsc::channel();
                let blocker = tokio::task::spawn_blocking(move || {
                    wait.recv_timeout(Duration::from_secs(10))
                });
                let edit = tokio::spawn({
                    let service = service.clone();
                    let node = node.clone();
                    let original = original.clone();
                    async move {
                        let update = ForwardUpdate {
                            bind_address: Some("localhost".into()),
                            bind_port: Some(port),
                            ..Default::default()
                        };
                        service
                            .public_mcp_change_forward(&node, Some("host"), &original.id, &original, update, true)
                            .await
                    }
                });
                tokio::time::timeout(Duration::from_secs(3), async {
                    loop {
                        let stopped = changes.try_iter().any(|event| matches!(
                            event,
                            ForwardEvent::StatusChanged { forward_id, status: ForwardStatus::Stopped, .. }
                                if forward_id == original.id
                        ));
                        if stopped {
                            break;
                        }
                        tokio::task::yield_now().await;
                    }
                })
                .await
                .unwrap();
                let manager = service.manager_for_node(&node).unwrap();
                assert!(!manager.has_rule(&original.id), "the changed listener is still binding");
                if let Some(delete) = intent {
                    service.stop_saved_tunnel(&original.id, service.request_forward_stop(&original.id, delete)).await.unwrap();
                }
                resume.send(()).unwrap();
                blocker.await.unwrap().unwrap();
                assert!(edit.await.unwrap().is_err());
                let row = manager.list_forwards().into_iter().find(|rule| rule.id == original.id);
                match intent {
                    None => {
                        assert_eq!(row.as_ref(), Some(&original));
                        assert!(std::net::TcpStream::connect(("127.0.0.1", original.bind_port)).is_ok());
                        service.stop_saved_tunnel(&original.id, service.request_forward_stop(&original.id, true)).await.unwrap();
                    }
                    Some(false) => {
                        let mut expected = original.clone();
                        expected.status = ForwardStatus::Stopped;
                        assert_eq!(row, Some(expected));
                        let persisted = service.registry.list_all_saved_forwards().into_iter().find(|saved| saved.id == original.id).unwrap();
                        assert_eq!(persisted.rule.bind_port, original.bind_port);
                        if available { TcpListener::bind(("127.0.0.1",port)).expect("the replacement port was released"); }
                    }
                    Some(true) => assert_eq!(row, None),
                }
                TcpListener::bind(("127.0.0.1", original.bind_port))
                    .expect("a failed edit cannot reopen the original listener");
            }
        });
}

#[allow(
    dead_code,
    reason = "The protocol tests also inspect direct TCP channel requests."
)]
mod ssh_peer {
    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/support/peer.rs"
    ));
}

#[test]
fn refused_desktop_stop_and_delete_allow_remote_listener_to_reconnect() {
    use oxideterm_ssh::{SshConfig, SshTransportClient};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let ssh = SshConnectionRegistry::default();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("forwards.json");
    let service = ForwardingRuntimeService::test_fixture_with_registries(
        ForwardingRegistry::new_with_store(crate::SavedForwardStore::load(&path).unwrap()),
        ssh.clone(),
    );
    service.task_runtime.block_on(async {
            let server = ssh_peer::start_forwarding_ssh_server().await;
            let mut config = SshConfig::password("127.0.0.1", server.port, "tester", "password");
            config.expected_host_key_fingerprint = Some(server.host_key_fingerprint.clone());
            let node = NodeId::new("remote-cancel");
            service
                .node_router
                .upsert_node(node.clone(), config.clone());
            let connect = || {
                SshTransportClient::new(config.clone()).connect_node_with_registry(
                    ssh.clone(),
                    ConnectionConsumer::NodeRouter(node.0.clone()),
                )
            };
            let first = connect().await.unwrap();
            service
                .node_router
                .bind_connection(&node, first.connection_id())
                .unwrap();
            let target = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .unwrap();
            let rule = service
                .public_mcp_open_forward(
                    &node,
                    Some("saved-host"),
                    ForwardRule::remote(
                        "127.0.0.1",
                        0,
                        "127.0.0.1",
                        target.local_addr().unwrap().port(),
                    ),
                    false,
                    true,
                )
                .await
                .unwrap()
                .rule;
            let manager = service.manager_for_node(&node).unwrap();
            // Pause the edit after its new listener was bound, before the service commits it.
            manager.stop_forward(&rule.id).await.unwrap();
            let port = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap().local_addr().unwrap().port();
            manager.update_forward(&rule.id, ForwardUpdate { bind_port: Some(port), ..Default::default() }).unwrap();
            let replacement = manager.restart_forward(&rule.id).await.unwrap();
            let stop = service.request_forward_stop(&rule.id, false);
            let (stopped, edited) = tokio::join!(biased;
                service.stop_saved_tunnel(&rule.id, stop),
                async {
                    assert!(!manager.has_rule(&rule.id), "the remote cancellation is awaiting its reply");
                    service.finish_mcp_forward_mutation(&node, Some("saved-host"), &manager, replacement, true, Some(&rule)).await
                }
            );
            stopped.unwrap();
            assert!(edited.is_err());
            let saved = crate::SavedForwardStore::load(&path).unwrap().load_owned_forwards("saved-host");
            assert_eq!(saved[0].rule.bind_port, rule.bind_port);
            let mut expected = rule.clone();
            expected.status = ForwardStatus::Stopped;
            assert_eq!(manager.list_forwards(), [expected]);
            service.public_mcp_restart_forward(&node, Some("saved-host"), &rule.id, true).await.unwrap();

            server.reject_remote_cancel.store(true, Ordering::SeqCst);
            let stop = service.request_forward_stop(&rule.id, false);
            let (stopped, deleted) = tokio::join!(biased;
                service.stop_saved_tunnel(&rule.id, stop),
                async {
                    assert!(!manager.has_rule(&rule.id), "delete is submitted before the stop reply");
                    let delete = service.request_forward_stop(&rule.id, true);
                    let operation = ForwardingRuntimeOperation::Delete { forward_id: rule.id.clone() };
                    service.execute_operation(node.clone(), None, operation, Some(delete)).await
                }
            );
            assert!(stopped.is_err() && deleted.is_err());
            server.reject_remote_cancel.store(false, Ordering::SeqCst);
            ssh.mark_state_without_event(first.connection_id(), ConnectionState::LinkDown);
            let second = connect().await.unwrap();
            service
                .node_router
                .bind_connection(&node, second.connection_id())
                .unwrap();
            service.restore_session_for_node(&node).await;
            let mut inbound = tokio::net::TcpStream::connect(("127.0.0.1", rule.bind_port))
                .await
                .expect("both failed commands must leave the rule eligible for restore");
            inbound.write_all(b"restored").await.unwrap();
            let received = tokio::time::timeout(Duration::from_secs(3), async {
                let (mut forwarded, _) = target.accept().await.unwrap();
                let mut bytes = [0; 8];
                forwarded.read_exact(&mut bytes).await.unwrap();
                bytes
            })
            .await
            .unwrap();
            assert_eq!(&received, b"restored");
            service
                .manager_for_node(&node)
                .unwrap()
                .delete_forward(&rule.id)
                .await
                .unwrap();
        });
}

#[test]
fn reconnect_restores_mcp_restart_but_not_a_rule_deleted_after_capture() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::SavedForwardStore::load(dir.path().join("forwards.json")).unwrap();
    let ssh = SshConnectionRegistry::default();
    let service = ForwardingRuntimeService::test_fixture_with_registries(
        ForwardingRegistry::new_with_store(store),
        ssh.clone(),
    );
    let node = NodeId::new("forward-reconnect");
    let config = oxideterm_ssh::SshConfig::default();
    let connection = ssh.acquire(
        config.clone(),
        ConnectionConsumer::NodeRouter(node.0.clone()),
    );
    connection.set_physical(Arc::new(()));
    ssh.mark_state(connection.connection_id(), ConnectionState::Active)
        .unwrap();
    service.node_router.upsert_node(node.clone(), config);
    service
        .node_router
        .bind_connection(&node, connection.connection_id())
        .unwrap();

    service.task_runtime.block_on(async {
        let create = |id: &str| {
            let mut rule = ForwardRule::dynamic("127.0.0.1", 0);
            rule.id = id.to_string();
            service.public_mcp_open_forward(&node, Some("host"), rule, false, true)
        };
        let keep = create("restart").await.unwrap().rule;
        ssh.set_idle_timeout(Some(Duration::ZERO));
        let (stopped, handoff) = service
            .public_mcp_stop_forward(&node, Some("host"), &keep.id)
            .await
            .unwrap();
        // The listener has released its lease; revocation may be delivered on a later turn.
        tokio::task::yield_now().await;
        assert_eq!(connection.state(), ConnectionState::Active);
        assert!(
            service
                .public_mcp_restore_forward_after_revocation(
                    &node,
                    Some("host"),
                    &keep,
                    &stopped,
                    Some(&handoff),
                    false,
                    true
                )
                .await
        );
        let remove = create("remove").await.unwrap().rule;
        let (tx, rx) = delivery::ActiveDeliverySender::channel();
        let wake = tx.wake();
        service.submit_operation(
            TabId(1),
            node.clone(),
            Some("host".into()),
            "",
            false,
            ForwardingRuntimeOperation::Stop {
                forward_id: keep.id.clone(),
            },
            tx,
        );
        wake.wait().await;
        assert!(matches!(
            rx.try_recv().unwrap(),
            ForwardingWorkerResult::Operation { result: Ok(()), .. }
        ));
        // A revoked stop cannot undo a later independent stop, even when the rules look identical.
        assert!(
            !service
                .public_mcp_restore_forward_after_revocation(
                    &node,
                    Some("host"),
                    &keep,
                    &stopped,
                    Some(&handoff),
                    false,
                    true
                )
                .await
        );
        drop(handoff);
        let occupied = std::net::TcpListener::bind(("127.0.0.1", keep.bind_port)).unwrap();
        assert!(
            service
                .public_mcp_restart_forward(&node, Some("host"), &keep.id, true)
                .await
                .is_err()
        );
        assert!(matches!(
            service.restore_block(&keep.id),
            Some(ForwardRestoreBlock::Stopped)
        ));
        drop(occupied);
        let restarted = service
            .public_mcp_restart_forward(&node, Some("host"), &keep.id, true)
            .await
            .unwrap();
        assert_eq!(restarted.rule.status, ForwardStatus::Active);

        let snapshot_reader = service.track_forward_restore();
        let rules = vec![
            reconnect_forward_rule_from_rule(restarted.rule),
            reconnect_forward_rule_from_rule(remove.clone()),
        ];
        assert!(
            service
                .public_mcp_remove_forward(&node, Some("host"), &remove.id, true)
                .await
                .unwrap()
        );
        let replacement = ssh.acquire(
            oxideterm_ssh::SshConfig {
                port: 2222,
                ..Default::default()
            },
            ConnectionConsumer::NodeRouter(node.0.clone()),
        );
        replacement.set_physical(Arc::new(()));
        ssh.mark_state(replacement.connection_id(), ConnectionState::Active)
            .unwrap();
        let reconnected = service
            .node_router
            .bind_established_connection(&node, replacement.connection_id())
            .unwrap();
        let (tx, rx) = delivery::ActiveDeliverySender::channel();
        let wake = tx.wake();
        service.submit_reconnect_restore(
            ReconnectForwardRestoreRequest {
                root_node_id: node.clone(),
                snapshots: vec![ReconnectForwardRuleSnapshot {
                    node_id: node.0.clone(),
                    rules,
                }],
                snapshot_reader,
                old_connection_ids_by_node: HashMap::new(),
                owner_connection_ids: HashMap::from([(node.0.clone(), Some("host".into()))]),
                cancellation: Arc::new(AtomicBool::new(true)),
                job_id: "reconnect".into(),
            },
            tx,
        );
        drop(reconnected);
        assert_eq!(replacement.state(), ConnectionState::Active);
        wake.wait().await;
        assert!(matches!(
            rx.try_recv().unwrap(),
            ForwardingWorkerResult::ReconnectRestore {
                restored: 1,
                result: PhaseResult::Ok,
                ..
            }
        ));
        let manager = service.manager_for_node(&node).unwrap();
        assert_eq!(
            manager.ssh_connection_handle().connection_id(),
            replacement.connection_id()
        );
        let active: Vec<_> = manager
            .list_forwards()
            .into_iter()
            .map(|rule| (rule.id, rule.status))
            .collect();
        assert_eq!(active, [(keep.id.clone(), ForwardStatus::Active)]);
        let saved: Vec<_> = crate::SavedForwardStore::load(dir.path().join("forwards.json"))
            .unwrap()
            .load_owned_forwards("host")
            .into_iter()
            .map(|item| item.id)
            .collect();
        assert_eq!(saved, [keep.id]);
        assert!(std::net::TcpListener::bind(("127.0.0.1", remove.bind_port)).is_ok());
        assert!(
            service.forward_intent(&remove.id).is_none(),
            "completed snapshots must release their deletion markers"
        );
    });
}

#[test]
fn forwarding_usage_tracks_listeners_across_shared_nodes_and_final_delete() {
    let ssh = SshConnectionRegistry::default();
    let (events, changes) = std::sync::mpsc::channel();
    let service = ForwardingRuntimeService::test_fixture_with_registries(
        ForwardingRegistry::new_with_event_sender(events),
        ssh.clone(),
    );
    let node = NodeId::new("a");
    let sibling = NodeId::new("b");
    let owner = ConnectionConsumer::NodeRouter(node.0.clone());
    let config = oxideterm_ssh::SshConfig::default();
    let handle = ssh.acquire(config.clone(), owner.clone());
    let connection = handle.connection_id();
    ssh.mark_state(connection, ConnectionState::Active).unwrap();
    service.node_router.upsert_node(node.clone(), config);
    service
        .node_router
        .bind_connection(&node, connection)
        .unwrap();
    service.task_runtime.block_on(async {
        // An empty restore must not even probe a transport or create a manager.
        // The pool entry has no transport, so a needless probe would mark it link-down.
        service.submit_session_restore(node.clone());
        tokio::task::yield_now().await;
        assert_eq!(handle.state(), ConnectionState::Active);
        assert!(service.manager_for_node(&node).is_none());
        let first = service.registry.register(
            ForwardingRuntimeService::session_id_for_node(&node),
            handle.clone(),
        );
        let second = service.registry.register(
            ForwardingRuntimeService::session_id_for_node(&sibling),
            handle.clone(),
        );
        let running = first
            .create_forward(ForwardRule::local("127.0.0.1", 0, "localhost", 80))
            .await
            .unwrap();
        let other = second
            .create_forward(ForwardRule::dynamic("127.0.0.1", 0))
            .await
            .unwrap();
        let collision = ForwardRule::dynamic("127.0.0.1", running.bind_port);
        assert!(second.create_forward(collision).await.is_err());
        let page = service.snapshot_for_node(&node);
        assert_eq!(
            page.stats_by_forward_id.get(&running.id),
            Some(&crate::ForwardStats::default())
        );
        assert!(
            !changes
                .try_iter()
                .any(|event| matches!(event, crate::ForwardEvent::StatsUpdated { .. }))
        );
        assert_eq!(
            service.registry.active_forward_counts_by_connection(),
            HashMap::from([(connection.to_owned(), 2)])
        );
        let snapshots = service.registry.list_forward_snapshots_by_connection();
        let conn_snapshots = snapshots.get(connection).unwrap();
        assert_eq!(conn_snapshots.len(), 2);
        assert!(conn_snapshots.iter().any(|snap| {
            snap.rule.id == running.id
                && snap.rule.status == crate::ForwardStatus::Active
                && snap.session_id == ForwardingRuntimeService::session_id_for_node(&node)
        }));
        assert!(conn_snapshots.iter().any(|snap| {
            snap.rule.id == other.id
                && snap.rule.status == crate::ForwardStatus::Active
                && snap.session_id == ForwardingRuntimeService::session_id_for_node(&sibling)
        }));
        assert_eq!(
            handle
                .info()
                .consumers
                .iter()
                .filter(|consumer| matches!(consumer, ConnectionConsumer::PortForward(_)))
                .count(),
            2
        );

        service
            .execute_operation(
                node,
                None,
                ForwardingRuntimeOperation::Stop {
                    forward_id: running.id.clone(),
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(
            service.registry.active_forward_counts_by_connection(),
            HashMap::from([(connection.to_owned(), 1)])
        );
        let after_stop = service.registry.list_forward_snapshots_by_connection();
        let after_conn = after_stop.get(connection).unwrap();
        assert_eq!(after_conn.len(), 2);
        assert_eq!(
            after_conn
                .iter()
                .find(|snap| snap.rule.id == running.id)
                .unwrap()
                .rule
                .status,
            crate::ForwardStatus::Stopped
        );
        assert_eq!(
            after_conn
                .iter()
                .find(|snap| snap.rule.id == other.id)
                .unwrap()
                .rule
                .status,
            crate::ForwardStatus::Active
        );
        assert!(second.get_stats(&other.id).is_ok());
        assert_eq!(
            handle
                .info()
                .consumers
                .iter()
                .filter(|consumer| matches!(consumer, ConnectionConsumer::PortForward(_)))
                .count(),
            1
        );

        service
            .execute_operation(
                sibling,
                None,
                ForwardingRuntimeOperation::Delete {
                    forward_id: other.id,
                },
                None,
            )
            .await
            .unwrap();
        assert!(
            service
                .registry
                .active_forward_counts_by_connection()
                .is_empty()
        );
        assert_eq!(handle.info().consumers, vec![owner]);
    });
}
