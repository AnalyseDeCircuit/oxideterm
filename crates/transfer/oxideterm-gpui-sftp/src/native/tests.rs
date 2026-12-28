// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use gpui::AppContext;
#[cfg(test)]
mod entity_delivery_tests {
    use super::*;
    use gpui::TestAppContext;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    };

    fn completion(index: usize) -> SftpWorkerResult {
        SftpWorkerResult::RemoteMutationComplete {
            result: Ok(()),
            changes: Vec::new(),
            toast: Some(SftpMutationToast {
                success_title: format!("completed-{index}"),
                success_description: None,
                error_title: "unused".to_string(),
            }),
        }
    }

    fn transfer_item() -> SftpTransferItem {
        SftpTransferItem {
            id: 1,
            transfer_id: "transfer-1".to_string(),
            batch_id: None,
            remote_id: SftpRemoteId::Node(NodeId::new("delivery-test")),
            name: "file.txt".to_string(),
            local_path: "/tmp/file.txt".to_string(),
            remote_path: "/file.txt".to_string(),
            direction: SftpTransferDirection::Upload,
            protocol: RemoteTransferProtocol::Sftp,
            size: 10,
            transferred: 0,
            speed: 0,
            state: SftpTransferState::Pending,
            error: None,
        }
    }

    fn file_entry(name: &str) -> SftpFileEntry {
        SftpFileEntry {
            name: name.to_string(),
            path: format!("/{name}"),
            file_type: SftpFileType::File,
            size_known: true,
            size: 1,
            modified: None,
            permissions: None,
            owner: None,
            group: None,
            is_symlink: false,
            symlink_target: None,
        }
    }

    #[gpui::test]
    fn local_selection_survives_opening_a_remote_file_with_its_identity(cx: &mut TestAppContext) {
        let entity = cx.new(SftpWorkspaceEntity::new);
        let observed = Arc::new(AtomicBool::new(false));
        let observed_event = observed.clone();
        let _subscription = entity.update(cx, |_, cx| {
            cx.subscribe(&entity, move |_, _, event: &SftpWorkspaceEvent, _cx| {
                if matches!(
                    event,
                    SftpWorkspaceEvent::OpenFileRequested {
                        pane: SftpPane::Remote,
                        file
                    } if file.name == "remote.txt"
                ) {
                    observed_event.store(true, Ordering::Release);
                }
            })
        });

        entity.update(cx, |sftp, cx| {
            sftp.local_files = std::sync::Arc::new(vec![file_entry("alpha"), file_entry("beta")]);
            sftp.select_file(
                SftpPane::Local,
                "alpha".to_string(),
                gpui::Modifiers::default(),
            );
            assert_eq!(sftp.active_pane, SftpPane::Local);
            sftp.activate_file(SftpPane::Remote, file_entry("remote.txt"), cx);
            assert_eq!(sftp.local_selected, HashSet::from(["alpha".to_string()]));
            assert_eq!(sftp.local_last_selected.as_deref(), Some("alpha"));
        });

        assert!(observed.load(Ordering::Acquire));
    }

    #[gpui::test]
    fn worker_state_is_applied_before_effect_event(cx: &mut TestAppContext) {
        let entity = cx.new(SftpWorkspaceEntity::new);
        entity.update(cx, |sftp, _cx| {
            let first = transfer_item();
            sftp.current_remote_id = Some(first.remote_id.clone());
            sftp.current_surface_id = Some(SftpSurfaceId::Tab(TabId(1)));
            sftp.pair_primary_remote_id = Some(SftpRemoteId::Node(NodeId::new("other")));
            sftp.remote_path = "/right".into();
            sftp.local_path = "/left".into();
            sftp.transfers.push(first);
            sftp.transfers.push(SftpTransferItem {
                id: 17,
                transfer_id: "transfer-17".into(),
                ..transfer_item()
            });
        });
        let observed_completed_state = Arc::new(AtomicBool::new(false));
        let observed_state = observed_completed_state.clone();
        let _subscription = entity.update(cx, |_, cx| {
            cx.subscribe(&entity, move |sftp, _, event: &SftpWorkspaceEvent, _cx| {
                if let SftpWorkspaceEvent::WorkerEffectsReady(effects) = event {
                    observed_state.store(
                        sftp.transfers[0].state == SftpTransferState::Completed
                            && sftp.transfers[1].state == SftpTransferState::Completed,
                        Ordering::Release,
                    );
                    let mut finished = Vec::new();
                    let mut refreshes = (0, 0, 0);
                    for effect in effects.take() {
                        match effect {
                            SftpWorkspaceEffect::TransferFinishedForReconnect {
                                transfer_id,
                                success: true,
                                ..
                            } => finished.push(transfer_id),
                            SftpWorkspaceEffect::RemoteLoadPending { .. } => refreshes.0 += 1,
                            SftpWorkspaceEffect::ReloadPairPrimaryDirectory => refreshes.1 += 1,
                            SftpWorkspaceEffect::LoadIncompleteTransfers { .. } => refreshes.2 += 1,
                            _ => {}
                        }
                    }
                    assert_eq!(finished, ["transfer-1", "transfer-17"]);
                    assert_eq!(refreshes, (1, 1, 1));
                }
            })
        });
        let sender = cx.read(|cx| entity.read(cx).worker_sender());

        for id in [1, 17] {
            sender
                .send(SftpWorkerResult::TransferComplete {
                    remote_id: SftpRemoteId::Node(NodeId::new("delivery-test")),
                    transfer_id: format!("transfer-{id}"),
                    id,
                    result: Ok(()),
                    destination: Some(SftpDirectoryChange {
                        remote: Some(SftpRemoteId::Node(NodeId::new(if id == 1 {
                            "delivery-test"
                        } else {
                            "other"
                        }))),
                        path: if id == 1 { "/right" } else { "/left" }.into(),
                        elevation: None,
                    }),
                })
                .expect("SFTP completion delivery");
        }
        cx.run_until_parked();

        assert!(observed_completed_state.load(Ordering::Acquire));
    }

    #[gpui::test]
    fn writes_refresh_only_the_matching_endpoint_and_directory(cx: &mut TestAppContext) {
        let entity = cx.new(SftpWorkspaceEntity::new);
        entity.update(cx, |s, cx| {
            let endpoint = |name: &str| SftpRemoteId::Node(NodeId::new(name.to_owned()));
            s.current_surface_id = Some(SftpSurfaceId::Tab(TabId(1)));
            s.current_remote_id = Some(endpoint("right"));
            s.pair_primary_remote_id = Some(endpoint("left"));
            s.remote_path = "/shared".into();
            s.local_path = "/shared".into();
            let change = |node: &str, path: &str| SftpDirectoryChange {
                remote: Some(endpoint(node)),
                path: path.to_owned(),
                elevation: None,
            };
            let mut effects = VecDeque::new();
            s.reduce_worker_result(
                SftpWorkerResult::RemoteMutationComplete {
                    result: Ok(()),
                    changes: vec![change("right", "/previous"), change("unrelated", "/shared")],
                    toast: None,
                },
                &mut effects,
                cx,
            );
            assert!(effects.is_empty());
            s.reduce_worker_result(
                SftpWorkerResult::ExternalEditUpdated {
                    sessions: Arc::default(),
                    conflict_session: None,
                    change: Some(change("left", "/shared")),
                },
                &mut effects,
                cx,
            );
            assert!(matches!(
                effects.pop_front(),
                Some(SftpWorkspaceEffect::ReloadPairPrimaryDirectory)
            ));
            assert!(effects.is_empty() && !s.remote_load_pending);
        });
    }

    #[gpui::test]
    fn sidebar_switch_preserves_paths_and_transfer_target_but_retires_selection(
        cx: &mut TestAppContext,
    ) {
        let entity = cx.new(SftpWorkspaceEntity::new);
        entity.update(cx, |sftp, cx| {
            let a = SftpRemoteId::Node(NodeId::new("delivery-test"));
            let b = SftpRemoteId::Node(NodeId::new("other-server"));
            sftp.activate_view(SftpSurfaceId::Sidebar, a.clone());
            sftp.remote_path = "/server-a".into();
            sftp.remote_selected.insert("old-selection".into());
            sftp.transfers.push(transfer_item());
            let generation = sftp.view_generation;
            sftp.deactivate_view(SftpSurfaceId::Sidebar, &a, cx);
            sftp.activate_view(SftpSurfaceId::Sidebar, b.clone());
            assert!(sftp.remote_selected.is_empty());
            assert_ne!(sftp.view_generation, generation);
            assert_eq!(sftp.transfers[0].remote_id, a);
            assert_eq!(sftp.transfers[0].remote_path, "/file.txt");
            sftp.remote_path = "/server-b".into();
            sftp.deactivate_view(SftpSurfaceId::Sidebar, &b, cx);
            sftp.activate_view(SftpSurfaceId::Sidebar, a);
            assert_eq!(sftp.remote_path, "/server-a");
            sftp.activate_view(SftpSurfaceId::Sidebar, b);
            assert_eq!(sftp.remote_path, "/server-b");
        });
    }

    #[gpui::test]
    fn independent_pages_keep_late_directory_results_and_selection_with_their_owner(
        cx: &mut TestAppContext,
    ) {
        let pages = [
            cx.new(SftpWorkspaceEntity::new),
            cx.new(SftpWorkspaceEntity::new),
        ];
        let remote = SftpRemoteId::Node(NodeId::new("shared-node"));
        for (index, page) in pages.iter().enumerate() {
            page.update(cx, |state, _| {
                state.activate_view(SftpSurfaceId::Tab(TabId(index as u64 + 1)), remote.clone());
                state.remote_load_pending = false;
                state.remote_load_inflight = true;
            });
        }
        // Page A completes after B has already loaded and received a selection.
        for index in [1, 0] {
            let name = ["alpha.txt", "beta.txt"][index];
            let path = ["/alpha", "/beta"][index];
            let (sender, generation) = pages[index].read_with(cx, |state, _| {
                (state.worker_sender(), state.view_generation)
            });
            sender
                .send(SftpWorkerResult::RemoteList {
                    surface_id: SftpSurfaceId::Tab(TabId(index as u64 + 1)),
                    remote_id: remote.clone(),
                    view_generation: generation,
                    session_id: "shared-session".into(),
                    path: path.into(),
                    result: Ok(RemoteSftpListing {
                        cwd: path.into(),
                        files: std::sync::Arc::new(vec![file_entry(name)]),
                    }),
                })
                .unwrap();
            cx.run_until_parked();
            pages[index].update(cx, |state, _| {
                state.remote_selected.insert(name.into());
                state.remote_path_input = format!("{path}/draft");
            });
        }
        for (index, page) in pages.iter().enumerate() {
            page.update(cx, |state, _| {
                let path = ["/alpha", "/beta"][index];
                let name = ["alpha.txt", "beta.txt"][index];
                assert_eq!(state.remote_path, path);
                assert_eq!(state.remote_path_input, format!("{path}/draft"));
                assert_eq!(
                    state
                        .remote_files
                        .iter()
                        .map(|file| file.name.as_str())
                        .collect::<Vec<_>>(),
                    vec![name]
                );
                assert_eq!(state.remote_selected, HashSet::from([name.to_string()]));
                assert!(!state.remote_load_pending);
                assert!(!state.remote_load_inflight);
                assert!(!state.remote_loading);
            });
        }
    }

    #[gpui::test]
    fn stale_remote_list_result_does_not_emit_effect(cx: &mut TestAppContext) {
        let entity = cx.new(SftpWorkspaceEntity::new);
        entity.update(cx, |sftp, _cx| {
            sftp.current_surface_id = Some(SftpSurfaceId::Tab(TabId(1)));
            sftp.current_remote_id = Some(SftpRemoteId::Node(NodeId::new("current-node")));
            sftp.view_generation = 2;
            sftp.remote_load_inflight = true;
        });
        let effect_events = Arc::new(AtomicUsize::new(0));
        let observed_events = effect_events.clone();
        let _subscription = entity.update(cx, |_, cx| {
            cx.subscribe(&entity, move |_, _, event: &SftpWorkspaceEvent, _cx| {
                if matches!(event, SftpWorkspaceEvent::WorkerEffectsReady(_)) {
                    observed_events.fetch_add(1, Ordering::AcqRel);
                }
            })
        });
        let sender = cx.read(|cx| entity.read(cx).worker_sender());

        sender
            .send(SftpWorkerResult::RemoteList {
                surface_id: SftpSurfaceId::Tab(TabId(1)),
                remote_id: SftpRemoteId::Node(NodeId::new("current-node")),
                view_generation: 1,
                session_id: "stale-session".to_string(),
                path: "/stale".to_string(),
                result: Ok(RemoteSftpListing {
                    cwd: "/stale".to_string(),
                    files: std::sync::Arc::new(Vec::new()),
                }),
            })
            .expect("stale SFTP delivery");
        cx.run_until_parked();

        assert_eq!(effect_events.load(Ordering::Acquire), 0);
        cx.read(|cx| assert!(!entity.read(cx).remote_load_inflight));

        // Even for the same surface, generation and path, a queued old
        // result must not release its successor's slot or replace its rows.
        entity.update(cx, |sftp, _| {
            let remote = sftp.current_remote_id.clone().unwrap();
            let surface = sftp.current_surface_id.unwrap();
            sftp.remote_path = "/current".into();
            sftp.remote_files = std::sync::Arc::new(vec![file_entry("original")]);
            sftp.request_remote_load();
            let old = sftp.start_remote_load(surface, &remote).unwrap();
            old.ticket.finish(
                &sender,
                SftpWorkerResult::RemoteList {
                    surface_id: surface,
                    remote_id: remote.clone(),
                    view_generation: sftp.view_generation,
                    session_id: "stale".into(),
                    path: "/current".into(),
                    result: Ok(RemoteSftpListing {
                        cwd: "/current".into(),
                        files: std::sync::Arc::new(vec![file_entry("wrong")]),
                    }),
                },
            );
            sftp.request_remote_load();
            sftp.start_remote_load(surface, &remote).unwrap();
        });
        cx.run_until_parked();
        cx.read(|cx| {
            let state = entity.read(cx);
            assert!(state.remote_load_inflight);
            assert_eq!(state.remote_files[0].name, "original");
            assert!(state.transfer_blocked());
            assert!(!state.surface_render_snapshot().remote.loading);
            assert_eq!(
                state.browser_list_data(SftpPane::Remote).files[0].name,
                "original"
            );
        });
        assert_eq!(effect_events.load(Ordering::Acquire), 0);
    }

    #[tokio::test]
    async fn cached_rows_are_scoped_to_one_live_directory_owner() {
        let first: Arc<dyn Send + Sync> = Arc::new(());
        let replacement: Arc<dyn Send + Sync> = Arc::new(());
        let mut slot = BrowseSlot::default();
        let ticket = slot.begin(SftpPane::Remote);
        let (tx, rx) = delivery::ActiveDeliverySender::channel();
        let owner = Arc::downgrade(&first);
        let original = Arc::new(vec![file_entry("private.txt")]);
        ticket.remember(
            &owner,
            "/private",
            &Ok(RemoteSftpListing {
                cwd: "/private".into(),
                files: original.clone(),
            }),
        );
        let next = slot.begin(SftpPane::Remote);
        next.run(&tx, async {
            next.preview(&tx, &owner, "/private");
        })
        .await;
        assert!(matches!(rx.try_recv(), Ok(SftpWorkerResult::Browse {
            update: BrowseUpdate::Preview(files), ..
        }) if files[0].name == "private.txt" && Arc::ptr_eq(&original,&files)));
        next.preview(&tx, &Arc::downgrade(&replacement), "/private");
        assert!(matches!(
            rx.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ));
    }

    #[gpui::test]
    fn pending_terminal_cwd_is_not_overwritten_by_inflight_listing(cx: &mut TestAppContext) {
        let entity = cx.new(SftpWorkspaceEntity::new);
        entity.update(cx, |sftp, _cx| {
            // Opening SFTP queues the terminal cwd after the remembered directory starts loading.
            sftp.current_surface_id = Some(SftpSurfaceId::Tab(TabId(1)));
            sftp.current_remote_id = Some(SftpRemoteId::Node(NodeId::new("current-node")));
            sftp.view_generation = 1;
            sftp.remote_path = "/root/.oxideterm".to_string();
            sftp.remote_path_input = sftp.remote_path.clone();
            sftp.remote_loading = true;
            sftp.remote_load_inflight = true;
            sftp.remote_load_pending = true;
        });
        let sender = cx.read(|cx| entity.read(cx).worker_sender());

        sender
            .send(SftpWorkerResult::RemoteList {
                surface_id: SftpSurfaceId::Tab(TabId(1)),
                remote_id: SftpRemoteId::Node(NodeId::new("current-node")),
                view_generation: 1,
                session_id: "current-session".to_string(),
                path: "/root".to_string(),
                result: Ok(RemoteSftpListing {
                    cwd: "/root".to_string(),
                    files: std::sync::Arc::new(Vec::new()),
                }),
            })
            .expect("inflight SFTP directory delivery");
        cx.run_until_parked();

        cx.read(|cx| {
            let sftp = entity.read(cx);
            assert_eq!(sftp.remote_path, "/root/.oxideterm");
            assert_eq!(sftp.remote_path_input, "/root/.oxideterm");
            assert!(sftp.remote_load_pending);
            assert!(!sftp.remote_load_inflight);
        });
    }

    #[gpui::test]
    fn hidden_entity_drains_backlog_by_budget_and_stops_on_release(cx: &mut TestAppContext) {
        let entity = cx.new(SftpWorkspaceEntity::new);
        let ready_events = Arc::new(AtomicUsize::new(0));
        let delivered_effects = Arc::new(AtomicUsize::new(0));
        let observed_events = ready_events.clone();
        let observed_effects = delivered_effects.clone();
        let _subscription = entity.update(cx, |_, cx| {
            cx.subscribe(&entity, move |_, _, event: &SftpWorkspaceEvent, _cx| {
                if let SftpWorkspaceEvent::WorkerEffectsReady(effects) = event {
                    observed_events.fetch_add(1, Ordering::AcqRel);
                    observed_effects.fetch_add(effects.take().len(), Ordering::AcqRel);
                }
            })
        });
        let sender = cx.read(|cx| entity.read(cx).worker_sender());
        let wake = sender.wake();

        // More than two lifecycle budgets proves backlog continuation without rendering.
        for index in 0..130 {
            sender
                .send(completion(index))
                .expect("SFTP worker delivery");
        }
        cx.run_until_parked();

        assert_eq!(delivered_effects.load(Ordering::Acquire), 130);
        assert!(ready_events.load(Ordering::Acquire) >= 3);

        drop(entity);
        cx.update(|_cx| {});
        assert!(wake.is_stopped());
    }
}

