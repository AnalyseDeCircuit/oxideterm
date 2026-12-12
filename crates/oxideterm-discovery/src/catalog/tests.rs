use super::*;
use ProviderAvailability::{Active, AwaitingActivation, Unavailable};
use oxideterm_connections::ConnectionStore;
use tokio::sync::{mpsc, oneshot};

type PageReply = oneshot::Sender<Result<DiscoveryPage, DiscoveryFailure>>;

struct PageCall {
    refresh: String,
    cursor: Option<String>,
    reply: PageReply,
}

struct ProviderEndpoint {
    actions: mpsc::UnboundedSender<(String, oneshot::Sender<Result<(), DiscoveryFailure>>)>,
    pages: mpsc::UnboundedSender<PageCall>,
    canceled: mpsc::UnboundedSender<String>,
}

#[async_trait::async_trait]
impl DiscoveryProvider for ProviderEndpoint {
    fn generation(&self) -> u64 {
        1
    }
    fn supports_source_action(&self, action_id: &str) -> bool {
        action_id == "configureKey"
    }
    async fn source_action(
        &self,
        _: &DiscoverySource,
        action_id: &str,
        _: CancellationToken,
    ) -> Result<(), DiscoveryFailure> {
        let (reply, response) = oneshot::channel();
        self.actions
            .send((action_id.to_owned(), reply))
            .map_err(|_| DiscoveryFailure::Unavailable)?;
        response.await.map_err(|_| DiscoveryFailure::Unavailable)?
    }
    async fn list(
        &self,
        _: &DiscoverySource,
        refresh: &str,
        cursor: Option<String>,
        _: &CancellationToken,
    ) -> Result<DiscoveryPage, DiscoveryFailure> {
        let (reply, response) = oneshot::channel();
        self.pages
            .send(PageCall {
                refresh: refresh.to_owned(),
                cursor,
                reply,
            })
            .map_err(|_| DiscoveryFailure::Unavailable)?;
        response.await.map_err(|_| DiscoveryFailure::Unavailable)?
    }

    async fn cancel_list(&self, _: &DiscoverySource, refresh: &str) {
        let _ = self.canceled.send(refresh.to_owned());
    }
}

struct Endpoint {
    provider: Provider,
    actions: mpsc::UnboundedReceiver<(String, oneshot::Sender<Result<(), DiscoveryFailure>>)>,
    pages: mpsc::UnboundedReceiver<PageCall>,
    canceled: mpsc::UnboundedReceiver<String>,
}

impl Endpoint {
    fn new() -> Self {
        let (actions, action_calls) = mpsc::unbounded_channel();
        let (pages, page_calls) = mpsc::unbounded_channel();
        let (canceled, cancellations) = mpsc::unbounded_channel();
        Self {
            provider: Arc::new(ProviderEndpoint {
                actions,
                pages,
                canceled,
            }),
            actions: action_calls,
            pages: page_calls,
            canceled: cancellations,
        }
    }

    async fn next_page(&mut self) -> PageCall {
        tokio::time::timeout(Duration::from_secs(1), self.pages.recv())
            .await
            .expect("expected an enumeration before the next scheduled interval")
            .unwrap()
    }
}

fn clock() -> Arc<Runtime> {
    Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .unwrap(),
    )
}

fn page(id: &str, next: Option<&str>) -> DiscoveryPage {
    DiscoveryPage {
        targets: vec![DiscoveryTarget {
            id: id.to_owned(),
            label: id.to_owned(),
            detail: None,
            scope: None,
            group_paths: vec![],
            tags: Vec::new(),
            target_revision: Some("revision-1".into()),
        }],
        next_cursor: next.map(str::to_owned),
    }
}

fn source() -> DiscoverySource {
    DiscoverySource {
        id: "inventory".into(),
        name: "Hosts".into(),
        ..Default::default()
    }
}

#[test]
fn shared_login_is_bound_to_the_current_source_target_and_endpoint() {
    let runtime = clock();
    let dir = tempfile::tempdir().unwrap();
    let service = DiscoveryService::shared(&dir.path().join("library"), &runtime);
    runtime.block_on(async {
        let mut endpoint = Endpoint::new();
        let mut src = source();
        src.config = serde_json::json!({"sharedCredentialId":"provider-choice"});
        src.ssh_preferences.shared_credential_id = Some("local-choice".into());
        service.configure(vec![(src.clone(), Active(endpoint.provider.clone()))]);
        let mut changes = service.subscribe();
        service.request_directory("inventory", true);
        let request = endpoint.next_page().await;
        changes.borrow_and_update();
        request.reply.send(Ok(page("asset", None))).unwrap();
        changes.changed().await.unwrap();
        let origin = crate::DiscoveryOrigin::new(
            "inventory".into(),
            "asset".into(),
            service.epoch("inventory").unwrap(),
        )
        .with_target_revision(&service, Some("revision-1".into()))
        .with_endpoint("original.example".into(), 2222, Some("operator".into()));
        let accepts =
            |id: Option<&str>, host, port, user| origin.permits_ssh_login(id, host, port, user);
        assert!(accepts(
            Some("local-choice"),
            "original.example",
            2222,
            "operator"
        ));
        assert!(!accepts(
            Some("provider-choice"),
            "original.example",
            2222,
            "operator"
        ));
        assert!(!accepts(None, "original.example", 2222, "operator"));
        assert!(!accepts(
            Some("local-choice"),
            "redirected.example",
            2222,
            "operator"
        ));
        assert!(!accepts(
            Some("local-choice"),
            "original.example",
            22,
            "operator"
        ));
        assert!(!accepts(
            Some("local-choice"),
            "original.example",
            2222,
            "another"
        ));
        src.ssh_preferences.shared_credential_id = Some("replacement".into());
        service.configure(vec![(src, Active(endpoint.provider.clone()))]);
        assert!(!accepts(
            Some("local-choice"),
            "original.example",
            2222,
            "operator"
        ));
        assert!(!accepts(
            Some("replacement"),
            "original.example",
            2222,
            "operator"
        ));
    });
}

