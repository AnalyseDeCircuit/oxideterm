// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use gpui::TestAppContext;
use oxideterm_i18n::Locale;

struct AuditKeys;

#[gpui::test]
fn catalog_history_delivery_keeps_the_current_snapshot_and_page(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let settings = directory.path().join("settings.json");
    let plugin_dir = plugin_host::native_plugins_dir(&settings).join("com.example.demo");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
        plugin_dir.join("plugin.json"),
        r#"{"id":"com.example.demo","name":"Demo","version":"1.0.0"}"#,
    )
    .unwrap();
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap(),
    );
    let entity = cx.new(|cx| {
        PluginWorkspaceEntity::new(
            runtime,
            plugin_host::NativePluginRegistry::discover(&settings),
            cx,
        )
    });
    let summary: plugin_host::NativePluginRegistryEntry = serde_json::from_value(serde_json::json!({
            "id":"com.example.demo", "name":"Demo", "version":"1.0.0", "engines":{"oxideterm":">=2.0.0"},
            "history":{"downloadUrl":"https://example.com/history.json", "checksum":format!("sha256:{}", "a".repeat(64)), "size":100}
        })).unwrap();
    let mut previous = summary.clone();
    previous.history.as_mut().unwrap().checksum = format!("sha256:{}", "b".repeat(64));
    let mut history = summary.clone();
    history.packages = vec![serde_json::from_value(serde_json::json!({
            "target":"any", "downloadUrl":"https://example.com/demo-1.zip", "checksum":"c".repeat(64), "size":128
        })).unwrap()];
    history.releases = vec![
        serde_json::from_value(serde_json::json!({
            "version":"1.0.0", "engines":{"oxideterm":">=2.0.0"}, "packages":history.packages
        }))
        .unwrap(),
    ];
    entity.update(cx, |entity, cx| {
        let catalog = plugin_host::NativePluginRegistryIndex {
            version: 2,
            plugins: vec![summary.clone()],
        };
        plugin_host::NativePluginRegistry::cache_official_catalog(&settings, &catalog).unwrap();
        entity.compatibility_refresh_pending = true;
        entity.apply_manager_delivery(
            plugin_manager::NativePluginManagerDelivery::LoadMarketplace(Some(catalog)),
            &settings,
            &I18n::new(Locale::En),
            cx,
        );
        assert!(entity.manager_state.marketplace_entries.is_empty());
        assert_eq!(
            entity.manager_state.marketplace_load_state,
            plugin_manager::NativePluginMarketplaceLoadState::Cached
        );
        let catalog = plugin_host::NativePluginRegistry::cached_official_catalog(
            &settings,
            std::slice::from_ref(&summary.id),
        )
        .unwrap()
        .unwrap();
        entity.manager_state.active_tab = plugin_manager::NativePluginManagerTab::Marketplace;
        entity.apply_manager_delivery(
            plugin_manager::NativePluginManagerDelivery::LoadMarketplace(Some(catalog)),
            &settings,
            &I18n::new(Locale::En),
            cx,
        );
        assert_eq!(entity.manager_state.marketplace_entries, [summary.clone()]);
        entity.manager_state.history_page_ids = vec![summary.id.clone()];
        entity
            .manager_state
            .pending_histories
            .insert(summary.id.clone());
        entity.apply_manager_delivery(
            plugin_manager::NativePluginManagerDelivery::CatalogHistories {
                expected: vec![previous],
                results: vec![(summary.id.clone(), Err("stale failure".into()))],
            },
            &settings,
            &I18n::new(Locale::En),
            cx,
        );
        assert_eq!(
            entity.manager_state.marketplace_entries[0].history,
            summary.history
        );
        assert!(entity.manager_state.pending_histories.contains(&summary.id));
        assert!(entity.manager_state.failed_histories.is_empty());
        entity.manager_state.history_page_ids.clear();
        entity.apply_manager_delivery(
            plugin_manager::NativePluginManagerDelivery::CatalogHistories {
                expected: vec![summary.clone()],
                results: vec![(summary.id.clone(), Ok(history.clone()))],
            },
            &settings,
            &I18n::new(Locale::En),
            cx,
        );
        assert!(entity.manager_state.marketplace_entries[0].history_pending());
        // A page from the open view must not overwrite a newer cached catalog.
        let mut newer = summary.clone();
        newer.name = "Updated catalog".into();
        plugin_host::NativePluginRegistry::cache_official_catalog(
            &settings,
            &plugin_host::NativePluginRegistryIndex {
                version: 2,
                plugins: vec![newer],
            },
        )
        .unwrap();
        entity.manager_state.history_page_ids = vec![summary.id.clone()];
        entity.apply_manager_delivery(
            plugin_manager::NativePluginManagerDelivery::CatalogHistories {
                expected: vec![summary.clone()],
                results: vec![(summary.id.clone(), Ok(history.clone()))],
            },
            &settings,
            &I18n::new(Locale::En),
            cx,
        );
        assert_eq!(
            entity.manager_state.marketplace_entries[0].packages[0].download_url,
            "https://example.com/demo-1.zip"
        );
        let cached = plugin_host::NativePluginRegistry::cached_official_catalog(&settings, &[])
            .unwrap()
            .unwrap();
        assert_eq!(cached.plugins[0].name, "Updated catalog");
        assert!(!entity.manager_state.pending_histories.contains(&summary.id));
        let mut uninstalled = history;
        uninstalled.id = "com.example.other".into();
        entity.manager_state.marketplace_entries.push(uninstalled);
        entity.start_catalog_history_load(Vec::new());
        assert_eq!(
            entity.manager_state.marketplace_entries[0].packages[0].download_url,
            "https://example.com/demo-1.zip"
        );
        assert!(entity.manager_state.marketplace_entries[1].history_pending());
    });
}

impl oxideterm_audit::AuditKeyProvider for AuditKeys {
    fn load(&self, _: &str) -> Result<Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
        Ok(Zeroizing::new(vec![4; 32]))
    }

    fn create(&self, id: &str) -> Result<Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
        self.load(id)
    }
}