// Keep each SFTP responsibility in a real module while preserving this file as the facade.
#[cfg(test)]
mod remote_load_state_tests {
    use super::*;

    #[test]
    fn reopening_expanded_sftp_keeps_directory_load_on_visible_tab() {
        use oxideterm_settings::SftpPresentationPreference;

        let mut sftp = SftpWorkspaceEntity::default();
        let remote = SftpRemoteId::Node(NodeId::new("reopened-server"));
        let tab = SftpSurfaceId::Tab(TabId(1));
        sftp.activate_view(SftpSurfaceId::Sidebar, remote.clone());
        sftp.activate_view(tab, remote.clone());
        // Complete the initial listing before repeating the sidebar action.
        sftp.start_remote_load(tab, &remote)
            .expect("initial tab load");
        sftp.set_remote_load_state(sftp.remote_load_state().complete());
        let presentation = sftp_open_presentation(SftpPresentationPreference::Sidebar, true, true);
        let surface = match presentation {
            SftpPresentationPreference::Tab => tab,
            SftpPresentationPreference::Sidebar => SftpSurfaceId::Sidebar,
            SftpPresentationPreference::Ask => panic!("existing tab must not ask again"),
        };
        sftp.activate_view(surface, remote.clone());

        assert!(sftp.start_remote_load(tab, &remote).is_some());
        assert!(!sftp.remote_load_pending);
        assert!(sftp.remote_load_inflight);
    }

