use super::*;
use oxideterm_discovery::{
    DiscoveryFailure, DiscoveryPage, DiscoveryProvider, DiscoveryService, DiscoverySource,
    DiscoveryTarget, ProviderAvailability,
};
use oxideterm_public_mcp::{
    DirectoryCursor, DiscoveryTargetRef,
    calls::{BrowseConnectionsArgs, ConnectionDirectoryOrigin, DescribeConnectionArgs},
};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Inventory(AtomicUsize);

#[async_trait::async_trait]
impl DiscoveryProvider for Inventory {
    fn generation(&self) -> u64 {
        1
    }
    async fn list(
        &self,
        _: &DiscoverySource,
        _: &str,
        _: Option<String>,
        _: &CancellationToken,
    ) -> Result<DiscoveryPage, DiscoveryFailure> {
        Ok(DiscoveryPage {
            targets: (0..self.0.load(Ordering::Acquire))
                .map(|index| DiscoveryTarget {
                    id: if index == 0 {
                        "private-asset-42".into()
                    } else {
                        format!("asset-{index}")
                    },
                    label: if index == 0 {
                        "Beta token=hidden-label".into()
                    } else {
                        format!("Pool {index:04}")
                    },
                    detail: (index == 0).then(|| "internal detail".into()),
                    scope: None,
                    tags: vec![],
                    group_paths: if index == 0 {
                        vec![vec![
                            oxideterm_discovery::DiscoveryGroupSegment {
                                id: "group-one".into(),
                                label: "group ssh://u:pw@host?x=hidden-query".into(),
                            },
                            oxideterm_discovery::DiscoveryGroupSegment {
                                id: "group-two".into(),
                                label: "区".repeat(100),
                            },
                        ]]
                    } else {
                        Vec::new()
                    },
                    target_revision: None,
                })
                .collect(),
            next_cursor: None,
        })
    }
    async fn cancel_list(&self, _: &DiscoverySource, _: &str) {}
}