#[gpui::test]
fn remote_desktop_updates_and_removal_gate_only_the_target_provider(cx: &mut TestAppContext) {
    use oxideterm_remote_desktop::RemoteDesktopProtocol::{Rdp, Vnc};
    use sha2::Digest;
    let directory = tempfile::tempdir().unwrap();
    let settings = directory.path().join("settings.json");
    let root = plugin_host::native_plugins_dir(&settings);
    for protocol in ["rdp", "vnc"] {
        let plugin = root.join(format!("com.example.{protocol}"));
        std::fs::create_dir_all(plugin.join("bin")).unwrap();
        std::fs::write(plugin.join("bin/helper"), b"fixture").unwrap();
        let manifest = serde_json::json!({
            "id": format!("com.example.{protocol}"), "name": protocol, "version": "0.1.0",
            "runtime": {"kind": "remote-desktop", "entry": "bin/helper"},
            "engines": {"oxideterm": ">=2.2.1"},
            "contributes": {"remoteDesktop": {"protocol": protocol, "protocolVersion": 1}},
        });
        std::fs::write(plugin.join("plugin.json"), manifest.to_string()).unwrap();
    }
    let mut registry = plugin_host::NativePluginRegistry::discover(&settings);
    for id in ["com.example.rdp", "com.example.vnc"] {
        registry.set_plugin_enabled(id, true).unwrap();
    }
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap(),
    );
    let entity = cx.new(|cx| PluginWorkspaceEntity::new(runtime.clone(), registry, cx));
    let bytes = b"invalid replacement archive".to_vec();
    let checksum = format!("{:x}", sha2::Sha256::digest(&bytes));
    let receiver = entity
        .update(cx, |entity, _| {
            entity.start_managed_package_install(
                settings.clone(),
                "com.example.vnc".into(),
                checksum,
                Zeroizing::new(bytes),
                true,
                tokio_util::sync::CancellationToken::new(),
                Vec::new(),
            )
        })
        .unwrap();
    assert_eq!(
        cx.read(|cx| entity
            .read(cx)
            .remote_desktop_providers()
            .into_iter()
            .map(|provider| provider.id)
            .collect::<Vec<_>>()),
        ["com.example.rdp"]
    );
    assert!(runtime.block_on(receiver).unwrap().is_err());
    cx.read(|cx| {
        assert!(entity.read(cx).remote_desktop_plugin_enabled(Rdp));
        assert!(!entity.read(cx).remote_desktop_plugin_enabled(Vnc));
    });
    entity.update(cx, |entity, cx| {
        entity.finish_managed_package_install(&settings, false, cx)
    });
    cx.read(|cx| assert!(entity.read(cx).remote_desktop_plugin_enabled(Vnc)));
    assert_eq!(
        cx.read(|cx| entity
            .read(cx)
            .remote_desktop_providers()
            .into_iter()
            .map(|provider| provider.id)
            .collect::<Vec<_>>()),
        ["com.example.rdp", "com.example.vnc"]
    );
    let mut removal = entity.update(cx, |entity, cx| {
        entity.begin_remote_desktop_removal("com.example.vnc");
        assert!(entity.manager_operation_in_flight());
        // Re-enabling while shutdown is pending must not launch the executable
        // that the removal task is about to delete.
        entity
            .set_plugin_enabled("com.example.vnc", true, cx)
            .unwrap();
        assert!(entity.remote_desktop_plugin_enabled(Rdp));
        assert!(!entity.remote_desktop_plugin_enabled(Vnc));
        assert_eq!(
            entity
                .remote_desktop_providers()
                .into_iter()
                .map(|provider| provider.id)
                .collect::<Vec<_>>(),
            ["com.example.rdp"]
        );
        entity.start_plugin_uninstall("com.example.vnc".into(), false, Vec::new(), cx)
    });
    cx.run_until_parked();
    assert_eq!(removal.try_recv().unwrap(), Ok(()));
    cx.read(|cx| {
        let entity = entity.read(cx);
        assert!(!entity.manager_operation_in_flight());
        assert_eq!(
            entity
                .remote_desktop_providers()
                .into_iter()
                .map(|provider| provider.id)
                .collect::<Vec<_>>(),
            ["com.example.rdp"]
        );
    });
    assert!(!root.join("com.example.vnc").exists());
    assert_eq!(
        std::fs::read(root.join("com.example.rdp/bin/helper")).unwrap(),
        b"fixture"
    );
}

#[gpui::test]
fn install_queue_serializes_requests_and_continues_after_failure(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let settings = directory.path().join("settings.json");
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap(),
    );
    let id = "com.oxideterm.language.elixir";
    let dir = plugin_host::native_plugins_dir(&settings).join(id);
    std::fs::create_dir_all(&dir).unwrap();
    let old = serde_json::json!({"id":id, "name":"Old", "version":"0.0.1"}).to_string();
    std::fs::write(dir.join("plugin.json"), &old).unwrap();
    let entity = cx.new(|cx| {
        PluginWorkspaceEntity::new(
            runtime.clone(),
            plugin_host::NativePluginRegistry::discover(&settings),
            cx,
        )
    });
    let request = |id: &str| plugin_manager::NativePluginInstallRequest {
        release: None,
        preparation: None,
        expected_id: Some(id.into()),
        download_url: Zeroizing::new("invalid URL containing synthetic-secret".into()),
        checksum: Some(
            "sha256:0000000000000000000000000000000000000000000000000000000000000000".into(),
        ),
        overwrite: false,
    };
    let wake = entity.update(cx, |entity, _| {
        assert!(
            entity
                .manager_state
                .enqueue_install(request("com.example.first"))
        );
        assert!(
            entity
                .manager_state
                .enqueue_install(request("com.example.cancelled"))
        );
        // The server accepts exactly one request. A confirmation that downloads
        // again instead of consuming the verified staging tree cannot succeed.
        use sha2::Digest;
        let package =
            include_bytes!("../../../../editor/oxideterm-editor-syntax/tests/fixtures/elixir.zip");
        let server = runtime
            .block_on(tokio::net::TcpListener::bind("127.0.0.1:0"))
            .unwrap();
        let mut next = request(id);
        next.download_url = Zeroizing::new(format!(
            "http://{}/plugin.zip",
            server.local_addr().unwrap()
        ));
        next.checksum = Some(format!("{:x}", sha2::Sha256::digest(package)));
        runtime.spawn(async move {
            use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
            let (mut socket, _) = server.accept().await.unwrap();
            drop(server);
            let mut lines = BufReader::new(&mut socket).lines();
            while let Some(line) = lines.next_line().await.unwrap() {
                if line.is_empty() {
                    break;
                }
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                package.len()
            );
            socket.write_all(head.as_bytes()).await.unwrap();
            socket.write_all(package).await.unwrap();
        });
        assert!(entity.manager_state.enqueue_install(next));
        assert!(
            !entity
                .manager_state
                .enqueue_install(request("com.example.first"))
        );
        entity.prepare_install_queue(&settings);
        assert_eq!(
            entity
                .manager_state
                .install_queue
                .iter()
                .filter(|r| r.preparation.is_some())
                .map(|r| r.expected_id.as_deref().unwrap())
                .collect::<Vec<_>>(),
            ["com.example.first", "com.example.cancelled"]
        );
        assert!(entity.take_next_package_install().is_none());
        assert!(
            !entity
                .manager_state
                .enqueue_install(request("com.example.first"))
        );
        assert!(entity.plugin_change_in_flight("com.example.first"));
        assert!(!entity.plugin_change_in_flight("com.example.unrelated"));
        entity
            .manager_state
            .cancel_queued_install(Some("com.example.cancelled"));
        entity.manager_delivery_tx.wake()
    });
    // The invalid URL fails without making a network request.
    runtime.block_on(async {
        tokio::time::timeout(Duration::from_secs(5), wake.wait())
            .await
            .unwrap();
    });
    // The test consumed the producer notification; use the normal foreground drain.
    entity.update(cx, |entity, cx| {
        entity.drain_manager_deliveries(cx);
    });
    // Keep this test as the sole foreground wake consumer for the whole queue.
    entity.update(cx, |entity, cx| {
            assert!(entity.take_next_package_install().is_none(), "Apply the result before starting another install");
            entity.apply_manager_deliveries(&settings, &I18n::new(Locale::En), cx);
            assert_eq!(entity.manager_state.failed_install_ids, HashSet::from(["com.example.first".into()]));
            assert!(matches!(&entity.manager_state.operation_status, plugin_manager::NativePluginManagerOperationStatus::Error(message) if message == "Install failed"));
            assert_eq!(entity.manager_state.install_queue.front().unwrap().expected_id.as_deref(),Some(id));
            entity.prepare_install_queue(&settings);
        });
    let apply_next = |cx: &mut TestAppContext| {
        runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(5), wake.wait())
                .await
                .unwrap();
        });
        entity.update(cx, |entity, cx| {
            entity.drain_manager_deliveries(cx);
            entity.apply_manager_deliveries(&settings, &I18n::new(Locale::En), cx);
        });
    };
    loop {
        apply_next(cx);
        if entity.update(cx, |s, _| {
            assert!(
                s.manager_state
                    .failed_install_ids
                    .iter()
                    .all(|name| name == "com.example.first")
            );
            assert!(s.take_next_package_install().is_none());
            if s.manager_state.pending_overwrite.is_some() {
                let progress = s
                    .manager_state
                    .install_queue
                    .front()
                    .unwrap()
                    .preparation
                    .as_ref()
                    .unwrap()
                    .progress;
                assert!(matches!(progress,Some((done,Some(total))) if done==total && total>0));
                true
            } else {
                false
            }
        }) {
            break;
        }
    }
    assert_eq!(
        std::fs::read_to_string(dir.join("plugin.json")).unwrap(),
        old
    );
    entity.update(cx, |s, _| {
        s.manager_state.resolve_conflict(true);
        let (package, overwrite) = s.take_next_package_install().unwrap();
        assert_eq!(package.id(), id);
        assert!(overwrite);
        s.commit_prepared_install(package, overwrite, Vec::new());
    });
    apply_next(cx);
    entity.update(cx, |entity, _| {
        assert_eq!(
            entity.registry().plugins()[0]
                .manifest
                .contributes
                .as_ref()
                .unwrap()
                .language
                .as_ref()
                .unwrap()
                .definition
                .id,
            "elixir"
        );
        entity
            .manager_state
            .enqueue_install(request("com.example.shutdown"));
        entity.begin_release_shutdown();
        assert!(entity.manager_state.install_queue.is_empty());
        assert!(entity.take_next_package_install().is_none());
    });
}