    #[test]
    fn sftp_ready_event_preserves_pending_terminal_cwd() {
        let mut sftp = SftpWorkspaceEntity::default();
        // The shared session may become ready after the terminal cwd has queued a newer load.
        sftp.remote_path = "/root/.oxideterm".to_string();
        sftp.remote_path_input = sftp.remote_path.clone();
        sftp.remote_load_pending = true;

        sftp.apply_router_sftp_ready(true, Some("/root".to_string()));

        assert_eq!(sftp.remote_path, "/root/.oxideterm");
        assert_eq!(sftp.remote_path_input, "/root/.oxideterm");
        assert!(sftp.remote_loading);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn markdown_preview_cache_releases_on_close(cx: &mut gpui::TestAppContext) {
        let remote = cx.new(SftpWorkspaceEntity::new);
        remote.update(cx, |state, cx| {
            state.set_dialog(SftpDialog::Preview {
                name: "readme.md".into(),
            });
            let owner = Arc::new(PreviewContent::Text {
                version: None,
                data: "# Remote".into(),
                mime_type: Some("text/markdown".into()),
                language: Some("markdown".into()),
                encoding: "UTF-8".into(),
                confidence: 1.0,
                has_bom: false,
            });
            let document = state.preview_markdown_cache.document(
                &owner,
                "# Remote",
                true,
                &mut state.preview_markdown_scroll,
            );
            let blocks = Arc::downgrade(&document.blocks);
            drop(document);
            state.preview_content = Some(owner);
            state.begin_dialog_exit(Duration::ZERO, cx);
            assert!(
                blocks.upgrade().is_none(),
                "closed remote preview retained its parsed document"
            );
        });
    }

    #[gpui::test]
    fn preview_hex_uses_actual_chunk_boundaries_and_reuses_snapshot(cx: &mut gpui::TestAppContext) {
        let entity = cx.new(SftpWorkspaceEntity::new);
        entity.update(cx, |s, cx| {
            let path = "/data.dat";
            let gen_id = s.preview_generation;
            let page =
                |bytes: Vec<u8>, offset, chunk_size, total_size| PreviewContent::BinaryPage {
                    bytes: Arc::new(Zeroizing::new(bytes)),
                    offset,
                    chunk_size,
                    total_size,
                    modified: None,
                };
            s.apply_preview_loaded(
                gen_id,
                path.into(),
                Ok(page(b"ABC".to_vec(), 0, 3, 5)),
                None,
                cx,
            );
            assert_eq!(s.begin_hex_page(cx), Some((path.into(), 3, gen_id)));
            s.apply_preview_hex_loaded(gen_id, path, Ok(page(b"DE".to_vec(), 3, 2, 5)), "failed");
            assert!(
                s.hex_pages
                    .borrow()
                    .line(0, 5)
                    .starts_with("00000000  41 42 43 44 45 ")
            );
            let mut snapshot = vec![0; 65536];
            snapshot.extend_from_slice(b"tail");
            s.hex_pages = Default::default();
            s.apply_preview_loaded(
                gen_id,
                path.into(),
                Ok(page(snapshot, 0, 65536, 65540)),
                None,
                cx,
            );
            assert_eq!(s.begin_hex_page(cx), None);
            assert!(matches!(
                s.preview_content.as_deref(),
                Some(PreviewContent::BinaryPage {
                    offset: 65536,
                    chunk_size: 4,
                    ..
                })
            ));
            assert!(
                s.hex_pages
                    .borrow()
                    .line(4096, 65540)
                    .starts_with("00010000  74 61 69 6C ")
            );
        });
    }

    #[gpui::test]
    fn closed_preview_releases_content_and_rejects_late_delivery(cx: &mut gpui::TestAppContext) {
        let entity = cx.new(SftpWorkspaceEntity::new);
        entity.update(cx, |sftp, cx| {
            sftp.set_dialog(SftpDialog::Preview {
                name: "sample.txt".into(),
            });
            let content = Arc::new(PreviewContent::Hex {
                data: "ab".repeat(512 * 1024),
                total_size: 512 * 1024,
                offset: 0,
                chunk_size: 512 * 1024,
                has_more: false,
            });
            let weak = Arc::downgrade(&content);
            sftp.preview_content = Some(content);
            let generation = sftp.preview_generation;
            sftp.begin_dialog_exit(Duration::ZERO, cx);
            eprintln!(
                "SFTP_PREVIEW_RETAINED_BYTES={}",
                if weak.upgrade().is_some() {
                    1024 * 1024
                } else {
                    0
                }
            );
            assert!(
                weak.upgrade().is_none(),
                "closed preview retained its payload"
            );
            assert!(!sftp.apply_preview_loaded(
                generation,
                "sample.txt".into(),
                Ok(PreviewContent::Unsupported {
                    mime_type: "text/plain".into(),
                    reason: "late completion".into(),
                }),
                None,
                cx
            ));
            assert!(sftp.preview_content.is_none());
        });
    }

    #[test]
    fn terminal_directory_target_stays_on_the_file_browsers_server() {
        let node = NodeId::new("server-a");
        let mut sidebar = SftpWorkspaceEntity::default();
        sidebar.activate_view(SftpSurfaceId::Sidebar, SftpRemoteId::Node(node.clone()));
        let follow = |trigger, directory| {
            sidebar.follow_directory(
                true,
                &node,
                Some(&node),
                Some(trigger),
                || Some(PaneId(3)),
                |_| directory,
            )
        };
        assert_eq!(follow(PaneId(4), Some("/wrong-pane")), None);
        assert_eq!(follow(PaneId(3), None), None);
        assert_eq!(
            follow(PaneId(3), Some("/srv/logs")).as_deref(),
            Some("/srv/logs")
        );
        let recent = HashMap::from([
            (node.clone(), PaneId(1)),
            (NodeId::new("server-b"), PaneId(2)),
        ]);
        for (remote, active, expected) in [
            (
                SftpRemoteId::Node(node.clone()),
                Some((CurrentDirectoryScope::ssh_node("server-a"), PaneId(3))),
                Some(PaneId(3)),
            ),
            (
                SftpRemoteId::Node(node.clone()),
                Some((CurrentDirectoryScope::ssh_node("server-b"), PaneId(4))),
                Some(PaneId(1)),
            ),
            (SftpRemoteId::Node(node.clone()), None, Some(PaneId(1))),
            (
                SftpRemoteId::Node(node),
                Some((CurrentDirectoryScope::Local, PaneId(5))),
                Some(PaneId(1)),
            ),
            (SftpRemoteId::Node(NodeId::new("server-c")), None, None),
            (
                SftpRemoteId::Standalone("independent".into()),
                Some((CurrentDirectoryScope::ssh_node("server-a"), PaneId(3))),
                None,
            ),
        ] {
            assert_eq!(
                sftp_terminal_directory_pane(&remote, active.clone(), &recent),
                expected,
                "remote={remote:?}, active={active:?}"
            );
        }
    }

    struct TestKeys;

    impl oxideterm_audit::AuditKeyProvider for TestKeys {
        fn load(
            &self,
            _: &str,
        ) -> Result<zeroize::Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
            Ok(zeroize::Zeroizing::new(vec![17; 32]))
        }

        fn create(
            &self,
            id: &str,
        ) -> Result<zeroize::Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
            self.load(id)
        }
    }

    #[test]
    fn queued_navigation_keeps_its_request_and_refresh_does_not_reuse_it() {
        let directory = tempfile::tempdir().unwrap();
        let service = oxideterm_audit::AuditService::with_key_provider(
            directory.path().join("audit.db"),
            TestKeys,
        )
        .unwrap();
        let context = oxideterm_audit::AuditContext::new(
            service.client(),
            oxideterm_audit::AuditSource::User,
        );
        let mut state = SftpWorkspaceEntity::default();
        let surface = SftpSurfaceId::Sidebar;
        let remote = SftpRemoteId::Node(NodeId::new("node-a"));
        state.activate_view(surface, remote.clone());
        state.remote_path = "/manual".into();
        state.remote_browse_request = Some((remote.clone(), "/manual".into(), context));

        let request = state.start_remote_load(surface, &remote).unwrap();
        assert_eq!(request.path, "/manual");
        assert_eq!(
            request.audit_request.unwrap().source,
            oxideterm_audit::AuditSource::User
        );

        // A fresh request for the same path must revoke the previous one
        // before that worker returns, without inheriting its audit context.
        state.request_remote_load();
        assert!(!request.ticket.current());
        let request = state.start_remote_load(surface, &remote).unwrap();
        assert_eq!(request.path, "/manual");
        assert!(request.audit_request.is_none());
    }

    #[gpui::test]
    fn accepted_root_listing_clears_tree_state(cx: &mut gpui::TestAppContext) {
        let entity = cx.new(SftpWorkspaceEntity::new);
        entity.update(cx, |sftp, _cx| {
            sftp.current_surface_id = Some(SftpSurfaceId::Sidebar);
            sftp.current_remote_id = Some(SftpRemoteId::Node(NodeId::new("node")));
            sftp.view_generation = 1;
            sftp.remote_path = "/root".to_string();
            sftp.remote_path_input = "/root".to_string();
            sftp.remote_load_inflight = true;
            sftp.tree_expanded.insert("/root/dir".to_string());
            sftp.tree_children
                .insert("/root/dir".to_string(), Vec::new());
            sftp.tree_loading.insert("/root/dir".to_string());
            sftp.tree_pending.push_back("/root/other".to_string());
            sftp.tree_selected = Some("/root/dir".to_string());
        });
        let remote_id = SftpRemoteId::Node(NodeId::new("node"));
        let listing = |path: &str| SftpWorkerResult::RemoteList {
            surface_id: SftpSurfaceId::Sidebar,
            remote_id: remote_id.clone(),
            view_generation: 1,
            session_id: "session".to_string(),
            path: path.to_string(),
            result: Ok(RemoteSftpListing {
                cwd: path.to_string(),
                files: std::sync::Arc::new(Vec::new()),
            }),
        };
        let mut effects = VecDeque::new();
        let changed = entity.update(cx, |sftp, cx| {
            sftp.reduce_worker_result(listing("/root"), &mut effects, cx)
        });
        assert!(changed);
        let generation = effects
            .iter()
            .find_map(|effect| match effect {
                SftpWorkspaceEffect::LoadIncompleteTransfers { generation, .. } => {
                    Some(*generation)
                }
                _ => None,
            })
            .expect("first listing restores transfers");
        entity.read_with(cx, |sftp, _| {
            assert!(sftp.tree_expanded.is_empty());
            assert!(sftp.tree_children.is_empty());
            assert!(sftp.tree_loading.is_empty());
            assert!(sftp.tree_pending.is_empty());
            assert!(sftp.tree_selected.is_none());
        });
        entity.update(cx, |sftp, cx| {
            effects.clear();
            sftp.remote_path = "/next".into();
            sftp.remote_load_inflight = true;
            sftp.reduce_worker_result(listing("/next"), &mut effects, cx);
            assert!(matches!(effects.pop_front(), Some(SftpWorkspaceEffect::BindSession { cwd, .. }) if cwd == "/next"));
            assert!(effects.is_empty());

            // Reconnecting to the same logical node must retire the old recovery read.
            sftp.apply_router_sftp_ready(false, None);
            sftp.reduce_worker_result(listing("/next"), &mut effects, cx);
            assert!(effects.iter().any(|effect| matches!(effect,
                SftpWorkspaceEffect::LoadIncompleteTransfers { generation: new, .. } if *new != generation)));
            assert!(!sftp.reduce_worker_result(SftpWorkerResult::IncompleteTransfersLoaded {
                remote_id: remote_id.clone(), generation, result: Err("retired".into()),
            }, &mut effects, cx));
            assert!(sftp.incomplete_load_inflight && sftp.init_error.is_none());
        });
    }
}