#[test]
fn discovery_refresh_retires_directory_reuse_when_a_target_revision_changes() {
    let runtime = clock();
    let dir = tempfile::tempdir().unwrap();
    let service = DiscoveryService::shared(&dir.path().join("library"), &runtime);
    runtime.block_on(async {
        let mut endpoint = Endpoint::new();
        service.configure(vec![(source(), Active(endpoint.provider.clone()))]);
        let mut changes = service.subscribe();
        service.request_directory("inventory", true);
        let first = endpoint.next_page().await;
        changes.borrow_and_update();
        first.reply.send(Ok(page("asset", None))).unwrap();
        changes.changed().await.unwrap();
        let origin = crate::DiscoveryOrigin::new(
            "inventory".into(),
            "asset".into(),
            service.epoch("inventory").unwrap(),
        )
        .with_target_revision(&service, Some("revision-1".into()))
        .with_session_identity(Some("operator".into()))
        .with_directory_reuse(true, Default::default());
        origin.connected();
        assert!(origin.allows_directory_reuse());

        for (revision, reusable) in [
            ("revision-1", true),
            ("revision-2", false),
            ("revision-1", false),
        ] {
            let mut result = page("asset", None);
            result.targets[0].group_paths = vec![vec![crate::DiscoveryGroupSegment {
                id: "rotated".into(),
                label: "New placement".into(),
            }]];
            result.targets[0].label = "Renamed asset".into();
            result.targets[0].target_revision = Some(revision.into());
            service.request_directory("inventory", true);
            let call = endpoint.next_page().await;
            changes.borrow_and_update();
            call.reply.send(Ok(result)).unwrap();
            changes.changed().await.unwrap();
            assert_eq!(origin.allows_directory_reuse(), reusable);
            let replacement =
                crate::DiscoveryOrigin::new("inventory".into(), "asset".into(), origin.epoch)
                    .with_target_revision(&service, Some(revision.into()))
                    .with_session_identity(Some("operator".into()));
            assert_eq!(
                origin.same_access_identity(&replacement),
                reusable.then_some(true)
            );
        }
        assert!(origin.allows_target_operations());
    });
}

#[test]
fn discovery_online_reuse_expires_with_route_or_issuer_but_cannot_authorize_a_new_handshake() {
    use crate::DiscoveryOrigin;
    let runtime = clock();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library");
    let service = DiscoveryService::shared(&path, &runtime);
    let mut endpoint = Endpoint::new();
    let issuer = CancellationToken::new();
    let origin = runtime.block_on(async {
        service.configure(vec![(source(), Active(endpoint.provider.clone()))]);
        let mut changes = service.subscribe();
        service.request_directory("inventory", true);
        let call = endpoint.next_page().await;
        changes.borrow_and_update();
        call.reply.send(Ok(page("asset", None))).unwrap();
        changes.changed().await.unwrap();
        DiscoveryOrigin::new(
            "inventory".into(),
            "asset".into(),
            service.epoch("inventory").unwrap(),
        )
        .with_target_revision(&service, Some("revision-1".into()))
        .with_directory_reuse(true, issuer.clone())
    });
    assert!(origin.can_handshake());
    origin.connected();
    assert!(!origin.can_handshake());
    assert!(origin.allows_directory_reuse());
    let inherited_route = origin.clone().with_global_proxy(&None);
    assert!(inherited_route.consumer_authority_current());
    let config = serde_json::from_value(
        serde_json::json!({"protocol":"socks5","host":"relay.example","port":1080}),
    )
    .unwrap();
    service.set_global_proxy(&Some(config));
    assert!(!inherited_route.consumer_authority_current());
    assert!(origin.consumer_authority_current());
    issuer.cancel();
    assert!(!origin.allows_directory_reuse());
    assert!(origin.allows_target_operations());
}