#[gpui::test]
fn confirmed_local_package_installs_once_and_releases_the_manager(cx: &mut TestAppContext) {
    let directory = tempfile::tempdir().unwrap();
    let settings = directory.path().join("settings.json");
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap(),
    );
    let entity = cx.new(|cx| {
        PluginWorkspaceEntity::new(
            runtime.clone(),
            plugin_host::NativePluginRegistry::discover(&settings),
            cx,
        )
    });
    let i18n = I18n::new(Locale::En);
    let package = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../editor/oxideterm-editor-syntax/tests/fixtures/elixir.zip");
    let wake = entity.update(cx, |entity, _| {
        assert!(entity.start_local_package_inspect(package));
        entity.manager_delivery_tx.wake()
    });
    let apply_next = |cx: &mut TestAppContext| {
        runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(5), wake.wait())
                .await
                .unwrap();
        });
        entity.update(cx, |entity, cx| {
            entity.drain_manager_deliveries(cx);
            entity.apply_manager_deliveries(&settings, &i18n, cx);
        });
    };
    apply_next(cx);
    let id = "com.oxideterm.language.elixir";
    entity.update(cx, |entity, _| {
        let pending = entity.begin_local_package_install(&i18n).unwrap();
        assert!(entity.plugin_change_in_flight(id));
        assert!(entity.begin_local_package_install(&i18n).is_none());
        entity.commit_local_package_install(settings.clone(), pending, Vec::new());
    });
    apply_next(cx);
    entity.update(cx, |entity, _| {
        assert!(!entity.manager_operation_in_flight());
        assert!(entity.manager_state.pending_local_install.is_none());
        assert!(
            entity
                .registry()
                .plugins()
                .iter()
                .any(|p| p.manifest.id == id)
        );
    });
}

#[gpui::test]
fn manager_operation_and_delivery_are_entity_owned(cx: &mut TestAppContext) {
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("plugin entity test runtime"),
    );
    let entity = cx.new(|cx| {
        PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
    });
    let delivery_tx = entity.update(cx, |entity, _cx| {
        entity.manager_operation_in_flight = true;
        entity.manager_delivery_tx.clone()
    });
    delivery_tx
        .send(
            plugin_manager::NativePluginManagerDelivery::CatalogHistories {
                expected: Vec::new(),
                results: Vec::new(),
            },
        )
        .unwrap();
    cx.run_until_parked();
    entity.update(cx, |entity, cx| {
        entity.apply_manager_deliveries(Path::new(""), &I18n::new(Locale::En), cx);
        assert!(
            entity.manager_operation_in_flight(),
            "History loading must not release the installer gate"
        );
    });
    delivery_tx
        .send(plugin_manager::NativePluginManagerDelivery::CheckUpdates(
            Some(Vec::new()),
        ))
        .expect("manager delivery");

    cx.run_until_parked();

    entity.update(cx, |entity, _cx| {
        assert!(!entity.manager_operation_in_flight());
        let i18n = I18n::new(Locale::En);
        assert!(
            !entity
                .apply_manager_deliveries(std::path::Path::new(""), &i18n, _cx)
                .0
        );
        assert!(entity.manager_deliveries.is_empty());
        assert!(matches!(
            entity.manager_state().operation_status,
            plugin_manager::NativePluginManagerOperationStatus::Success(_)
        ));
        entity.compatibility_refresh_pending = true;
        entity.manager_state.marketplace_load_state =
            plugin_manager::NativePluginMarketplaceLoadState::Loading;
        entity
            .manager_delivery_tx
            .send(plugin_manager::NativePluginManagerDelivery::LoadMarketplace(None))
            .unwrap();
    });
    cx.run_until_parked();
    entity.update(cx, |entity, _cx| {
        // Offline completion must release startup so cached compatible plugins can activate.
        assert!(
            entity
                .apply_manager_deliveries(std::path::Path::new(""), &I18n::new(Locale::En), _cx)
                .0
        );
        assert!(!entity.compatibility_refresh_pending);
        assert!(!entity.manager_operation_in_flight());
        assert!(matches!(
            entity.manager_state.marketplace_load_state,
            plugin_manager::NativePluginMarketplaceLoadState::Failed
        ));
    });
}