#[cfg(test)]
mod tree_tests {
    use super::*;
    use gpui::TestAppContext;

    fn file(name: &str, path: &str, file_type: SftpFileType) -> SftpFileEntry {
        SftpFileEntry {
            name: name.to_string(),
            path: path.to_string(),
            file_type,
            size_known: true,
            size: 1,
            modified: Some(0),
            permissions: None,
            owner: None,
            group: None,
            is_symlink: false,
            symlink_target: None,
        }
    }

    fn listing(cwd: &str, files: Vec<SftpFileEntry>) -> RemoteSftpListing {
        RemoteSftpListing {
            cwd: cwd.to_string(),
            files: std::sync::Arc::new(files),
        }
    }

    fn prepare_entity(cx: &mut TestAppContext) -> gpui::Entity<SftpWorkspaceEntity> {
        let entity = cx.new(SftpWorkspaceEntity::new);
        entity.update(cx, |sftp, _cx| {
            sftp.current_surface_id = Some(SftpSurfaceId::Sidebar);
            sftp.current_remote_id = Some(SftpRemoteId::Node(NodeId::new("node")));
            sftp.view_generation = 1;
            sftp.remote_path = "/root".to_string();
            sftp.remote_path_input = "/root".to_string();
        });
        entity
    }

    #[gpui::test]
    fn flatten_orders_directories_children_and_loading_markers(cx: &mut TestAppContext) {
        let entity = prepare_entity(cx);
        entity.update(cx, |sftp, _cx| {
            sftp.remote_files = std::sync::Arc::new(vec![
                file("b.txt", "/root/b.txt", SftpFileType::File),
                file("dir2", "/root/dir2", SftpFileType::Directory),
                file("dir1", "/root/dir1", SftpFileType::Directory),
                file("queued", "/root/queued", SftpFileType::Directory),
            ]);
            sftp.tree_expanded.insert("/root/dir1".to_string());
            sftp.tree_expanded.insert("/root/queued".to_string());
            sftp.tree_loading.insert("/root/dir1".to_string());
            sftp.tree_pending.push_back("/root/queued".to_string());
            sftp.tree_children.insert(
                "/root/dir1".to_string(),
                vec![file(
                    "child.txt",
                    "/root/dir1/child.txt",
                    SftpFileType::File,
                )],
            );
        });
        let rows = entity.read_with(cx, |sftp, _| sftp.flatten_sftp_tree_rows());
        let names = rows
            .iter()
            .map(|row| row.entry.name.as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, vec!["dir1", "child.txt", "dir2", "queued", "b.txt"]);
        assert!(rows[0].expanded && rows[0].loading);
        assert_eq!(rows[1].depth, 1);
        assert!(!rows[2].expanded && !rows[2].loading);
        assert!(rows[3].loading, "queued directories also need a spinner");
        entity.update(cx, |sftp, cx| {
            let before = sftp.sftp_tree_data().indices();
            assert!(std::rc::Rc::ptr_eq(
                &before,
                &sftp.sftp_tree_data().indices()
            ));
            sftp.toggle_tree_directory("/root/dir1".into(), cx);
            assert_eq!(
                sftp.flatten_sftp_tree_rows()
                    .iter()
                    .map(|row| row.entry.name.as_str())
                    .collect::<Vec<_>>(),
                ["dir1", "dir2", "queued", "b.txt"]
            );
        });
    }