#[test]
fn windows_share_a_refresh_and_leave_the_saved_library_untouched() {
    let runtime = clock();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let first = DiscoveryService::shared(&path, &runtime);
    let second = DiscoveryService::shared(&path, &runtime);
    runtime.block_on(async {
        let mut endpoint = Endpoint::new();
        let src = source();
        std::fs::write(&path, br#"{"connections":[{"id":"manual","name":"temporary","host":"manual.example","username":"ops","auth":{"type":"agent"},"created_at":"2026-01-01T00:00:00Z"}]}"#).unwrap();
        for window in [&first, &second] {
            window.configure(vec![(src.clone(), Active(endpoint.provider.clone()))]);
        }
        assert!(second.visible_entries().is_empty());
        let before = std::fs::read(&path).unwrap();
        let mut changes = first.subscribe();
        second.ensure_visible();
        changes.changed().await.unwrap();
        let start = endpoint.next_page().await;
        first.request_directory("inventory", true);
        let grouped = |id, next| {
            let mut result = page(id, next);
            result.targets[0].group_paths = vec![vec![crate::DiscoveryGroupSegment { id: "shared".into(), label: "On call".into() }]];
            result
        };
        start.reply.send(Ok(grouped("temporary", Some("more")))).unwrap();
        let last = endpoint.next_page().await;
        assert_eq!(last.refresh, start.refresh);
        assert_eq!(last.cursor.as_deref(), Some("more"));
        second.request_directory("inventory", true);
        assert!(second.visible_entries().is_empty());
        last.reply.send(Ok(grouped("second", None))).unwrap();
        changes.changed().await.unwrap();
        tokio::task::yield_now().await;
        let snapshot = first.snapshot("inventory").unwrap();
        assert!(!snapshot.refreshing);
        assert_eq!(
            snapshot.targets.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(),
            ["second", "temporary"]
        );
        assert!(endpoint.pages.try_recv().is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);

        let entries = second.visible_entries();
        let epoch = first.epoch("inventory").unwrap();
        let grant = first.authority("inventory", epoch).unwrap();
        second.configure(vec![(src.clone(), AwaitingActivation)]);
        assert_eq!(second.visible_entries(), entries);
        assert!(!grant.is_cancelled());
        assert_eq!(
            entries.iter().map(|entry| entry.target_id.as_str()).collect::<Vec<_>>(),
            ["second", "temporary"]
        );
        let disabled = DiscoverySource { enabled: false, ..src };
        first.configure(vec![(disabled, Active(endpoint.provider.clone()))]);
        second.ensure_visible();
        assert!(second.visible_entries().is_empty());
        assert!(!second.snapshot("inventory").unwrap().refreshing);
    });
}

#[test]
fn changing_the_open_binding_preserves_an_inflight_directory_page() {
    let runtime = clock();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let service = DiscoveryService::shared(&path, &runtime);
    runtime.block_on(async {
        let mut endpoint = Endpoint::new();
        let mut src = source();
        service.configure(vec![(src.clone(), Active(endpoint.provider.clone()))]);
        service.request_directory("inventory", true);
        let directory = endpoint.next_page().await;
        src.ssh_preferences.skip_connection_form = true;
        service.configure(vec![(src.clone(), Active(endpoint.provider.clone()))]);
        let mut changes = service.subscribe();
        directory
            .reply
            .send(Ok(page("directory-only", None)))
            .unwrap();
        changes.changed().await.unwrap();
        assert_eq!(service.visible_entries()[0].target_id, "directory-only");
        let grant = service
            .authority("inventory", service.epoch("inventory").unwrap())
            .unwrap();
        service.configure(vec![(src, Unavailable)]);
        assert!(grant.is_cancelled());
        assert!(service.visible_entries().is_empty());
    });
}

#[test]
fn advancing_cursors_expire_at_the_round_deadline_then_retry_from_the_last_complete_snapshot() {
    let runtime = clock();
    let dir = tempfile::tempdir().unwrap();
    let service = DiscoveryService::shared(&dir.path().join("connections.json"), &runtime);
    runtime.block_on(async {
        let mut endpoint = Endpoint::new();
        let src = DiscoverySource {
            refresh_minutes: std::num::NonZeroU32::new(1),
            ..source()
        };
        service.configure(vec![(src, Active(endpoint.provider.clone()))]);
        service.request_directory("inventory", false);
        let mut changes = service.subscribe();
        endpoint
            .pages
            .recv()
            .await
            .unwrap()
            .reply
            .send(Ok(page("last-complete", None)))
            .unwrap();
        changes.changed().await.unwrap();
        service.request_directory("inventory", true);
        changes.changed().await.unwrap();
        let mut pending = endpoint.pages.recv().await.unwrap();
        let refresh = pending.refresh.clone();
        for n in 1..=11 {
            tokio::time::advance(Duration::from_secs(10)).await;
            let cursor = format!("next-{n}");
            pending
                .reply
                .send(Ok(page("partial", Some(&cursor))))
                .unwrap();
            pending = endpoint.pages.recv().await.unwrap();
            assert_eq!(pending.cursor.as_deref(), Some(cursor.as_str()));
            assert_eq!(pending.refresh, refresh);
        }
        tokio::time::advance(Duration::from_secs(10)).await;
        assert_eq!(endpoint.canceled.recv().await.unwrap(), refresh);
        let _ = pending.reply.send(Ok(page("late", None)));
        changes.changed().await.unwrap();
        let snapshot = service.snapshot("inventory").unwrap();
        assert_eq!(snapshot.failure, Some(DiscoveryFailure::Unavailable));
        assert_eq!(
            snapshot
                .targets
                .iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>(),
            ["last-complete"]
        );
        tokio::time::advance(Duration::from_secs(59)).await;
        assert!(endpoint.pages.try_recv().is_err());
        tokio::time::advance(Duration::from_secs(1)).await;
        let retry = endpoint.pages.recv().await.unwrap();
        changes.changed().await.unwrap();
        assert!(service.snapshot("inventory").unwrap().refreshing);
        assert_ne!(retry.refresh, refresh);
        assert_eq!(retry.cursor, None);
        retry.reply.send(Ok(page("recovered", None))).unwrap();
        changes.changed().await.unwrap();
        assert_eq!(service.visible_entries()[0].target_id, "recovered");
    });
}

#[test]
fn only_a_complete_manual_refresh_restores_access_to_the_source() {
    let runtime = clock();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let service = DiscoveryService::shared(&path, &runtime);
    let second_window = DiscoveryService::shared(&path, &runtime);
    runtime.block_on(async {
        let mut endpoint = Endpoint::new();
        let mut changes = service.subscribe();
        let mut source = source();
        service.configure(vec![(source.clone(), Active(endpoint.provider.clone()))]);
        let mut other_process = Endpoint::new();
        second_window.configure(vec![(
            source.clone(),
            Active(other_process.provider.clone()),
        )]);
        service.request_directory("inventory", true);
        let first_refresh = endpoint.next_page().await;
        let failure = DiscoveryFailure::Provider(oxideterm_plugin_protocol::PluginError::runtime(
            "sourceAccessLost",
            "Configure your access key",
        ));
        assert!(service.source_action("inventory", "unknown").is_none());
        let (_, task) = second_window
            .source_action("inventory", "configureKey")
            .unwrap();
        let (id, action_reply) = endpoint.actions.recv().await.unwrap();
        assert_eq!(id, "configureKey");
        action_reply.send(Err(failure.clone())).unwrap();
        assert_eq!(task.await.unwrap(), Err(failure.clone()));
        assert!(service.epoch("inventory").is_some());

        first_refresh.reply.send(Err(failure.clone())).unwrap();
        while service.snapshot("inventory").unwrap().failure.as_ref() != Some(&failure) {
            changes.changed().await.unwrap();
        }
        assert_eq!(endpoint.canceled.try_recv().unwrap(), first_refresh.refresh);
        assert!(service.epoch("inventory").is_none());
        let (_, task) = second_window
            .source_action("inventory", "configureKey")
            .unwrap();
        let (id, action_reply) = endpoint.actions.recv().await.unwrap();
        assert_eq!(id, "configureKey");
        action_reply.send(Ok(())).unwrap();
        task.await.unwrap().unwrap();
        assert!(matches!(
            other_process.actions.try_recv(),
            Err(mpsc::error::TryRecvError::Empty)
        ));

        let (receipt, pending_action) = service.source_action("inventory", "configureKey").unwrap();
        let (_, old_action) = endpoint.actions.recv().await.unwrap();
        source.config = serde_json::json!({"root/site": "updated.example"});
        service.configure(vec![(source, Active(endpoint.provider.clone()))]);
        old_action.send(Ok(())).unwrap();
        pending_action.await.unwrap().unwrap();
        assert!(receipt.is_cancelled());
        service.ensure_visible();
        tokio::time::advance(Duration::from_secs(30)).await;
        tokio::task::yield_now().await;
        assert!(matches!(
            endpoint.pages.try_recv(),
            Err(mpsc::error::TryRecvError::Empty)
        ));
        service.request_directory("inventory", true);
        let first = endpoint.next_page().await;
        first.reply.send(Ok(page("current", Some("next")))).unwrap();
        let last = endpoint.next_page().await;
        assert_eq!(last.refresh, first.refresh);
        assert_eq!(last.cursor.as_deref(), Some("next"));
        assert!(!service.can_open("inventory", "current"));
        last.reply.send(Ok(page("other", None))).unwrap();
        while !service.can_open("inventory", "current") {
            changes.changed().await.unwrap();
        }
        assert!(service.can_open("inventory", "current"));
    });
}

#[test]
fn revocation_removes_snapshot_and_late_pages_cannot_restore_open_authority() {
    let runtime = clock();
    let dir = tempfile::tempdir().unwrap();
    let service = DiscoveryService::shared(&dir.path().join("connections.json"), &runtime);
    runtime.block_on(async {
        let mut endpoint = Endpoint::new();
        service.configure(vec![(source(), Active(endpoint.provider.clone()))]);
        let mut changes = service.subscribe();
        service.request_directory("inventory", true);
        changes.changed().await.unwrap();
        endpoint
            .pages
            .recv()
            .await
            .unwrap()
            .reply
            .send(Ok(page("old", None)))
            .unwrap();
        changes.changed().await.unwrap();
        let old_epoch = service.epoch("inventory").unwrap();
        let old_authority = service.authority("inventory", old_epoch).unwrap();
        service.request_directory("inventory", true);
        let stale = endpoint.pages.recv().await.unwrap();
        let denied = DiscoveryFailure::Provider(oxideterm_plugin_protocol::PluginError::runtime(
            "sourceAccessLost",
            "Restore access to this organization",
        ));
        service.report_failure("inventory", old_epoch, denied.clone());
        let _ = stale.reply.send(Ok(page("late", None)));
        tokio::task::yield_now().await;
        assert!(old_authority.is_cancelled());
        assert!(!service.can_open("inventory", "old"));
        assert!(service.visible_entries().is_empty());
        assert_eq!(service.snapshot("inventory").unwrap().failure, Some(denied));
        service.request_directory("inventory", true);
        let verified = endpoint.pages.recv().await.unwrap();
        assert_ne!(verified.refresh, stale.refresh);
        changes.borrow_and_update();
        verified.reply.send(Ok(page("new", None))).unwrap();
        changes.changed().await.unwrap();
        assert!(service.can_open("inventory", "new"));
        assert!(service.acquire("inventory", old_epoch).is_none());
    });
}

#[test]
fn discovery_removal_drains_both_windows_and_resumes_partial_cleanup_after_restart() {
    use oxideterm_settings::SettingsStore;

    let runtime = clock();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let settings_path = dir.path().join("settings.json");
    let saved_id = String::from("ordinary");
    std::fs::write(&path, br#"{"discovery":{"sources":{"inventory":{"targets":{"build":{"connection_id":"ordinary"}}}}},"connections":[{"id":"ordinary","name":"build","host":"build.example","username":"ops","auth":{"type":"agent"},"created_at":"2026-01-01T00:00:00Z"}]}"#).unwrap();
    let mut settings = SettingsStore::load_from_path(&settings_path).unwrap();
    let mut inventory = source();
    let other = DiscoverySource {
        id: "other".into(),
        ..source()
    };
    settings.settings_mut().discovery_sources = vec![inventory.clone(), other.clone()];
    settings
        .replace_discovery_sources(settings.settings().discovery_sources.clone())
        .unwrap();
    let mut other_window_settings = SettingsStore::load_from_path(&settings_path).unwrap();
    let first = DiscoveryService::shared(&path, &runtime);
    let second = DiscoveryService::shared(&path, &runtime);
    let endpoint = Endpoint::new();
    first.configure_saved(&settings, |_| Active(endpoint.provider.clone()));
    let epoch = first.epoch("inventory").unwrap();
    let connect = |window: &DiscoveryService| {
        let mut metadata = crate::DiscoveryOrigin::new("inventory".into(), "build".into(), epoch);
        metadata.host_authorized(
            window.acquire("inventory", epoch).unwrap(),
            window.authority("inventory", epoch).unwrap(),
        );
        let transport = metadata.claim_transport_ownership().unwrap();
        (metadata.clone(), transport)
    };
    let (left_metadata, left) = connect(&first);
    let (right_metadata, right) = connect(&second);
    assert!(
        first
            .begin_remove("inventory", &mut settings)
            .unwrap()
            .is_none()
    );
    drop(left);
    assert!(
        first
            .begin_remove("inventory", &mut settings)
            .unwrap()
            .is_none()
    );
    drop(right);

    let backup = settings_path.with_extension("backup");
    std::fs::rename(&settings_path, &backup).unwrap();
    std::fs::create_dir(&settings_path).unwrap();
    assert!(first.begin_remove("inventory", &mut settings).is_err());
    assert_eq!(second.epoch("inventory"), Some(epoch));
    assert!(settings.settings().discovery_sources[0].enabled);
    std::fs::remove_dir(&settings_path).unwrap();
    std::fs::rename(&backup, &settings_path).unwrap();

    let in_progress = second.track_open("inventory", epoch).unwrap();
    inventory.config = serde_json::json!({"scope":"changed"});
    first.configure(vec![
        (inventory, Active(endpoint.provider.clone())),
        (other.clone(), Unavailable),
    ]);
    let mut drained = first
        .begin_remove("inventory", &mut settings)
        .unwrap()
        .unwrap();
    drop((left_metadata, right_metadata));
    assert!(second.epoch("inventory").is_none());
    assert!(!drained.has_changed().unwrap());
    drop(in_progress);
    runtime.block_on(async { assert!(drained.changed().await.is_err()) });
    std::fs::rename(&settings_path, &backup).unwrap();
    std::fs::create_dir(&settings_path).unwrap();
    assert!(first.finish_remove("inventory", &mut settings).is_err());
    std::fs::remove_dir(&settings_path).unwrap();
    std::fs::rename(backup, &settings_path).unwrap();
    other_window_settings.settings_mut().terminal.font_size = 19;
    other_window_settings.save().unwrap();
    drop((first, second));

    let mut settings = SettingsStore::load_from_path(&settings_path).unwrap();
    let restarted = DiscoveryService::shared(&path, &runtime);
    restarted.configure_saved(&settings, |_| Active(endpoint.provider.clone()));
    let pending = restarted.source("inventory").unwrap();
    assert!(pending.removal_pending && !pending.enabled);
    assert!(restarted.epoch("inventory").is_none());
    let drained = restarted
        .begin_remove("inventory", &mut settings)
        .unwrap()
        .unwrap();
    assert!(drained.has_changed().is_err());
    restarted.finish_remove("inventory", &mut settings).unwrap();
    let mut preferences = other_window_settings.settings().clone();
    preferences.terminal.font_size = 20;
    other_window_settings.replace_and_save(preferences).unwrap();
    let persisted = SettingsStore::load_from_path(settings_path).unwrap();
    assert_eq!(persisted.settings().terminal.font_size, 20);
    assert_eq!(persisted.settings().discovery_sources, [other]);
    assert_eq!(
        ConnectionStore::load_read_only(path)
            .unwrap()
            .get(&saved_id)
            .unwrap()
            .host,
        "build.example"
    );
}

fn ids(targets: &[DiscoveryTarget]) -> Vec<&str> {
    targets.iter().map(|t| t.id.as_str()).collect()
}

fn cache_files(dir: &Path) -> Vec<PathBuf> {
    // A temporary file of an in-flight store is not a copy.
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| {
                    !path
                        .file_name()
                        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
                })
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files
}

// The copy is stored from the blocking pool after the round completes, so tests wait for the
// durable side effect instead of assuming it landed together with the change notification.
// The job is handed over by a task of the current-thread runtime, so the wait must drive it:
// sleeping alone would leave the store unsubmitted.
fn wait_for_copy(runtime: &Runtime, dir: &Path, contains: &str) -> Vec<u8> {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let files = cache_files(dir);
        assert!(files.len() <= 1, "expected at most one local catalog copy");
        if let [path] = files.as_slice()
            && let Ok(bytes) = std::fs::read(path)
            && String::from_utf8_lossy(&bytes).contains(contains)
        {
            return bytes;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "local catalog copy containing {contains:?} was not stored"
        );
        runtime.block_on(async { tokio::task::yield_now().await });
        std::thread::sleep(Duration::from_millis(5));
    }
}