#[gpui::test]
fn declarative_ui_control_and_surface_cleanup_are_entity_owned(cx: &mut TestAppContext) {
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("plugin entity test runtime"),
    );
    let entity = cx.new(|cx| {
        PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
    });
    let control: plugin_host::NativePluginDeclarativeUiControl =
        serde_json::from_value(serde_json::json!({
            "kind": "password",
            "id": "credential",
            "value": "entity-owned-secret"
        }))
        .expect("password control");

    entity.update(cx, |entity, _cx| {
        let ui = entity.ui_state_mut();
        let render_generation = ui.begin_surface_render();
        let key = ui.sync_control(
            plugin_ui::NativePluginUiControlContext {
                plugin_id: "plugin.test".to_string(),
                surface_kind: "tab".to_string(),
                surface_id: "settings".to_string(),
                section_id: "root".to_string(),
                control_id: "credential".to_string(),
                control_kind: "password".to_string(),
            },
            &control,
            render_generation,
        );
        ui.focused_input = Some(key);
        ui.open_select = Some(key);
        assert_eq!(ui.text(key), Some("entity-owned-secret"));

        let empty_generation = ui.begin_surface_render();
        ui.finish_surface_render("plugin.test", "tab", "settings", empty_generation);
        assert!(ui.context(key).is_none());
        assert!(ui.focused_input.is_none());
        assert!(ui.open_select.is_none());
    });

    entity.update(cx, |entity, _cx| {
        let render_generation = entity.ui_state_mut().begin_surface_render();
        let key = entity.ui_state_mut().sync_control(
            plugin_ui::NativePluginUiControlContext {
                plugin_id: "plugin.test".to_string(),
                surface_kind: "sidebarPanel".to_string(),
                surface_id: "settings".to_string(),
                section_id: "root".to_string(),
                control_id: "credential".to_string(),
                control_kind: "password".to_string(),
            },
            &control,
            render_generation,
        );
        entity.manager_state_mut().active_sidebar_panel =
            Some(plugin_ui::NativePluginSidebarPanelSelection {
                plugin_id: "plugin.test".to_string(),
                panel_id: "settings".to_string(),
            });
        entity.select_sidebar_panel(plugin_ui::NativePluginSidebarPanelSelection {
            plugin_id: "plugin.other".to_string(),
            panel_id: "overview".to_string(),
        });
        assert!(entity.ui_state().context(key).is_none());
    });
}

#[gpui::test]
fn runtime_requests_and_confirm_lifecycle_are_entity_owned(cx: &mut TestAppContext) {
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("plugin entity test runtime"),
    );
    let entity = cx.new(|cx| {
        PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
    });
    let senders = entity.read_with(cx, |entity, _cx| entity.runtime_request_senders());
    let (first_confirm_tx, first_confirm_rx) = std::sync::mpsc::channel();
    let (second_confirm_tx, _second_confirm_rx) = std::sync::mpsc::channel();
    let (terminal_response_tx, _terminal_response_rx) = std::sync::mpsc::channel();
    let (sync_response_tx, _sync_response_rx) = std::sync::mpsc::channel();

    senders
        .confirm
        .send(NativePluginConfirmRequest {
            plugin_id: "plugin.test".to_string(),
            request_id: "confirm-first".to_string(),
            title: "First".to_string(),
            description: "First request".to_string(),
            response_tx: first_confirm_tx,
        })
        .expect("first confirm request");
    senders
        .confirm
        .send(NativePluginConfirmRequest {
            plugin_id: "plugin.test".to_string(),
            request_id: "confirm-second".to_string(),
            title: "Second".to_string(),
            description: "Second request".to_string(),
            response_tx: second_confirm_tx,
        })
        .expect("second confirm request");
    senders
        .terminal
        .send(NativePluginTerminalRequest {
            plugin_id: "plugin.test".to_string(),
            request_id: "terminal-clear".to_string(),
            action: NativePluginTerminalAction::ClearBuffer {
                node_id: "node-test".to_string(),
            },
            response_tx: terminal_response_tx,
        })
        .expect("terminal request");
    senders
        .sync
        .send(NativePluginSyncRequest {
            request_id: "sync-progress".to_string(),
            action: NativePluginSyncAction::ReportProgress {
                plugin_id: "plugin.test".to_string(),
                registration_id: "progress-test".to_string(),
                value: serde_json::json!({"current": 1}),
            },
            response_tx: sync_response_tx,
        })
        .expect("sync request");
    entity.update(cx, |entity, _cx| {
        entity.enqueue_product_ui_effect(NativePluginProductUiEffect {
            plugin_id: "plugin.test".to_string(),
            audit_context: None,
            namespace: "connections".to_string(),
            method: "connect".to_string(),
            args: serde_json::json!({"connectionId": "connection-test"}),
        });
    });

    cx.run_until_parked();

    entity.update(cx, |entity, _cx| {
        assert!(entity.promote_confirm_request());
        assert!(entity.confirm_dialog().is_some());
        let generation = entity
            .begin_confirm_exit(true)
            .expect("visible confirm generation");
        assert!(entity.finish_confirm_exit(generation));
        assert!(entity.confirm_dialog().is_some());

        let terminal_requests = entity.take_terminal_requests();
        assert_eq!(terminal_requests.items.len(), 1);
        assert!(!terminal_requests.outcome.backlog_remaining);

        let sync_requests = entity.take_sync_requests();
        assert_eq!(sync_requests.items.len(), 1);
        assert!(!sync_requests.outcome.backlog_remaining);

        let (product_effects, product_backlog) = entity.take_product_ui_effects();
        assert_eq!(product_effects.len(), 1);
        assert!(!product_backlog);
    });
    assert_eq!(first_confirm_rx.try_recv(), Ok(true));
}