    #[gpui::test]
    fn flatten_stops_ancestor_cycles_without_hiding_sibling_aliases(cx: &mut TestAppContext) {
        let entity = prepare_entity(cx);
        entity.update(cx, |sftp, _| {
            let first = file("first", "/root/first", SftpFileType::Directory);
            let second = file("second", "/root/second", SftpFileType::Directory);
            let shared = file("shared", "/target/shared", SftpFileType::Directory);
            sftp.remote_files = std::sync::Arc::new(vec![first.clone(), second]);
            sftp.tree_expanded.extend([
                "/root/first".into(),
                "/root/second".into(),
                "/target/shared".into(),
            ]);
            // A canonical listing for a self-link includes the link itself.
            sftp.tree_children
                .insert("/root/first".into(), vec![first.clone(), shared.clone()]);
            sftp.tree_children
                .insert("/root/second".into(), vec![shared]);
            // A link through a shared directory can also point back to an ancestor.
            sftp.tree_children
                .insert("/target/shared".into(), vec![first]);
            let rows = sftp.flatten_sftp_tree_rows();
            assert_eq!(
                rows.iter()
                    .map(|row| (row.entry.path.as_str(), row.depth))
                    .collect::<Vec<_>>(),
                [
                    ("/root/first", 0),
                    ("/target/shared", 1),
                    ("/root/second", 0),
                    ("/target/shared", 1),
                    ("/root/first", 2),
                ]
            );
        });
    }