// Copy jobs run on the blocking pool, so tests wait for the durable side effect instead of
// assuming it landed together with the change notification, and drive the runtime because
// the removal is handed over by one of its tasks.
fn wait_for_no_copy(runtime: &Runtime, dir: &Path) {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !cache_files(dir).is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "the local catalog copy was not removed"
        );
        runtime.block_on(async { tokio::task::yield_now().await });
        std::thread::sleep(Duration::from_millis(5));
    }
}

// A store job keeps its service alive until its blocking write and directory sync return, so
// `shared` can hand back the previous window for a short while. A restart fixture needs the
// instance without that window's slots, otherwise it silently reuses the finished catalog.
fn cold_service(runtime: &Arc<Runtime>, path: &Path) -> Arc<DiscoveryService> {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let service = DiscoveryService::shared(path, runtime);
        if service.snapshot("inventory").is_none() {
            return service;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the previous discovery service was still alive"
        );
        drop(service);
        runtime.block_on(async { tokio::task::yield_now().await });
        std::thread::sleep(Duration::from_millis(5));
    }
}

// The copy is read on the blocking pool, so tests drive the runtime until the restored
// catalog is published or the real-time deadline passes.
fn wait_for_restore(runtime: &Runtime, service: &DiscoveryService) -> CatalogSnapshot {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(snapshot) = service.snapshot("inventory")
            && snapshot.complete
        {
            return snapshot;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the local catalog copy was not restored"
        );
        runtime.block_on(async { tokio::task::yield_now().await });
        std::thread::sleep(Duration::from_millis(5));
    }
}