#[cfg(unix)]
#[gpui::test]
fn cancelled_connection_open_releases_the_provider_resource(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let directory = tempfile::tempdir().unwrap();
    let executable = directory.path().join("provider");
    std::fs::write(&executable, r##"#!/bin/sh
read request
printf '%s\n' '{"protocolVersion":1,"requestId":"activate:example.provider","payload":{"requestId":"activate:example.provider","result":{"status":"ok","value":null}}}'
read request
printf '%s' "$request" > opened.tmp
mv opened.tmp opened.json
while [ ! -f release ]; do sleep 0.01; done
printf '%s\n' '{"protocolVersion":1,"requestId":"command:example.provider:connection.open","payload":{"requestId":"command:example.provider:connection.open","result":{"status":"ok","value":{"kind":"workbench","schema":{"controls":[{"kind":"markdown","text":"Ready"}]}}}}}'
read request
printf '%s' "$request" > closed.tmp
mv closed.tmp closed.json
id=$(printf '%s' "$request" | sed -n 's/^.*"requestId":"\([^"]*\)".*$/\1/p')
printf '{"protocolVersion":1,"requestId":"%s","payload":{"requestId":"%s","result":{"status":"ok","value":null}}}\n' "$id" "$id"
read request
"##).unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
    let runtime = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap(),
    );
    let entity = cx.new(|cx| {
        PluginWorkspaceEntity::new(
            runtime.clone(),
            plugin_host::NativePluginRegistry::default(),
            cx,
        )
    });
    let host = entity.read_with(cx, |entity, _| {
        entity.runtime_hosts.for_plugin("example.provider")
    });
    let manifest = serde_json::from_value(serde_json::json!({"id":"example.provider","name":"Test provider","version":"1.0.0","runtime":{"kind":"process","entry":"provider"}})).unwrap();
    let activation = runtime.block_on(async {
        host.lock()
            .await
            .activate_process_plugin(
                manifest,
                directory.path().into(),
                "provider".into(),
                Default::default(),
                Duration::from_secs(5),
            )
            .await
            .unwrap()
    });
    let cancel = tokio_util::sync::CancellationToken::new();
    entity.update(cx, |entity, _| {
        entity.apply_activation_result("example.provider".into(), Ok(activation));
        entity.start_connection_open(
            "example.provider".into(),
            "one".into(),
            serde_json::json!({"instanceId":"one"}),
            cancel.clone(),
            Arc::new(|_, _, _, _| None),
        );
    });
    let wait_for = |file: &str| {
        let path = directory.path().join(file);
        runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                while !path.exists() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();
        });
        serde_json::from_slice::<serde_json::Value>(&std::fs::read(path).unwrap()).unwrap()
    };
    let opened = wait_for("opened.json");
    assert_eq!(opened["payload"]["kind"]["args"]["instanceId"], "one");
    cancel.cancel();
    std::fs::write(directory.path().join("release"), b"").unwrap();
    let closed = wait_for("closed.json");
    assert_eq!(closed["payload"]["kind"]["command"], "connection.close");
    assert_eq!(
        closed["payload"]["kind"]["args"],
        serde_json::json!({"instanceId":"one"})
    );
    runtime.block_on(async {
        host.lock()
            .await
            .deactivate_plugin("example.provider")
            .await
            .unwrap();
    });
}

#[gpui::test]
fn runtime_push_delivery_rejects_retired_instances(cx: &mut TestAppContext) {
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap(),
    );
    let entity = cx.new(|cx| {
        PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
    });
    entity.update(cx, |entity, _| {
        let id = "plugin.push".to_string();
        entity.active_runtime_plugin_ids.insert(id.clone());
        entity.runtime_generations.insert(id.clone(), 2);
        let retired = tokio_util::sync::CancellationToken::new();
        retired.cancel();
        let late = entity.apply_runtime_delivery(NativePluginRuntimeDelivery::Scoped {
            plugin_id: id.clone(),
            lifetime: retired,
            delivery: Box::new(NativePluginRuntimeDelivery::CommandDispatch {
                plugin_id: id.clone(),
                audit_context: None,
                result: Ok(plugin_runtime::NativePluginRuntimeCommandDispatch {
                    plugin_id: id.clone(),
                    command: "old".into(),
                    response: plugin_runtime::PluginResponse::ok("old", serde_json::Value::Null),
                    messages: Vec::new(),
                    effects: vec![plugin_runtime::PluginOutboundEffect::RegistrationChanged],
                }),
            }),
        });
        assert!(matches!(late, PluginRuntimeIntent::StateChanged));
        assert_eq!(entity.runtime_generations.get(&id), Some(&2));
        for generation in [1, 2] {
            let (consumed, mut receipt) = tokio::sync::oneshot::channel();
            let event = plugin_runtime::PluginEvent {
                name: "plugin.push.message".into(),
                payload: serde_json::json!({"topic":"devices/status", "body":"ready"}),
            };
            let intent = entity.apply_runtime_delivery(NativePluginRuntimeDelivery::Push {
                plugin_id: id.clone(),
                generation,
                source_action_authority: None,
                consumed,
                result: Ok(plugin_runtime::NativePluginRuntimePush {
                    messages: Vec::new(),
                    effects: vec![plugin_runtime::PluginOutboundEffect::Event(event.clone())],
                }),
            });
            assert_eq!(receipt.try_recv(), Ok(()));
            if generation == 1 {
                assert!(matches!(intent, PluginRuntimeIntent::StateChanged));
            } else {
                let PluginRuntimeIntent::ApplyEffects {
                    plugin_id, effects, ..
                } = intent
                else {
                    panic!("current runtime must deliver its event")
                };
                assert_eq!(plugin_id, id);
                assert_eq!(
                    effects,
                    vec![plugin_runtime::PluginOutboundEffect::Event(event)]
                );
            }
        }
    });
}

#[gpui::test]
fn runtime_delivery_is_entity_owned_and_redacts_plugin_error_text(cx: &mut TestAppContext) {
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("plugin entity test runtime"),
    );
    let entity = cx.new(|cx| {
        PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
    });
    let delivery_tx = entity.read_with(cx, |entity, _cx| entity.runtime_delivery_tx.clone());
    let sensitive_marker = "token=must-not-reach-diagnostics";
    delivery_tx
        .send(NativePluginRuntimeDelivery::CommandDispatch {
            plugin_id: "plugin.test".to_string(),
            audit_context: None,
            result: Err(plugin_runtime::PluginError::runtime(
                "command_failed",
                sensitive_marker,
            )),
        })
        .expect("runtime delivery");

    cx.run_until_parked();

    entity.update(cx, |entity, _cx| {
        assert!(matches!(
            entity.take_runtime_intents().pop_front(),
            Some(PluginRuntimeIntent::StateChanged)
        ));
        let diagnostic = entity
            .registry()
            .diagnostics()
            .last()
            .expect("sanitized runtime diagnostic");
        assert_eq!(diagnostic.message, NATIVE_PLUGIN_RUNTIME_FAILURE_DIAGNOSTIC);
        assert!(!diagnostic.message.contains(sensitive_marker));
    });
}