    #[gpui::test]
    fn tree_selection_sync_target_and_context_menu_use_absolute_paths(cx: &mut TestAppContext) {
        let entity = prepare_entity(cx);
        entity.update(cx, |sftp, cx| {
            let dir = file("dir", "/root/dir", SftpFileType::Directory);
            sftp.remote_files = std::sync::Arc::new(vec![dir.clone()]);
            sftp.tree_expanded.insert("/root/dir".into());
            sftp.tree_children.insert(
                "/root/dir".into(),
                vec![file("note.txt", "/root/dir/note.txt", SftpFileType::File)],
            );
            assert_eq!(sftp.terminal_sync_path(true), "/root");
            sftp.tree_selected = Some("/root/dir".into());
            assert_eq!(sftp.terminal_sync_path(true), "/root/dir");
            sftp.tree_selected = Some("/root/dir/note.txt".into());
            assert_eq!(sftp.terminal_sync_path(true), "/root/dir");
            sftp.tree_selected = Some("/outside".into());
            assert_eq!(sftp.terminal_sync_path(true), "/root");

            sftp.remote_selected.insert("unrelated".to_string());
            sftp.open_tree_context_menu(dir, 10.0, 20.0, cx);
            assert_eq!(sftp.tree_selected.as_deref(), Some("/root/dir"));
            assert!(sftp.remote_selected.is_empty());
            let menu = sftp.context_menu.as_ref().expect("tree menu");
            assert!(menu.tree);
            assert_eq!(
                menu.file.as_ref().map(|file| file.path.as_str()),
                Some("/root/dir")
            );
        });
    }