async fn refresh(service: &DiscoveryService) {
    let mut changes = service.subscribe();
    service.request_directory("inventory", true);
    tokio::time::timeout(Duration::from_secs(2), async {
        while service.snapshot("inventory").unwrap().refreshing {
            changes.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
}

async fn inventory(
    directory: &std::path::Path,
    runtime: &Arc<tokio::runtime::Runtime>,
) -> (Arc<DiscoveryService>, Arc<Inventory>) {
    let mut settings =
        oxideterm_settings::SettingsStore::load_from_path(directory.join("settings.json")).unwrap();
    settings
        .replace_discovery_sources(vec![DiscoverySource {
            id: "inventory".into(),
            name: "Fleet password=hidden-source".into(),
            plugin_id: Some("fixture".into()),
            provider_id: "inventory".into(),
            ..Default::default()
        }])
        .unwrap();
    let service = DiscoveryService::shared(&directory.join("library"), runtime);
    let provider = Arc::new(Inventory(AtomicUsize::new(1)));
    service.configure_saved(&settings, |_| {
        ProviderAvailability::Active(provider.clone())
    });
    refresh(&service).await;
    (service, provider)
}

#[test]
fn discovery_directory_pages_saved_and_live_assets_without_retargeting_old_handles() {
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap(),
    );
    runtime.block_on(async {
        let (dir, mut host, backend, client, mut receiver) =
            dispatch_fixture(&[ToolGroup::ConnectionDirectory, ToolGroup::ConnectionRead]);
        let mut store = ConnectionStore::load(dir.path().join("connections.json")).unwrap();
        let saved = store
            .upsert_serial_profile(oxideterm_connections::SaveSerialProfileRequest {
                name: "Alpha".into(),
                port_path: "/dev/serial-fixture".into(),
                ..Default::default()
            })
            .unwrap();
        let (service, provider) = inventory(dir.path(), &runtime).await;
        let args = BrowseConnectionsArgs {
            origin: Some(ConnectionDirectoryOrigin::All),
            limit: Some(1),
            ..Default::default()
        };
        let (req, result) = queued_request(
            &host,
            &mut receiver,
            &client,
            PublicToolCall::BrowseConnections(args.clone()),
        )
        .await;
        host.read_connection_directory(&backend, &store, &service, req);
        let first = result.await.unwrap().data.unwrap();
        assert_eq!(first["connections"][0]["name"], "Alpha");
        let saved_ref: ConnectionRef =
            serde_json::from_value(first["connections"][0]["connection_ref"].clone()).unwrap();
        let cursor: DirectoryCursor = serde_json::from_value(first["next_cursor"].clone()).unwrap();
        let (req, result) = queued_request(
            &host,
            &mut receiver,
            &client,
            PublicToolCall::BrowseConnections(BrowseConnectionsArgs {
                query: Some(" SERIAL-FIXTURE ".into()),
                connection_types: vec!["SERIAL".into()],
                ..Default::default()
            }),
        )
        .await;
        host.read_connection_directory(&backend, &store, &service, req);
        let matches = result.await.unwrap().data.unwrap();
        assert_eq!(matches["connections"], first["connections"]);
        assert!(!matches.to_string().contains("/dev/serial-fixture"));
        let (req, result) = queued_request(
            &host,
            &mut receiver,
            &client,
            PublicToolCall::BrowseConnections(BrowseConnectionsArgs {
                cursor: Some(cursor.clone()),
                ..args.clone()
            }),
        )
        .await;
        host.read_connection_directory(&backend, &store, &service, req);
        let page = result.await.unwrap().data.unwrap();
        assert_eq!(
            page["discovered_targets"][0]["name"],
            "Beta token=[REDACTED]"
        );
        assert_eq!(
            page["discovered_targets"][0]["source"],
            "Fleet password=[REDACTED]"
        );
        assert!(!page.to_string().contains("private-asset-42"));
        assert!(!page.to_string().contains("internal detail"));
        assert_eq!(page["sources"][0]["source"], "Fleet password=[REDACTED]");
        assert_eq!(
            page["discovered_targets"][0]["group_paths"][0][0],
            "group [URI]"
        );
        assert_eq!(
            page["discovered_targets"][0]["group_paths"][0][1],
            "区".repeat(42)
        );
        for secret in ["hidden-label", "hidden-source", "hidden-query"] {
            let (req, result) = queued_request(
                &host,
                &mut receiver,
                &client,
                PublicToolCall::BrowseConnections(BrowseConnectionsArgs {
                    query: Some(secret.into()),
                    ..args.clone()
                }),
            )
            .await;
            host.read_connection_directory(&backend, &store, &service, req);
            assert_eq!(
                result.await.unwrap().data.unwrap()["discovered_targets"],
                json!([])
            );
        }
        let target: DiscoveryTargetRef =
            serde_json::from_value(page["discovered_targets"][0]["target_ref"].clone()).unwrap();
        assert!(
            host.resolve_discovery_target(&ClientRef::new(), &target)
                .is_none()
        );
        refresh(&service).await;
        assert_eq!(
            host.resolve_discovery_target(&client, &target)
                .unwrap()
                .target_id,
            "private-asset-42"
        );
        provider.0.store(0, Ordering::Release);
        refresh(&service).await;
        provider.0.store(1, Ordering::Release);
        refresh(&service).await;
        let (req, result) = queued_request(
            &host,
            &mut receiver,
            &client,
            PublicToolCall::BrowseConnections(BrowseConnectionsArgs {
                cursor: Some(cursor),
                ..args
            }),
        )
        .await;
        host.read_connection_directory(&backend, &store, &service, req);
        assert!(
            result
                .await
                .unwrap()
                .error
                .unwrap()
                .contains("repeat the search")
        );
        // Keep all targets current while browsing more assets than the discovery reference cache holds.
        provider.0.store(4_097, Ordering::Release);
        refresh(&service).await;
        assert!(host.resolve_discovery_target(&client, &target).is_none());

        let mut first_asset = None;
        let mut cursor = None;
        loop {
            let (req, result) = queued_request(
                &host,
                &mut receiver,
                &client,
                PublicToolCall::BrowseConnections(BrowseConnectionsArgs {
                    origin: Some(ConnectionDirectoryOrigin::Discovered),
                    limit: Some(500),
                    cursor,
                    ..Default::default()
                }),
            )
            .await;
            host.read_connection_directory(&backend, &store, &service, req);
            let page = result.await.unwrap().data.unwrap();
            if first_asset.is_none() {
                assert_eq!(
                    page["discovered_targets"][0]["name"],
                    "Beta token=[REDACTED]"
                );
                let reference: DiscoveryTargetRef =
                    serde_json::from_value(page["discovered_targets"][0]["target_ref"].clone())
                        .unwrap();
                let binding = host.resolve_discovery_target(&client, &reference).unwrap();
                assert_eq!(binding.target_id, "private-asset-42");
                first_asset = Some((reference, binding));
            }
            cursor = serde_json::from_value(page["next_cursor"].clone()).unwrap();
            if cursor.is_none() {
                break;
            }
        }
        let (evicted, binding) = first_asset.unwrap();
        assert!(
            binding.is_current(),
            "the listed inventory must not change during eviction"
        );
        assert!(host.resolve_discovery_target(&client, &evicted).is_none());

        let (req, result) = queued_request(
            &host,
            &mut receiver,
            &client,
            PublicToolCall::DescribeConnection(DescribeConnectionArgs {
                connection_ref: saved_ref.clone(),
            }),
        )
        .await;
        host.read_connection_directory(&backend, &store, &service, req);
        let description = result.await.unwrap().data.unwrap();
        assert_eq!(
            description["connection"]["connection_ref"],
            saved_ref.as_str()
        );
        assert_eq!(
            description["connection"]["port_path"],
            "/dev/serial-fixture"
        );
        assert!(store.delete_serial_profile(&saved.id).unwrap());
        assert_eq!(host.connection_key(&client, &saved_ref, &store), None);
    });
}

#[test]
fn discovery_open_cancellation_and_completion_have_one_delivery_boundary() {
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap(),
    );
    runtime.block_on(async {
        let (dir, host, _, client, _) = dispatch_fixture(&[ToolGroup::TerminalSession]);
        let (discovery, _) = inventory(dir.path(), &runtime).await;
        let target = discovery
            .directory_snapshot()
            .pop()
            .unwrap()
            .targets
            .last()
            .cloned()
            .unwrap();
        let cancelled = DiscoveryTerminalOpen::new(client.clone(), target.clone(), None, (80, 24));
        cancelled.cancel();
        cancelled.finish(&host.state, || {
            panic!("cancelled discovery created a terminal")
        });
        let id = OperationRef::new();
        assert_eq!(
            cancelled.projection(&id, &host.state).unwrap()["stage"],
            "cancelled"
        );
        let success = DiscoveryTerminalOpen::new(client.clone(), target.clone(), None, (80, 24));
        let terminal = TerminalRef::new();
        success.finish(&host.state, || Ok(terminal.clone()));
        success.cancel();
        let completion = success.projection(&id, &host.state).unwrap();
        assert_eq!(completion["stage"], "completed");
        assert_eq!(completion["terminal_ref"], terminal.as_str());
        assert!(!success.cancel_transport.is_cancelled());
        let ssh = DiscoveryTerminalOpen::new(client, target, None, (80, 24));
        assert!(!ssh.require_ssh(&host.state));
        ssh.finish(&host.state, || {
            panic!("an SSH terminal was delivered without node access")
        });
        let failed = ssh.projection(&id, &host.state).unwrap();
        assert_eq!(failed["stage"], "failed");
        assert_eq!(
            failed["error"],
            "SSH node access is required for this discovery target"
        );
        assert!(ssh.cancel_transport.is_cancelled());
    });
}

#[test]
fn node_permission_revocation_invalidates_only_ssh_discovery_operations_and_terminals() {
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap(),
    );
    runtime.block_on(async {
        let (dir, mut host, backend, client, mut requests) = dispatch_fixture(&[ToolGroup::TerminalSession, ToolGroup::NodeSession]);
        let (discovery, _) = inventory(dir.path(), &runtime).await;
        let target = discovery.directory_snapshot().pop().unwrap().targets.last().cloned().unwrap();
        let insert = |node, session| {
            let op = DiscoveryTerminalOpen::new(client.clone(), target.clone(), None, (80, 24));
            if node { assert!(op.require_ssh(&host.state)); }
            let id = TerminalRef::new();
            op.finish(&host.state, || {
                host.register_terminal(id.clone(), PublicMcpTerminalRecord {
                    backend_lifetime: Default::default(), client_ref: client.clone(), session_id: TerminalSessionId(session),
                    transport: if node { "ssh" } else { "discovery_terminal" }, title: "target".into(),
                    discovered: true, borrowed_backend: None, input_state: None, node_ref: None,
                });
                Ok(id.clone())
            });
            let operation = OperationRef::new();
            host.runtime_handles.lock().operations.insert(operation.clone(), PublicMcpOperationRecord {
                client_ref: client.clone(), owner_group: ToolGroup::TerminalSession, target: PublicMcpOperationTarget::Discovery(op),
            });
            (operation, id)
        };
        let (pty, pty_terminal) = insert(false, 1);
        let (ssh, ssh_terminal) = insert(true, 2);
        let effects = host.change_client(&backend, &client, PublicMcpClientChange::ToolGroup(ToolGroup::NodeSession, false)).unwrap();
        assert!(matches!(&effects[..], [PublicMcpClientEffect::CloseNodeTerminals(ids)] if ids == std::slice::from_ref(&ssh_terminal)));
        host.change_client(&backend, &client, PublicMcpClientChange::ToolGroup(ToolGroup::NodeSession, true)).unwrap();
        for (operation_ref, expected) in [(pty, Some(pty_terminal)), (ssh, None)] {
            let (req, answer) = queued_request(&host, &mut requests, &client,
                PublicToolCall::OperationState(oxideterm_public_mcp::calls::OperationStateArgs { operation_ref })).await;
            assert!(backend.dispatch(req).is_ok());
            let reply = answer.await.unwrap();
            if let Some(id) = expected {
                assert_eq!(reply.data.unwrap()["terminal_ref"], id.as_str());
            } else {
                assert_eq!(reply.error.as_deref(), Some("The background operation handle is unavailable"));
            }
        }
    });
}