#[gpui::test]
fn deactivation_releases_entity_runtime_ownership_and_refreshes_adapters(cx: &mut TestAppContext) {
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("plugin entity test runtime"),
    );
    let entity = cx.new(|cx| {
        PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
    });

    entity.update(cx, |entity, _cx| {
        let plugin_id = "plugin.test".to_string();
        entity.active_runtime_plugin_ids.insert(plugin_id.clone());
        let intent = entity.apply_deactivation_result(
            plugin_id.clone(),
            Err(plugin_runtime::PluginError::runtime(
                "deactivate_failed",
                "credential-like runtime text",
            )),
        );

        assert!(!entity.active_runtime_plugin_ids.contains(&plugin_id));
        assert!(matches!(
            intent,
            PluginRuntimeIntent::ApplyEffects {
                refresh: PluginRuntimeAdapterRefresh::All,
                ..
            }
        ));
        assert_eq!(
            entity
                .registry()
                .diagnostics()
                .last()
                .expect("deactivation diagnostic")
                .message,
            NATIVE_PLUGIN_RUNTIME_FAILURE_DIAGNOSTIC
        );
    });
}

#[gpui::test]
fn oxide_import_progress_and_completion_are_entity_owned(cx: &mut TestAppContext) {
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("plugin entity test runtime"),
    );
    let entity = cx.new(|cx| {
        PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
    });
    let (response_tx, _response_rx) = std::sync::mpsc::channel();
    let delivery_tx = entity.update(cx, |entity, _cx| {
        entity.oxide_import_contexts.insert(
                7,
                PluginOxideImportContext {
                    plugin_id: Arc::from("plugin.test"),
                    progress_registration_id: Some(Arc::from("import-progress")),
                    request_id: "import-request".to_string(),
                    options: NativePluginOxidePostImportOptions {
                        import_app_settings: false,
                        selected_app_settings_sections: None,
                        import_plugin_settings: false,
                        selected_plugin_ids: None,
                        import_quick_commands: false,
                        quick_command_strategy: oxideterm_plugin_host_api::sync::
                            NativePluginQuickCommandImportStrategy::Rename,
                    },
                    response_tx,
                },
            );
        entity.oxide_import_delivery_tx.clone()
    });
    delivery_tx
        .send(NativePluginOxideImportWorkerMessage::Progress {
            operation_id: 7,
            stage: "connections".to_string(),
            current: 1,
            total: 2,
        })
        .expect("oxide progress delivery");
    delivery_tx
        .send(NativePluginOxideImportWorkerMessage::Done {
            operation_id: 7,
            result: Err(()),
        })
        .expect("oxide completion delivery");

    cx.run_until_parked();

    entity.update(cx, |entity, _cx| {
        let mut intents = entity.take_oxide_import_intents();
        assert!(matches!(
            intents.pop_front(),
            Some(PluginOxideImportIntent::Progress {
                plugin_id,
                registration_id,
                ..
            }) if plugin_id.as_ref() == "plugin.test"
                && registration_id.as_ref() == "import-progress"
        ));
        assert!(matches!(
            intents.pop_front(),
            Some(PluginOxideImportIntent::Complete {
                request_id,
                result: Err(()),
                ..
            }) if request_id == "import-request"
        ));
        assert!(entity.oxide_import_contexts.is_empty());
    });
}

#[gpui::test]
fn hidden_plugin_manager_keeps_runtime_and_reliable_deliveries_alive(cx: &mut TestAppContext) {
    let audit_dir = tempfile::tempdir().unwrap();
    oxideterm_audit::AuditStore::open(&audit_dir.path().join("audit.db"), &AuditKeys)
        .unwrap()
        .set_policy(oxideterm_audit::AuditPolicy {
            enabled: true,
            ..Default::default()
        })
        .unwrap();
    let audit_service = oxideterm_audit::AuditService::with_key_provider(
        audit_dir.path().join("audit.db"),
        AuditKeys,
    )
    .unwrap();
    let mut command_context = oxideterm_audit::AuditContext::new(
        audit_service.client(),
        oxideterm_audit::AuditSource::Plugin,
    );
    command_context.agent_id = Some(oxideterm_audit::redact("plugin.test"));
    command_context.parent_id = Some("command-parent".into());
    let mut event_context = command_context.clone();
    event_context.parent_id = Some("event-parent".into());
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("plugin entity test runtime"),
    );
    let workspace_owner = cx.new(|cx| {
        PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
    });
    // The page mount may disappear while the workspace-owned Entity remains
    // alive. This models the manager surface transitioning visible->hidden.
    let visible_manager_mount = workspace_owner.clone();
    let (confirm_response_tx, confirm_response_rx) = std::sync::mpsc::channel();
    let (import_response_tx, _import_response_rx) = std::sync::mpsc::channel();
    let (runtime_delivery_tx, request_senders, import_delivery_tx) =
        workspace_owner.update(cx, |entity, cx| {
            assert!(entity.start_runtime_services());
            entity.configure_subscription_samples(
                vec![(
                    PluginSubscriptionSample::Profiler,
                    serde_json::json!({ "nodes": [] }),
                )],
                None,
                cx,
            );
            entity.oxide_import_contexts.insert(
                    11,
                    PluginOxideImportContext {
                        plugin_id: Arc::from("plugin.test"),
                        progress_registration_id: None,
                        request_id: "import-hidden".to_string(),
                        options: NativePluginOxidePostImportOptions {
                            import_app_settings: false,
                            selected_app_settings_sections: None,
                            import_plugin_settings: false,
                            selected_plugin_ids: None,
                            import_quick_commands: false,
                            quick_command_strategy: oxideterm_plugin_host_api::sync::
                                NativePluginQuickCommandImportStrategy::Rename,
                        },
                        response_tx: import_response_tx,
                    },
                );
            (
                entity.runtime_delivery_tx.clone(),
                entity.runtime_request_senders(),
                entity.oxide_import_delivery_tx.clone(),
            )
        });

    drop(visible_manager_mount);

    runtime_delivery_tx
        .send(NativePluginRuntimeDelivery::CommandDispatch {
            plugin_id: "plugin.test".to_string(),
            audit_context: Some(command_context),
            result: Ok(plugin_runtime::NativePluginRuntimeCommandDispatch {
                plugin_id: "plugin.test".to_string(),
                command: "demo.command".to_string(),
                response: plugin_runtime::PluginResponse::ok(
                    "command-hidden",
                    serde_json::Value::Null,
                ),
                messages: Vec::new(),
                effects: Vec::new(),
            }),
        })
        .expect("hidden command delivery");
    runtime_delivery_tx
        .send(NativePluginRuntimeDelivery::EventDispatch {
            plugin_id: "plugin.test".to_string(),
            audit_context: Some(event_context),
            result: Ok(plugin_runtime::NativePluginRuntimeEventDispatch {
                plugin_id: "plugin.test".to_string(),
                event: plugin_runtime::PluginEvent {
                    name: "demo.event".to_string(),
                    payload: serde_json::Value::Null,
                },
                response: plugin_runtime::PluginResponse::ok(
                    "event-hidden",
                    serde_json::Value::Null,
                ),
                messages: Vec::new(),
                effects: Vec::new(),
            }),
        })
        .expect("hidden event delivery");
    request_senders
        .confirm
        .send(NativePluginConfirmRequest {
            plugin_id: "plugin.test".to_string(),
            request_id: "confirm-hidden".to_string(),
            title: "Confirm".to_string(),
            description: "Continue hidden request".to_string(),
            response_tx: confirm_response_tx,
        })
        .expect("hidden confirm delivery");
    import_delivery_tx
        .send(NativePluginOxideImportWorkerMessage::Done {
            operation_id: 11,
            result: Err(()),
        })
        .expect("hidden import completion");

    cx.run_until_parked();

    workspace_owner.update(cx, |entity, cx| {
            let mut runtime_intents = entity.take_runtime_intents();
            assert!(matches!(runtime_intents.pop_front(), Some(PluginRuntimeIntent::ApplyEffects {
                audit_context: Some(context),
                refresh: PluginRuntimeAdapterRefresh::None,
                ..
            }) if context.parent_id.as_deref() == Some("command-parent") && context.agent_id.as_deref().map(String::as_str) == Some("plugin.test")));
            assert!(matches!(runtime_intents.pop_front(), Some(PluginRuntimeIntent::ApplyEffects {
                audit_context: Some(context),
                refresh: PluginRuntimeAdapterRefresh::None,
                ..
            }) if context.parent_id.as_deref() == Some("event-parent") && context.agent_id.as_deref().map(String::as_str) == Some("plugin.test")));
            assert!(runtime_intents.is_empty());

            assert!(entity.promote_confirm_request());
            let confirm_generation = entity
                .begin_confirm_exit(true)
                .expect("hidden confirm generation");
            assert!(!entity.finish_confirm_exit(confirm_generation));

            assert!(matches!(
                entity.take_oxide_import_intents().pop_front(),
                Some(PluginOxideImportIntent::Complete { request_id, .. })
                    if request_id == "import-hidden"
            ));

            // Profiler sampling here belongs to a plugin runtime subscription,
            // not to the hidden manager page, so it must remain active.
            assert!(entity.subscription_sampler_running);
            assert_eq!(
                entity.subscription_samples(),
                vec![PluginSubscriptionSample::Profiler]
            );
            assert!(entity.runtime_profiler_metrics_due(Duration::from_secs(1), cx.background_executor().now()));
            entity.configure_subscription_samples(Vec::new(), None, cx);
        });
    assert_eq!(confirm_response_rx.try_recv(), Ok(true));
}