    #[gpui::test]
    fn stale_or_reset_tree_results_are_dropped(cx: &mut TestAppContext) {
        let stale_result = || SftpWorkerResult::TreeChildren {
            surface_id: SftpSurfaceId::Sidebar,
            remote_id: SftpRemoteId::Node(NodeId::new("node")),
            view_generation: 1,
            tree_generation: 0,
            path: "/root/dir".to_string(),
            result: Ok(listing("/root/dir", Vec::new())),
        };

        // View generation bump drops older tree results.
        let entity = prepare_entity(cx);
        entity.update(cx, |sftp, _cx| {
            sftp.view_generation = 2;
            sftp.tree_loading.insert("/root/dir".to_string());
        });
        let mut effects = VecDeque::new();
        let changed = entity.update(cx, |sftp, cx| {
            sftp.reduce_worker_result(stale_result(), &mut effects, cx)
        });
        assert!(!changed && effects.is_empty());
        assert!(
            entity.read_with(cx, |sftp, _| sftp.tree_children.is_empty()),
            "stale result must not populate the cache"
        );

        // Tree reset advances tree_generation and drops inflight results from the old epoch.
        let reset_entity = prepare_entity(cx);
        reset_entity.update(cx, |sftp, _cx| {
            sftp.tree_expanded.insert("/root/dir".to_string());
            sftp.tree_loading.insert("/root/dir".to_string());
            sftp.clear_sftp_tree_state();
        });
        let changed = reset_entity.update(cx, |sftp, cx| {
            sftp.reduce_worker_result(stale_result(), &mut effects, cx)
        });
        assert!(!changed && effects.is_empty());
        assert!(
            reset_entity.read_with(cx, |sftp, _| {
                sftp.tree_children.is_empty() && sftp.tree_loading.is_empty()
            }),
            "a reset must drop results from the previous tree epoch"
        );
    }

    #[gpui::test]
    fn failed_tree_result_advances_the_pending_queue(cx: &mut TestAppContext) {
        let entity = prepare_entity(cx);
        entity.update(cx, |sftp, _cx| {
            sftp.tree_loading.insert("/root/first".to_string());
            sftp.tree_pending.push_back("/root/second".to_string());
        });
        let mut effects = VecDeque::new();
        let result = SftpWorkerResult::TreeChildren {
            surface_id: SftpSurfaceId::Sidebar,
            remote_id: SftpRemoteId::Node(NodeId::new("node")),
            view_generation: 1,
            tree_generation: 0,
            path: "/root/first".to_string(),
            result: Err("permission denied".to_string()),
        };
        let changed = entity.update(cx, |sftp, cx| {
            sftp.reduce_worker_result(result, &mut effects, cx)
        });
        assert!(changed);
        let state = entity.read_with(cx, |sftp, _| {
            (
                sftp.tree_loading.clone(),
                sftp.tree_pending.clone(),
                sftp.tree_expanded.clone(),
            )
        });
        assert_eq!(
            state.0.len(),
            1,
            "the next queued directory must start loading"
        );
        assert!(state.0.contains("/root/second"));
        assert!(state.1.is_empty());
        assert!(!state.2.contains("/root/first"));
        assert!(effects.iter().any(|effect| matches!(
            effect,
            SftpWorkspaceEffect::StartTreeChildrenLoad { path, .. } if path == "/root/second"
        )));
        assert!(effects.iter().any(|effect| matches!(
            effect,
            SftpWorkspaceEffect::TreeChildrenLoadFailed { path, .. } if path == "/root/first"
        )));
    }
}

#[cfg(test)]
mod preview_tests {
    use super::*;
    use gpui::TestAppContext;
    use oxideterm_gpui_editor::TextEditorView;

    #[gpui::test]
    fn only_visible_text_previews_receive_editor_keys(cx: &mut TestAppContext) {
        let entity = cx.new(SftpWorkspaceEntity::new);
        let editor =
            cx.new(|cx| TextEditorView::new("# title", &oxideterm_theme::default_tokens(), cx));
        entity.update(cx, |sftp, _| {
            sftp.preview_editor = Some(editor);
            sftp.preview_content = Some(Arc::new(PreviewContent::Text {
                version: None,
                data: "# title".into(),
                mime_type: Some("text/markdown".into()),
                language: Some("markdown".into()),
                encoding: "utf-8".into(),
                confidence: 1.0,
                has_bom: false,
            }));
            sftp.set_dialog(SftpDialog::Preview {
                name: "readme.md".into(),
            });
            assert!(!sftp.preview_text_editor_visible());
            sftp.preview_markdown_source_mode = true;
            assert!(sftp.preview_text_editor_visible());
            sftp.set_dialog(SftpDialog::Editor {
                name: "readme.md".into(),
            });
            assert!(sftp.preview_text_editor_visible());
            sftp.set_dialog(SftpDialog::EditorCloseConfirm {
                name: "readme.md".into(),
            });
            assert!(!sftp.preview_text_editor_visible());
        });
    }