// Visibility requested without a usable copy must still produce a listing when no read was
// pending; the deferred request that a landed but unusable read re-issues is covered by the
// missing-copy test.
fn visibility_lists_without_a_copy(
    runtime: &Runtime,
    service: &DiscoveryService,
    endpoint: &mut Endpoint,
) -> PageCall {
    service.ensure_visible();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !service.snapshot("inventory").unwrap().refreshing {
        assert!(
            std::time::Instant::now() < deadline,
            "visibility did not request a listing without a usable copy"
        );
        runtime.block_on(async { tokio::task::yield_now().await });
        std::thread::sleep(Duration::from_millis(5));
    }
    runtime.block_on(endpoint.next_page())
}

#[test]
fn local_catalog_copy_restores_without_a_request_and_tracks_the_latest_complete_success() {
    let runtime = clock();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let cache_dir = dir.path().join("discovery-catalog");
    let mut src = source();
    src.persist_catalog = true;
    // Both values reach the listing request; neither may appear in the local copy.
    src.config = serde_json::json!({
        "root/site": "site-sentinel.example",
        "root/token": {"discoverySecret": "reference-sentinel"}
    });
    let (refreshed_at, copy) = {
        let service = DiscoveryService::shared(&path, &runtime);
        let mut endpoint = Endpoint::new();
        runtime.block_on(async {
            service.configure(vec![(src.clone(), Active(endpoint.provider.clone()))]);
            let mut changes = service.subscribe();
            // A forced round is what stores the copy; deferring to the pending read would wait
            // on blocking I/O while next_page's paused-clock timer expires first.
            service.request_directory("inventory", true);
            let first = endpoint.next_page().await;
            changes.borrow_and_update();
            let mut listing = page("asset", Some("more"));
            listing.targets[0].label = "Build host".into();
            listing.targets[0].detail = Some("10.0.0.8".into());
            listing.targets[0].scope = Some("dc-west".into());
            listing.targets[0].group_paths = vec![vec![crate::DiscoveryGroupSegment {
                id: "site".into(),
                label: "West".into(),
            }]];
            first.reply.send(Ok(listing)).unwrap();
            let last = endpoint.next_page().await;
            assert_eq!(last.cursor.as_deref(), Some("more"));
            changes.borrow_and_update();
            last.reply.send(Ok(page("spare", None))).unwrap();
            changes.changed().await.unwrap();
            let snapshot = service.snapshot("inventory").unwrap();
            assert!(snapshot.complete && !snapshot.refreshing);
            assert!(service.can_open("inventory", "asset"));
        });
        let copy = wait_for_copy(&runtime, &cache_dir, "Build host");
        (service.snapshot("inventory").unwrap().refreshed_at, copy)
    };
    let text = String::from_utf8(copy).unwrap();
    assert!(
        !text.contains("site-sentinel.example") && !text.contains("reference-sentinel"),
        "source configuration or secret references were stored: {text}"
    );
    let record: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(record["version"], 1);
    assert_eq!(record["sourceId"], "inventory");
    assert_eq!(
        record["refreshedAt"].as_u64(),
        refreshed_at.map(|time| {
            time.duration_since(SystemTime::UNIX_EPOCH)
                .unwrap()
                .as_secs()
        })
    );
    assert_eq!(record["targets"][0]["label"], "Build host");
    assert_eq!(record["targets"][0]["groupPaths"][0][0]["label"], "West");
    assert_eq!(record["targets"][1]["id"], "spare");

    // A restart publishes the stored copy once its read lands, without listing.
    let restarted = cold_service(&runtime, &path);
    let mut endpoint = Endpoint::new();
    restarted.configure(vec![(src.clone(), Active(endpoint.provider.clone()))]);
    // Visibility requested while the copy is still being read must not race it with a listing.
    restarted.ensure_visible();
    let restored = wait_for_restore(&runtime, &restarted);
    assert!(restored.complete && !restored.refreshing && restored.failure.is_none());
    assert_eq!(
        restored.refreshed_at,
        record["refreshedAt"]
            .as_u64()
            .map(|seconds| SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
    );
    assert_eq!(ids(&restored.targets), ["asset", "spare"]);
    assert_eq!(restored.targets[0].label, "Build host");
    assert_eq!(restored.targets[0].detail.as_deref(), Some("10.0.0.8"));
    assert_eq!(restored.targets[0].scope.as_deref(), Some("dc-west"));
    assert_eq!(
        restored.targets[0].group_paths,
        [vec![crate::DiscoveryGroupSegment {
            id: "site".into(),
            label: "West".into(),
        }]]
    );
    assert!(restarted.can_open("inventory", "spare"));
    restarted.ensure_visible();
    runtime.block_on(async { tokio::task::yield_now().await });
    assert!(matches!(
        endpoint.pages.try_recv(),
        Err(mpsc::error::TryRecvError::Empty)
    ));

    // A manual refresh replaces the copy with the latest complete success.
    runtime.block_on(async {
        let mut changes = restarted.subscribe();
        restarted.request_directory("inventory", true);
        let request = endpoint.next_page().await;
        changes.borrow_and_update();
        request.reply.send(Ok(page("replacement", None))).unwrap();
        changes.changed().await.unwrap();
        assert_eq!(
            ids(&restarted.snapshot("inventory").unwrap().targets),
            ["replacement"]
        );
    });
    let latest = wait_for_copy(&runtime, &cache_dir, "replacement");
    assert!(!String::from_utf8_lossy(&latest).contains("Build host"));

    // A transient failure keeps the in-memory catalog and the stored copy.
    runtime.block_on(async {
        let mut changes = restarted.subscribe();
        restarted.request_directory("inventory", true);
        let request = endpoint.next_page().await;
        changes.borrow_and_update();
        request
            .reply
            .send(Err(DiscoveryFailure::Unavailable))
            .unwrap();
        changes.changed().await.unwrap();
        let snapshot = restarted.snapshot("inventory").unwrap();
        assert_eq!(snapshot.failure, Some(DiscoveryFailure::Unavailable));
        assert_eq!(ids(&snapshot.targets), ["replacement"]);
    });
    assert_eq!(std::fs::read(&cache_files(&cache_dir)[0]).unwrap(), latest);
    drop((restarted, endpoint));

    let restarted = cold_service(&runtime, &path);
    restarted.configure(vec![(src, Active(Endpoint::new().provider))]);
    let snapshot = wait_for_restore(&runtime, &restarted);
    assert_eq!(ids(&snapshot.targets), ["replacement"]);
}

#[test]
fn local_catalog_copy_is_discarded_when_disabled_reconfigured_or_access_is_lost() {
    use oxideterm_settings::SettingsStore;

    async fn store_copy(
        service: &Arc<DiscoveryService>,
        endpoint: &mut Endpoint,
        source: DiscoverySource,
        target: &str,
    ) {
        service.configure(vec![(source, Active(endpoint.provider.clone()))]);
        let mut changes = service.subscribe();
        service.request_directory("inventory", true);
        let request = endpoint.next_page().await;
        changes.borrow_and_update();
        request.reply.send(Ok(page(target, None))).unwrap();
        changes.changed().await.unwrap();
    }

    let runtime = clock();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let settings_path = dir.path().join("settings.json");
    let cache_dir = dir.path().join("discovery-catalog");
    let mut settings = SettingsStore::load_from_path(&settings_path).unwrap();
    let service = DiscoveryService::shared(&path, &runtime);
    let mut endpoint = Endpoint::new();
    let mut src = source();
    src.persist_catalog = true;

    runtime.block_on(store_copy(&service, &mut endpoint, src.clone(), "first"));
    wait_for_copy(&runtime, &cache_dir, "first");
    // Turning the copy off removes it while the live catalog stays usable.
    src.persist_catalog = false;
    service.configure(vec![(src.clone(), Active(endpoint.provider.clone()))]);
    wait_for_no_copy(&runtime, &cache_dir);
    assert_eq!(
        ids(&service.snapshot("inventory").unwrap().targets),
        ["first"]
    );

    // A different listing request cannot reuse the previous copy.
    src.persist_catalog = true;
    runtime.block_on(store_copy(&service, &mut endpoint, src.clone(), "second"));
    wait_for_copy(&runtime, &cache_dir, "second");
    let mut reconfigured = src.clone();
    reconfigured.config = serde_json::json!({"root/site": "other.example"});
    service.configure(vec![(
        reconfigured.clone(),
        Active(endpoint.provider.clone()),
    )]);
    // The copy answering the previous request is removed, and nothing is restored from it.
    wait_for_no_copy(&runtime, &cache_dir);
    assert!(service.snapshot("inventory").unwrap().targets.is_empty());

    // A provider that is no longer approved loses its copy.
    runtime.block_on(store_copy(&service, &mut endpoint, reconfigured, "third"));
    wait_for_copy(&runtime, &cache_dir, "third");
    service.configure(vec![(src.clone(), Unavailable)]);
    wait_for_no_copy(&runtime, &cache_dir);

    // Revoked source access invalidates the copy at once.
    runtime.block_on(store_copy(&service, &mut endpoint, src.clone(), "fourth"));
    wait_for_copy(&runtime, &cache_dir, "fourth");
    let denied = DiscoveryFailure::Provider(oxideterm_plugin_protocol::PluginError::runtime(
        "sourceAccessLost",
        "Restore access to this organization",
    ));
    runtime.block_on(async {
        let mut changes = service.subscribe();
        service.request_directory("inventory", true);
        let request = endpoint.next_page().await;
        changes.borrow_and_update();
        request.reply.send(Err(denied.clone())).unwrap();
        changes.changed().await.unwrap();
        let snapshot = service.snapshot("inventory").unwrap();
        assert_eq!(snapshot.failure, Some(denied));
        assert!(service.epoch("inventory").is_none());
    });
    wait_for_no_copy(&runtime, &cache_dir);

    // Deleting the source removes its copy before the provider cleanup finishes.
    runtime.block_on(store_copy(&service, &mut endpoint, src.clone(), "fifth"));
    wait_for_copy(&runtime, &cache_dir, "fifth");
    settings.settings_mut().discovery_sources = vec![src.clone()];
    settings
        .replace_discovery_sources(settings.settings().discovery_sources.clone())
        .unwrap();
    assert!(
        service
            .begin_remove("inventory", &mut settings)
            .unwrap()
            .is_some()
    );
    wait_for_no_copy(&runtime, &cache_dir);
    drop((service, endpoint));

    let restarted = cold_service(&runtime, &path);
    let mut endpoint = Endpoint::new();
    restarted.configure(vec![(src, Active(endpoint.provider.clone()))]);
    // Visibility after the restart lists instead of restoring the discarded copy.
    visibility_lists_without_a_copy(&runtime, &restarted, &mut endpoint);
    let snapshot = restarted.snapshot("inventory").unwrap();
    assert!(!snapshot.complete && snapshot.targets.is_empty());
}

#[test]
fn local_catalog_copy_waits_for_provider_activation_and_is_restored_once_live() {
    let runtime = clock();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let cache_dir = dir.path().join("discovery-catalog");
    let mut src = source();
    src.persist_catalog = true;
    store_copy_and_shut_down(&runtime, &path, &cache_dir, &src, "asset");

    // A cold window has no live provider of its own, so the approved source waits for
    // activation: nothing is restored or listed yet.
    let service = cold_service(&runtime, &path);
    service.configure(vec![(src.clone(), AwaitingActivation)]);
    let pending = service.snapshot("inventory").unwrap();
    assert!(!pending.complete && pending.targets.is_empty());
    // Waiting for activation must not revoke the copy it will publish afterwards.
    assert_eq!(cache_files(&cache_dir).len(), 1);

    // Once the process is live the stored catalog is published without a request.
    let mut endpoint = Endpoint::new();
    service.configure(vec![(src, Active(endpoint.provider.clone()))]);
    let restored = wait_for_restore(&runtime, &service);
    assert_eq!(ids(&restored.targets), ["asset"]);
    service.ensure_visible();
    runtime.block_on(async { tokio::task::yield_now().await });
    assert!(matches!(
        endpoint.pages.try_recv(),
        Err(mpsc::error::TryRecvError::Empty)
    ));
}

#[cfg(unix)]
#[test]
fn local_catalog_copy_refused_removal_stays_unusable() {
    use std::os::unix::fs::PermissionsExt;

    let runtime = clock();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let cache_dir = dir.path().join("discovery-catalog");
    let mut src = source();
    src.persist_catalog = true;
    let service = DiscoveryService::shared(&path, &runtime);
    let mut endpoint = Endpoint::new();
    runtime.block_on(async {
        service.configure(vec![(src.clone(), Active(endpoint.provider.clone()))]);
        let mut changes = service.subscribe();
        service.request_directory("inventory", true);
        let request = endpoint.next_page().await;
        changes.borrow_and_update();
        request.reply.send(Ok(page("revoked-asset", None))).unwrap();
        changes.changed().await.unwrap();
    });
    wait_for_copy(&runtime, &cache_dir, "revoked-asset");
    let copy_path = cache_files(&cache_dir)[0].clone();
    std::fs::set_permissions(&cache_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    // A privileged runner cannot exercise a refused removal.
    if let Ok(probe) = std::fs::File::create(cache_dir.join("probe")) {
        drop(probe);
        let _ = std::fs::remove_file(cache_dir.join("probe"));
        std::fs::set_permissions(&cache_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }

    // Revoked access cannot remove the directory entry, so the copy is emptied in place.
    let denied = DiscoveryFailure::Provider(oxideterm_plugin_protocol::PluginError::runtime(
        "sourceAccessLost",
        "Restore access to this organization",
    ));
    runtime.block_on(async {
        let mut changes = service.subscribe();
        service.request_directory("inventory", true);
        let request = endpoint.next_page().await;
        changes.borrow_and_update();
        request.reply.send(Err(denied.clone())).unwrap();
        changes.changed().await.unwrap();
        let snapshot = service.snapshot("inventory").unwrap();
        assert_eq!(snapshot.failure, Some(denied));
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while std::fs::read(&copy_path).is_ok_and(|bytes| !bytes.is_empty()) {
        assert!(
            std::time::Instant::now() < deadline,
            "the refused local catalog copy was not emptied"
        );
        runtime.block_on(async { tokio::task::yield_now().await });
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(std::fs::read(&copy_path).unwrap(), Vec::<u8>::new());

    // A fresh slot for the same source must list instead of restoring the emptied copy.
    service.configure(vec![]);
    service.configure(vec![(src, Active(endpoint.provider.clone()))]);
    visibility_lists_without_a_copy(&runtime, &service, &mut endpoint);
    let snapshot = service.snapshot("inventory").unwrap();
    assert!(!snapshot.complete && snapshot.targets.is_empty());
    std::fs::set_permissions(&cache_dir, std::fs::Permissions::from_mode(0o755)).unwrap();
}

// Writes a copy through one live round and then drops the service, so a later cold window
// starts by reading that copy while the runtime is still idle.
fn store_copy_and_shut_down(
    runtime: &Arc<Runtime>,
    path: &Path,
    cache_dir: &Path,
    src: &DiscoverySource,
    target: &str,
) {
    let service = DiscoveryService::shared(path, runtime);
    let mut endpoint = Endpoint::new();
    runtime.block_on(async {
        service.configure(vec![(src.clone(), Active(endpoint.provider.clone()))]);
        let mut changes = service.subscribe();
        service.request_directory("inventory", true);
        let request = endpoint.next_page().await;
        changes.borrow_and_update();
        request.reply.send(Ok(page(target, None))).unwrap();
        changes.changed().await.unwrap();
    });
    wait_for_copy(runtime, cache_dir, target);
}

// Copy reads run on the blocking pool, so the test drives the runtime until a listing that
// only the landed read could have queued appears.
fn page_of_deferred_refresh(
    runtime: &Runtime,
    service: &DiscoveryService,
    endpoint: &mut Endpoint,
) -> PageCall {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(call) = endpoint.pages.try_recv() {
            assert!(service.snapshot("inventory").unwrap().refreshing);
            return call;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "a deferred visibility request was dropped together with the unusable copy"
        );
        runtime.block_on(async { tokio::task::yield_now().await });
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_deferred_visibility_request_lists_once_the_missing_copy_read_returns() {
    let runtime = clock();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let mut src = source();
    src.persist_catalog = true;
    let service = DiscoveryService::shared(&path, &runtime);
    let mut endpoint = Endpoint::new();

    // No copy exists yet, but visibility still defers to the pending read instead of racing
    // it with a listing of its own.
    service.configure(vec![(src, Active(endpoint.provider.clone()))]);
    service.ensure_visible();
    assert!(!service.snapshot("inventory").unwrap().refreshing);

    let request = page_of_deferred_refresh(&runtime, &service, &mut endpoint);
    runtime.block_on(async {
        let mut changes = service.subscribe();
        changes.borrow_and_update();
        request.reply.send(Ok(page("live", None))).unwrap();
        changes.changed().await.unwrap();
        let snapshot = service.snapshot("inventory").unwrap();
        assert!(snapshot.complete);
        assert_eq!(ids(&snapshot.targets), ["live"]);
    });
}

#[test]
fn a_copy_read_from_an_invalidated_generation_cannot_publish_a_catalog() {
    let runtime = clock();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let cache_dir = dir.path().join("discovery-catalog");
    let mut src = source();
    src.persist_catalog = true;
    store_copy_and_shut_down(&runtime, &path, &cache_dir, &src, "stored");

    // The read is queued while the runtime is idle, so the test still owns the generation it
    // was started for.
    let service = cold_service(&runtime, &path);
    let mut endpoint = Endpoint::new();
    service.configure(vec![(src.clone(), Active(endpoint.provider.clone()))]);
    service.ensure_visible();
    assert!(!service.snapshot("inventory").unwrap().refreshing);
    let mut reopened = src;
    reopened.ssh_preferences.shared_credential_id = Some("replacement".into());
    service.configure(vec![(reopened, Active(endpoint.provider.clone()))]);

    // The copy belongs to the previous generation; the deferred request must list instead of
    // publishing it.
    let request = page_of_deferred_refresh(&runtime, &service, &mut endpoint);
    let snapshot = service.snapshot("inventory").unwrap();
    assert!(snapshot.targets.is_empty() && !snapshot.complete);
    runtime.block_on(async {
        let mut changes = service.subscribe();
        changes.borrow_and_update();
        request.reply.send(Ok(page("live", None))).unwrap();
        changes.changed().await.unwrap();
        assert_eq!(
            ids(&service.snapshot("inventory").unwrap().targets),
            ["live"]
        );
    });
}

#[test]
fn a_copy_read_cannot_publish_after_the_source_opted_out_and_back_in() {
    let runtime = clock();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let cache_dir = dir.path().join("discovery-catalog");
    let mut src = source();
    src.persist_catalog = true;
    store_copy_and_shut_down(&runtime, &path, &cache_dir, &src, "stored");

    let service = cold_service(&runtime, &path);
    let mut endpoint = Endpoint::new();
    service.configure(vec![(src.clone(), Active(endpoint.provider.clone()))]);
    let closed = DiscoverySource {
        persist_catalog: false,
        ..src.clone()
    };
    service.configure(vec![(closed, Active(endpoint.provider.clone()))]);
    service.configure(vec![(src.clone(), Active(endpoint.provider.clone()))]);

    // The removal was queued behind the read, so an empty cache proves the read was consumed.
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !cache_files(&cache_dir).is_empty() {
        assert!(
            std::time::Instant::now() < deadline,
            "the opted-out local catalog copy was not removed"
        );
        runtime.block_on(async { tokio::task::yield_now().await });
        std::thread::sleep(Duration::from_millis(5));
    }
    let snapshot = service.snapshot("inventory").unwrap();
    assert!(!snapshot.complete && snapshot.targets.is_empty());

    // Opting back in waits for a real listing rather than reviving the abandoned read.
    let request = visibility_lists_without_a_copy(&runtime, &service, &mut endpoint);
    runtime.block_on(async {
        let mut changes = service.subscribe();
        changes.borrow_and_update();
        request.reply.send(Ok(page("live", None))).unwrap();
        changes.changed().await.unwrap();
        assert_eq!(
            ids(&service.snapshot("inventory").unwrap().targets),
            ["live"]
        );
    });
}