fn assert_workspace_released_response(response: plugin_runtime::PluginResponse) {
    assert!(matches!(
        response.result,
        plugin_runtime::PluginResponseResult::Error { error }
            if error.code == NATIVE_PLUGIN_WORKSPACE_RELEASED_CODE
    ));
}

#[gpui::test]
fn release_shutdown_is_idempotent_and_aborts_runtime_producers(cx: &mut TestAppContext) {
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("plugin entity test runtime"),
    );
    let entity = cx.new(|cx| {
        PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
    });
    let shutdown_invocations = Arc::new(AtomicUsize::new(0));
    let shutdown_targets = Arc::new(AtomicUsize::new(0));
    entity.update(cx, |entity, cx| {
        entity.release_shutdown_invocations = Some(Arc::clone(&shutdown_invocations));
        entity.release_shutdown_targets = Some(Arc::clone(&shutdown_targets));
        entity
            .active_runtime_plugin_ids
            .insert("plugin.release".to_string());
        // No workspace-wide pump runs while idle. Activate a real per-instance
        // pump alongside the pending producer before testing shutdown.
        assert!(entity.owned_tasks.lock().unwrap().is_empty());
        let queue = activation::InvocationQueue::default();
        let lifetime = queue.lifetime.clone();
        entity
            .invocation_queues
            .insert("plugin.release".to_owned(), queue);
        entity.schedule_runtime_pushes(
            entity.runtime_hosts.for_plugin("plugin.release"),
            lifetime.clone(),
        );
        entity.manager_operation_in_flight = true;
        entity.configure_subscription_samples(
            vec![(
                PluginSubscriptionSample::Layout,
                serde_json::json!({"activeTabId": "tab-release"}),
            )],
            None,
            cx,
        );
        assert!(entity.subscription_sampler_running);
        assert!(entity.subscription_sampler_task.is_some());
        entity.spawn_owned_task(std::future::pending::<()>());
        assert_eq!(
            entity
                .owned_tasks
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .len(),
            2
        );
        assert!(entity.begin_release_shutdown());
        assert!(lifetime.is_cancelled());
        assert!(!entity.begin_release_shutdown());
        assert!(
            entity
                .owned_tasks
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .is_empty()
        );
        assert!(!entity.subscription_sampler_running);
        assert!(entity.subscription_sampler_task.is_none());
        assert!(entity.subscription_samples.is_empty());
        assert!(!entity.manager_operation_in_flight);
        assert!(!entity.start_runtime_services());
        entity.configure_subscription_samples(
            vec![(PluginSubscriptionSample::Layout, serde_json::json!({}))],
            None,
            cx,
        );
        assert!(!entity.subscription_sampler_running);
    });

    assert_eq!(shutdown_invocations.load(Ordering::SeqCst), 1);
    assert_eq!(shutdown_targets.load(Ordering::SeqCst), 1);
}