    #[gpui::test]
    fn preview_save_shares_the_captured_version_across_later_edits(cx: &mut TestAppContext) {
        let entity = cx.new(SftpWorkspaceEntity::new);
        let original: Arc<str> = "saved\n中文".into();
        let editor = cx.new(|cx| {
            TextEditorView::new(original.clone(), &oxideterm_theme::default_tokens(), cx)
        });
        entity.update(cx, |sftp, _| {
            sftp.preview_editor_initial_content = original.clone();
            sftp.preview_editor_observed_content = original.clone();
            sftp.preview_path = Some("/tmp/shared.txt".into());
            sftp.preview_content = Some(Arc::new(PreviewContent::Text {
                data: original.to_string(),
                version: Some("sftp-sha256:opened".into()),
                mime_type: None,
                language: None,
                encoding: "UTF-8".into(),
                confidence: 1.0,
                has_bom: false,
            }));
        });
        let captured = Arc::new(std::sync::Mutex::new(None));
        let observed = captured.clone();
        let _subscription = entity.update(cx, |_, cx| {
            cx.subscribe(&entity, move |_, _, event: &SftpWorkspaceEvent, _| {
                if let SftpWorkspaceEvent::PreviewSaveRequested {
                    path,
                    content,
                    expected_version,
                    ..
                } = event
                {
                    assert_eq!(path, "/tmp/shared.txt");
                    assert_eq!(expected_version.as_deref(), Some("sftp-sha256:opened"));
                    *observed.lock().unwrap() = Some(content.clone());
                }
            })
        });
        editor.update(cx, |editor, cx| editor.insert_text("new\n", cx));
        let version = cx.read(|cx| editor.read(cx).buffer().text_snapshot());
        entity.update(cx, |sftp, cx| {
            sftp.sync_preview_editor_state(&editor, cx);
            assert!(Arc::ptr_eq(&version, &sftp.preview_editor_observed_content));
            sftp.save_preview_editor_content(version.clone(), cx);
        });
        let saved = captured
            .lock()
            .unwrap()
            .take()
            .expect("save request delivered");
        assert!(Arc::ptr_eq(&saved, &version));
        editor.update(cx, |editor, cx| editor.insert_text("later", cx));
        entity.update(cx, |sftp, cx| sftp.sync_preview_editor_state(&editor, cx));
        assert_eq!(saved.as_ref(), "new\nsaved\n中文");
        cx.read(|cx| {
            assert_eq!(
                entity.read(cx).preview_editor_observed_content.as_ref(),
                "new\nlatersaved\n中文"
            );
            assert_eq!(
                entity.read(cx).preview_editor_initial_content.as_ref(),
                "saved\n中文"
            );
        });
        entity.update(cx, |sftp, cx| {
            sftp.preview_editor = Some(editor.clone());
            sftp.apply_preview_saved(
                sftp.preview_generation,
                "/tmp/shared.txt".into(),
                saved,
                Ok(oxideterm_sftp::SftpPreviewSaveResult {
                    version: Some("updated".into()),
                    mtime: None,
                    size: None,
                    encoding_used: "UTF-8".into(),
                    atomic_write: true,
                }),
                "",
                cx,
            );
            assert!(sftp.preview_editor_dirty && editor.read(cx).buffer().is_dirty());
            assert_eq!(&*sftp.preview_editor_initial_content, "new\nsaved\n中文");
            assert_eq!(
                &*sftp.preview_editor_observed_content,
                "new\nlatersaved\n中文"
            );
        });
    }
}

#[cfg(test)]
mod transfer_tests {
    use super::*;
    use gpui::TestAppContext;

    fn file(name: &str, path: &str, file_type: SftpFileType) -> SftpFileEntry {
        SftpFileEntry {
            name: name.to_string(),
            path: path.to_string(),
            file_type,
            size_known: true,
            size: 1,
            modified: None,
            permissions: None,
            owner: None,
            group: None,
            is_symlink: false,
            symlink_target: None,
        }
    }

    fn pending(name: &str) -> SftpPendingTransfer {
        SftpPendingTransfer {
            name: name.to_string(),
            direction: SftpTransferDirection::Upload,
            source: SftpFileEntry {
                name: name.to_string(),
                path: format!("C:\\local\\{name}"),
                file_type: SftpFileType::File,
                size_known: true,
                size: 1,
                modified: None,
                permissions: None,
                owner: None,
                group: None,
                is_symlink: false,
                symlink_target: None,
            },
            protocol_override: None,
        }
    }

    #[gpui::test]
    fn terminal_drop_uploads_use_explicit_target_directory(cx: &mut TestAppContext) {
        let entity = cx.new(SftpWorkspaceEntity::new);
        entity.update(cx, |sftp, _cx| {
            sftp.remote_path = "/visible".to_string();
        });
        let target_files = vec![file(
            "existing.txt",
            "/target/existing.txt",
            SftpFileType::File,
        )];
        let launches = entity.update(cx, |sftp, cx| {
            sftp.prepare_transfer_launches(
                SftpRemoteId::Node(NodeId::new("node")),
                vec![pending("dropped.txt")],
                HashMap::new(),
                Some(("/target", &target_files)),
                RemoteTransferProtocol::Sftp,
                cx,
            )
        });
        assert_eq!(launches.len(), 1);
        assert_eq!(launches[0].remote_path, "/target/dropped.txt");
        assert_ne!(launches[0].remote_path, "/visible/dropped.txt");
    }

    #[gpui::test]
    fn terminal_drop_rename_conflict_uses_target_snapshot(cx: &mut TestAppContext) {
        let entity = cx.new(SftpWorkspaceEntity::new);
        let target_files = vec![file(
            "dropped.txt",
            "/target/dropped.txt",
            SftpFileType::File,
        )];
        let resolved_actions =
            HashMap::from([("dropped.txt".to_string(), SftpConflictResolution::Rename)]);
        let launches = entity.update(cx, |sftp, cx| {
            sftp.prepare_transfer_launches(
                SftpRemoteId::Node(NodeId::new("node")),
                vec![pending("dropped.txt")],
                resolved_actions,
                Some(("/target", &target_files)),
                RemoteTransferProtocol::Sftp,
                cx,
            )
        });
        assert_eq!(launches.len(), 1);
        assert_eq!(launches[0].remote_path, "/target/dropped (1).txt");
    }

    #[test]
    fn terminal_drop_ask_keeps_both_files() {
        assert_eq!(
            sftp_terminal_drop_conflict_resolution(oxideterm_settings::ConflictAction::Ask),
            SftpConflictResolution::Rename
        );
        assert_eq!(
            sftp_terminal_drop_conflict_resolution(oxideterm_settings::ConflictAction::Overwrite),
            SftpConflictResolution::Overwrite
        );
        assert_eq!(
            sftp_terminal_drop_conflict_resolution(oxideterm_settings::ConflictAction::Skip),
            SftpConflictResolution::Skip
        );
        assert_eq!(
            sftp_terminal_drop_conflict_resolution(oxideterm_settings::ConflictAction::Rename),
            SftpConflictResolution::Rename
        );
    }
}