#[gpui::test]
fn last_entity_owner_release_rejects_pending_requests_and_stops_waiters(cx: &mut TestAppContext) {
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("plugin entity test runtime"),
    );
    let entity = cx.new(|cx| {
        PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
    });
    let shutdown_invocations = Arc::new(AtomicUsize::new(0));
    let shutdown_targets = Arc::new(AtomicUsize::new(0));
    let senders = entity.read_with(cx, |entity, _cx| entity.runtime_request_senders());
    let (active_confirm_tx, active_confirm_rx) = std::sync::mpsc::channel();
    let (queued_confirm_tx, queued_confirm_rx) = std::sync::mpsc::channel();
    let (terminal_response_tx, terminal_response_rx) = std::sync::mpsc::channel();
    let (sync_response_tx, sync_response_rx) = std::sync::mpsc::channel();
    senders
        .confirm
        .send(NativePluginConfirmRequest {
            plugin_id: "plugin.release".to_string(),
            request_id: "confirm-active".to_string(),
            title: "Active".to_string(),
            description: "Already answered before release".to_string(),
            response_tx: active_confirm_tx,
        })
        .expect("active confirm request");
    senders
        .confirm
        .send(NativePluginConfirmRequest {
            plugin_id: "plugin.release".to_string(),
            request_id: "confirm-queued".to_string(),
            title: "Queued".to_string(),
            description: "Rejected on release".to_string(),
            response_tx: queued_confirm_tx,
        })
        .expect("queued confirm request");
    senders
        .terminal
        .send(NativePluginTerminalRequest {
            plugin_id: "plugin.release".to_string(),
            request_id: "terminal-release".to_string(),
            action: NativePluginTerminalAction::ClearBuffer {
                node_id: "node-release".to_string(),
            },
            response_tx: terminal_response_tx,
        })
        .expect("terminal request");
    senders
        .sync
        .send(NativePluginSyncRequest {
            request_id: "sync-release".to_string(),
            action: NativePluginSyncAction::ReportProgress {
                plugin_id: "plugin.release".to_string(),
                registration_id: "progress-release".to_string(),
                value: serde_json::json!({"current": 1}),
            },
            response_tx: sync_response_tx,
        })
        .expect("sync request");

    entity.update(cx, |entity, _cx| {
        entity.release_shutdown_invocations = Some(Arc::clone(&shutdown_invocations));
        entity.release_shutdown_targets = Some(Arc::clone(&shutdown_targets));
        entity
            .active_runtime_plugin_ids
            .insert("plugin.release".to_string());
        assert!(entity.promote_confirm_request());
        assert!(entity.begin_confirm_exit(true).is_some());
    });
    let (manager_wake, runtime_delivery_wake, runtime_request_wake, oxide_import_wake) =
        cx.read(|cx| {
            let entity = entity.read(cx);
            (
                entity.manager_delivery_tx.wake(),
                entity.runtime_delivery_tx.wake(),
                entity.runtime_request_wake.clone(),
                entity.oxide_import_delivery_tx.wake(),
            )
        });

    let retained_for_detached_window = entity.clone();
    drop(entity);
    cx.update(|_cx| {});
    cx.run_until_parked();

    // Closing one window cannot stop plugins while a detached owner retains the Entity.
    assert_eq!(shutdown_invocations.load(Ordering::SeqCst), 0);
    assert!(!manager_wake.is_stopped());
    assert_eq!(active_confirm_rx.try_recv(), Ok(true));
    assert!(queued_confirm_rx.try_recv().is_err());
    assert!(terminal_response_rx.try_recv().is_err());
    assert!(sync_response_rx.try_recv().is_err());

    drop(retained_for_detached_window);
    cx.update(|_cx| {});
    cx.run_until_parked();

    // Releasing the final shared owner ends delivery and rejects every pending action.
    assert!(manager_wake.is_stopped());
    assert!(runtime_delivery_wake.is_stopped());
    assert!(runtime_request_wake.is_stopped());
    assert!(oxide_import_wake.is_stopped());
    assert_eq!(shutdown_invocations.load(Ordering::SeqCst), 1);
    assert_eq!(shutdown_targets.load(Ordering::SeqCst), 1);
    assert_eq!(queued_confirm_rx.try_recv(), Ok(false));
    assert_workspace_released_response(
        terminal_response_rx
            .try_recv()
            .expect("terminal release response"),
    );
    assert_workspace_released_response(sync_response_rx.try_recv().expect("sync release response"));
    assert!(matches!(
        active_confirm_rx.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Disconnected)
    ));
}

#[gpui::test]
fn subscription_sampling_state_and_lifecycle_are_entity_owned(cx: &mut TestAppContext) {
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("plugin entity test runtime"),
    );
    let entity = cx.new(|cx| {
        PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
    });
    let initial_layout = serde_json::json!({"tabCount": 1});
    entity.update(cx, |entity, cx| {
        assert!(entity.start_runtime_services());
        assert!(!entity.start_runtime_services());
        entity.configure_subscription_samples(
            vec![(PluginSubscriptionSample::Layout, initial_layout.clone())],
            Some(7),
            cx,
        );
        assert!(entity.subscription_sampler_running);
        assert_eq!(
            entity.subscription_samples(),
            vec![PluginSubscriptionSample::Layout]
        );

        let (previous, unchanged) = entity
            .update_subscription_snapshot(PluginSubscriptionSample::Layout, initial_layout.clone());
        assert!(previous.is_none());
        assert_eq!(unchanged, initial_layout);

        let next_layout = serde_json::json!({"tabCount": 2});
        let (previous, current) = entity
            .update_subscription_snapshot(PluginSubscriptionSample::Layout, next_layout.clone());
        assert_eq!(previous, Some(serde_json::json!({"tabCount": 1})));
        assert_eq!(current, next_layout);

        let now = cx.background_executor().now();
        assert!(entity.transfer_progress_due(Duration::from_secs(1), now));
        assert!(!entity.transfer_progress_due(Duration::from_secs(1), now));
        assert!(entity.runtime_profiler_metrics_due(Duration::from_secs(1), now));
        assert!(!entity.runtime_profiler_metrics_due(Duration::from_secs(1), now));
        assert_eq!(entity.advance_event_log_last_id(9), 7);

        entity.configure_subscription_samples(Vec::new(), None, cx);
        assert!(!entity.subscription_sampler_running);
        assert!(entity.subscription_samples().is_empty());
    });

    use PluginSubscriptionSample::{Ai, Layout, Profiler};
    let metrics =
        |timestamp| serde_json::json!([{"nodeId":"node-a","metrics":{"timestamp":timestamp}}]);
    let mut events = cx.events::<PluginWorkspaceEvent, _>(&entity);
    entity.update(cx, |entity, cx| {
        entity.configure_subscription_samples(
            vec![
                (Layout, initial_layout),
                (Profiler, metrics(0)),
                (Ai, serde_json::json!([])),
            ],
            None,
            cx,
        );
        entity.request_subscription_samples(&[Ai]);
        entity.request_subscription_samples(&[Ai]);
    });
    cx.run_until_parked();
    assert_eq!(
        events.try_recv().unwrap(),
        PluginWorkspaceEvent::RuntimeSubscriptionSampleDue
    );
    entity.update(cx, |entity, cx| {
        assert_eq!(entity.take_pending_subscription_samples(), vec![Ai]);
        let first = entity.record_sample(Profiler, metrics(1), cx).unwrap();
        assert_eq!(first.next, metrics(1));
        assert!(entity.record_sample(Profiler, metrics(2), cx).is_none());
        // An unrelated registration must not consume a pending change or reset the deadline.
        entity.configure_subscription_samples(
            vec![
                (Layout, serde_json::json!({"tabCount": 3})),
                (Profiler, metrics(2)),
                (Ai, serde_json::json!([])),
            ],
            None,
            cx,
        );
    });
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(900));
    cx.run_until_parked();
    assert!(events.try_recv().is_err());
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    assert_eq!(
        events.try_recv().unwrap(),
        PluginWorkspaceEvent::RuntimeSubscriptionSampleDue
    );
    entity.update(cx, |entity, cx| {
        assert_eq!(entity.take_pending_subscription_samples(), vec![Profiler]);
        let final_change = entity.record_sample(Profiler, metrics(2), cx).unwrap();
        assert_eq!(final_change.previous, Some(metrics(1)));
        assert_eq!(final_change.next, metrics(2));
        assert!(entity.record_sample(Profiler, metrics(3), cx).is_none());
        entity.configure_subscription_samples(Vec::new(), None, cx);
    });
    cx.executor().advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert!(events.try_recv().is_err());
}
