use super::*;
use gpui::TestAppContext;
use oxideterm_connections::{
    ConnectionStore, ConnectionStoreData, MoshProfile, SavedAuth, SavedConnection,
    SavedUpstreamProxyPolicy, SerialProfile, TelnetProfile,
};

pub(in crate::workspace) fn isolated_workspace_fixture(
    cx: &mut TestAppContext,
    fixture_key: &str,
) -> Option<std::path::PathBuf> {
    let executable = std::env::current_exe().unwrap();
    if let Some(fixture_dir) = std::env::var_os(fixture_key) {
        let fixture_dir = std::path::PathBuf::from(fixture_dir);
        assert!(default_settings_path().starts_with(&fixture_dir));
        return Some(fixture_dir);
    }

    // Workspace storage is process-wide; keep settings and connection fixtures isolated.
    let directory = tempfile::tempdir_in(executable.parent().unwrap()).unwrap();
    let child = directory.path().join(executable.file_name().unwrap());
    std::fs::hard_link(&executable, &child).unwrap();
    std::fs::write(directory.path().join("portable"), []).unwrap();
    // A blocked UI callback cannot enforce its own deadline. Keep the watchdog
    // and both pipe readers in the parent, independent of the GPUI scheduler.
    use std::process::Stdio;
    use tokio::io::AsyncReadExt;
    let name = cx.test_function_name().unwrap();
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let result = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            let mut child = tokio::process::Command::new(child)
                .arg(name)
                .arg("--nocapture")
                .env(fixture_key, directory.path())
                .env_remove("APPIMAGE")
                .current_dir(directory.path())
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true)
                .spawn()
                .unwrap();
            let mut out = child.stdout.take().unwrap();
            let mut err = child.stderr.take().unwrap();
            let result = tokio::time::timeout(std::time::Duration::from_secs(45), async {
                tokio::try_join!(
                    child.wait(),
                    out.read_to_end(&mut stdout),
                    err.read_to_end(&mut stderr)
                )
            })
            .await;
            if result.is_err() {
                let _ = child.kill().await;
            }
            result
        });
    assert!(
        matches!(&result, Ok(Ok((status, _, _))) if status.success()),
        "isolated workspace test {name} failed (45s deadline): {result:?}\n{}\n{}",
        String::from_utf8_lossy(&stdout),
        String::from_utf8_lossy(&stderr)
    );
    None
}
fn workspace_with_console_profiles<'a>(
    cx: &'a mut TestAppContext,
    fixture_dir: &std::path::Path,
) -> (Entity<WorkspaceApp>, &'a mut TestAppContext) {
    // The native settings watcher wakes GPUI from an OS thread even when
    // the test only exercises a dialog, not a network connection.
    cx.executor().allow_parking();
    let settings_path = default_settings_path();
    let mut settings = SettingsStore::load_from_path(settings_path).unwrap();
    settings.settings_mut().ssh_config.auto_load_hosts = false;
    settings.settings_mut().onboarding_completed = true;
    settings.save().unwrap();

    let mut telnet = TelnetProfile::new("Telnet", "telnet.test", 23);
    let mut mosh = MoshProfile::new("Mosh", "mosh.test", 22, "deploy", SavedAuth::Agent);
    let mut serial = SerialProfile::new("Serial", "COM3");
    for id in [&mut telnet.id, &mut mosh.id, &mut serial.id] {
        *id = "shared-profile-id".into();
    }
    let connections_path = fixture_dir.join("console-history-connections.json");
    std::fs::write(
        &connections_path,
        serde_json::to_vec(&ConnectionStoreData {
            telnet_profiles: vec![telnet],
            mosh_profiles: vec![mosh],
            serial_profiles: vec![serial],
            ..ConnectionStoreData::default()
        })
        .unwrap(),
    )
    .unwrap();
    let connections = ConnectionStore::load(connections_path).unwrap();

    let (shell, cx) = cx.add_window_view(|window, cx| {
        let workspace = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
        WorkspaceWindowShell::new(workspace, window, cx)
    });
    let workspace = shell.read_with(cx, |shell, _| shell.session_entity());
    workspace.update(cx, |workspace, _cx| {
        workspace.connection_store = connections;
    });
    (workspace, cx)
}

fn history_scopes(workspace: &WorkspaceApp) -> HashSet<String> {
    workspace
        .terminal_history_store
        .histories()
        .into_iter()
        .map(|(scope, _, _)| scope)
        .collect()
}

pub(in crate::workspace) fn saved_connection_fixture(auth: SavedAuth) -> SavedConnection {
    let now = Utc::now();
    SavedConnection {
        id: "conn-1".to_string(),
        version: 1,
        name: "Home".to_string(),
        group: Some("Ungrouped".to_string()),
        notes: None,
        host: "192.168.1.2".to_string(),
        port: 22,
        username: "me".to_string(),
        auth,
        proxy_chain: Vec::new(),
        upstream_proxy: SavedUpstreamProxyPolicy::UseGlobal,
        proxy_command: None,
        options: oxideterm_connections::ConnectionOptions::default(),
        created_at: now,
        last_used_at: None,
        updated_at: Some(now),
        color: None,
        icon_background_color: None,
        icon: None,
        tags: Vec::new(),
        post_connect_command: None,
        privilege_credentials: Vec::new(),
    }
}

#[gpui::test]
fn console_profile_deletes_retire_their_history_scopes(cx: &mut TestAppContext) {
    let Some(fixture_dir) = isolated_workspace_fixture(cx, "OXIDETERM_SESSION_DELETE_TEST_DIR")
    else {
        return;
    };
    let (workspace, cx) = workspace_with_console_profiles(cx, &fixture_dir);
    let serial_scope = serde_json::json!(["serial", "shared-profile-id", "COM3"]).to_string();
    let telnet_scope =
        serde_json::json!(["telnet", "shared-profile-id", "telnet.test", 23]).to_string();
    let unrelated_scope =
        serde_json::json!(["telnet", "other-profile-id", "other.test", 23]).to_string();

    workspace.update(cx, |workspace, cx| {
        let _serial_history = workspace
            .terminal_history_store
            .history(serial_scope.clone(), "Serial".into());
        let _telnet_history = workspace
            .terminal_history_store
            .history(telnet_scope.clone(), "Telnet".into());
        let _unrelated_history = workspace
            .terminal_history_store
            .history(unrelated_scope.clone(), "Other".into());

        // Single delete removes only the matching serial profile and its history scope.
        workspace.request_session_manager_row_delete(
            SessionManagerRowActionTarget::Serial("shared-profile-id".to_owned()),
            cx,
        );
        workspace.confirm_session_manager_delete(cx);

        assert_eq!(
            history_scopes(workspace),
            HashSet::from([telnet_scope, unrelated_scope.clone()])
        );
        assert!(
            workspace
                .connection_store
                .serial_profiles()
                .iter()
                .all(|profile| profile.id != "shared-profile-id")
        );

        // Batch delete removes the remaining telnet profile without touching unrelated scopes.
        workspace.delete_selected_session_items(
            vec![SessionManagerSelectionTarget::Telnet(
                "shared-profile-id".into(),
            )],
            cx,
        );

        assert_eq!(history_scopes(workspace), HashSet::from([unrelated_scope]));
        assert!(
            workspace
                .connection_store
                .telnet_profiles()
                .iter()
                .all(|profile| profile.id != "shared-profile-id")
        );
    });
}

#[gpui::test]
fn selected_tunnels_share_host_auth_and_leave_manager_active(cx: &mut TestAppContext) {
    let Some(dir) = isolated_workspace_fixture(cx, "OXIDETERM_TUNNEL_BATCH_TEST_DIR") else {
        return;
    };
    let (workspace, cx) = workspace_with_console_profiles(cx, &dir);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut host = saved_connection_fixture(SavedAuth::Password {
        empty_password: false,
        keychain_id: None,
        plaintext_password: None,
    });
    host.host = "127.0.0.1".into();
    host.port = listener.local_addr().unwrap().port();
    let mut other = host.clone();
    other.id = "other".into();
    other.username = "other".into();
    other.options.dedicated_new_terminal_connection = true;
    let mut restricted = host.clone();
    restricted.id = "single-channel".into();
    restricted.username = "restricted".into();
    restricted.options.ssh_channel_strategy =
        oxideterm_connections::SshChannelStrategy::DedicatedPerConsumer;
    let path = dir.join("tunnel-hosts.json");
    std::fs::write(
        &path,
        serde_json::to_vec(&ConnectionStoreData {
            connections: vec![host, other, restricted],
            ..Default::default()
        })
        .unwrap(),
    )
    .unwrap();

    let window = cx.windows()[0];
    window
        .update(cx, |_, window, cx| {
            workspace.update(cx, |ws, cx| {
                ws.connection_store = ConnectionStore::load(path).unwrap();
                ws.open_session_manager_tab(window, cx);
                let manager = ws.active_tab_id(cx).unwrap();
                let store = ws.forwarding_service.registry().saved_store().unwrap();
                for (id, owner) in [
                    ("dev", "conn-1"),
                    ("other-dev", "other"),
                    ("restricted", "single-channel"),
                    ("uat", "conn-1"),
                    ("prod", "conn-1"),
                ] {
                    let mut rule = oxideterm_forwarding::ForwardRule::local(
                        "127.0.0.1",
                        3307,
                        "localhost",
                        3306,
                    );
                    rule.id = id.into();
                    let mut saved = oxideterm_forwarding::PersistedForward::new(
                        id.into(),
                        String::new(),
                        Some(owner.into()),
                        rule.forward_type,
                        rule,
                        false,
                    );
                    saved.tunnel = Some(oxideterm_forwarding::SshTunnelProfile {
                        name: id.into(),
                        group: None,
                        connect_on_startup: false,
                    });
                    store.persist_forward(saved).unwrap();
                    let catalog = ws.session_manager_catalog_environment(true, cx);
                    assert!(catalog.items.iter().any(|row| matches!(&row.target, SessionManagerOpenTarget::Tunnel(key) if key == id)));
                    assert_eq!(catalog.disabled_tunnels.contains(id), id == "restricted");
                }
                ws.start_ssh_tunnels(
                    &[
                        "dev".into(),
                        "restricted".into(),
                        "uat".into(),
                        "other-dev".into(),
                    ],
                    false,
                    window,
                    cx,
                );
                let catalog = ws.session_manager_catalog_environment(true, cx);
                assert_eq!(catalog.tunnel_status.get("dev"), Some(&TunnelDisplayStatus::Starting));
                let first = ws.saved_ssh_nodes["conn-1"].clone();
                let other = ws.saved_ssh_nodes["other"].clone();
                assert_ne!(first, other);
                assert!(!ws.saved_ssh_nodes.contains_key("single-channel"));
                assert_eq!(
                    ws.ssh_tunnel_status("dev"),
                    oxideterm_forwarding::ForwardStatus::Starting
                );
                assert_eq!(
                    ws.ssh_tunnel_status("uat"),
                    oxideterm_forwarding::ForwardStatus::Starting
                );
                assert_eq!(
                    ws.ssh_tunnel_status("prod"),
                    oxideterm_forwarding::ForwardStatus::Stopped
                );
                assert_eq!(
                    ws.ssh_tunnel_status("other-dev"),
                    oxideterm_forwarding::ForwardStatus::Starting
                );
                // A failed transport clears exactly the rules sharing that host's authentication.
                ws.resume_ssh_tunnel_starts(&first, &NodeReadiness::Error, cx);
                assert_eq!(
                    ws.ssh_tunnel_status("dev"),
                    oxideterm_forwarding::ForwardStatus::Stopped
                );
                assert_eq!(
                    ws.ssh_tunnel_status("uat"),
                    oxideterm_forwarding::ForwardStatus::Stopped
                );
                assert_eq!(
                    ws.ssh_tunnel_status("other-dev"),
                    oxideterm_forwarding::ForwardStatus::Starting
                );
                assert_eq!(ws.active_tab_id(cx), Some(manager));
                assert!(ws.tabs(cx).iter().all(|tab| tab.kind != TabKind::Forwards));
            })
        })
        .unwrap();
}

#[gpui::test]
fn ide_access_prompt_defers_tab_creation_and_excludes_discovery_terminal_tools(
    cx: &mut TestAppContext,
) {
    let Some(fixture_dir) = isolated_workspace_fixture(cx, "OXIDETERM_IDE_ACCESS_PROMPT_TEST_DIR")
    else {
        return;
    };
    let (workspace, cx) = workspace_with_console_profiles(cx, &fixture_dir);
    let window_handle = cx.windows()[0];
    let node_id = NodeId::new("ide-choice-host");
    workspace.update(cx, |workspace, _cx| {
        let asset = oxideterm_discovery::DiscoveryOrigin::new(
            "source".into(),
            "ide-asset".into(),
            uuid::Uuid::new_v4(),
        )
        .with_asset_session(true);
        asset.connected();
        workspace.node_router.upsert_node(
            node_id.clone(),
            SshConfig {
                discovery_origin: Some(asset),
                ..Default::default()
            },
        );
        assert!(!workspace.node_allows_drill_down(&node_id));
        workspace.ssh_nodes.insert(
            node_id.clone(),
            super::super::WorkspaceSshNode::new(
                None,
                &SshConfig::default(),
                "Choice Host".into(),
                Vec::new(),
                oxideterm_ssh::NodeReadiness::Ready,
            ),
        );
    });
    let tab_ids = |cx: &TestAppContext| {
        workspace.read_with(cx, |workspace, cx| {
            workspace
                .tabs(cx)
                .iter()
                .map(|tab| tab.id)
                .collect::<Vec<_>>()
        })
    };
    let original_tabs = tab_ids(cx);
    let prompt_open = |cx: &mut TestAppContext| {
        window_handle
            .update(cx, |_, window, cx| {
                // Keyboard routing uses the rendered custom prompt's focus tree.
                window.draw(cx).clear(cx);
                window.has_active_prompt()
            })
            .unwrap()
    };
    window_handle
        .update(cx, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                let target = NodeId::new("discovered-host");
                let origin = oxideterm_discovery::DiscoveryOrigin::new(
                    "source".into(),
                    "host".into(),
                    uuid::Uuid::new_v4(),
                );
                origin.connected();
                workspace.node_router.upsert_node(
                    target.clone(),
                    SshConfig {
                        discovery_origin: Some(origin),
                        ..Default::default()
                    },
                );
                workspace.open_sftp_tab_surface(target.clone(), None, cx);
                workspace.open_ide_folder_picker_tab_at_path(
                    target.clone(),
                    "/work".into(),
                    window,
                    cx,
                );
                workspace.open_forwards_tab(target, window, cx);
            });
        })
        .unwrap();
    assert_eq!(tab_ids(cx), original_tabs);
    assert!(!prompt_open(cx));
    let open = |from_cwd: bool, cx: &mut TestAppContext| {
        window_handle
            .update(cx, |_, window, cx| {
                workspace.update(cx, |workspace, cx| {
                    if from_cwd {
                        workspace.open_terminal_cwd_path_in_ide(
                            node_id.clone(),
                            "/work".into(),
                            window,
                            cx,
                        );
                    } else {
                        workspace.open_ide_folder_picker_tab(node_id.clone(), window, cx);
                    }
                });
            })
            .unwrap();
        assert!(prompt_open(cx));
        assert_eq!(tab_ids(cx), original_tabs);
    };
    open(false, cx);
    cx.simulate_keystrokes(window_handle, "escape");
    assert!(!prompt_open(cx));
    assert_eq!(tab_ids(cx), original_tabs);
    open(true, cx);
    // Node readiness alone cannot unlock SSH. With no verified transport,
    // arrow navigation must leave SFTP selected instead of opening the SSH subdialog.
    cx.simulate_keystrokes(window_handle, "down");
    assert_eq!(tab_ids(cx), original_tabs);
    cx.simulate_keystrokes(window_handle, "enter");
    assert!(!prompt_open(cx));
    workspace.read_with(cx, |workspace, cx| {
        let ide_tabs: Vec<_> = workspace
            .tabs(cx)
            .iter()
            .filter(|tab| tab.kind == TabKind::Ide)
            .collect();
        assert_eq!(ide_tabs.len(), 1);
        assert_eq!(ide_tabs[0].title, "Choice Host");
        assert_eq!(workspace.active_tab_id(cx), Some(ide_tabs[0].id));
        let surface = workspace
            .ide_workspace
            .read(cx)
            .surface(ide_tabs[0].id)
            .unwrap();
        assert_eq!(
            surface.read(cx).mount(),
            oxideterm_gpui_ide::IdeSurfaceMount::MainWindow
        );
    });
}

#[gpui::test]
fn sidebar_search_owns_keys_only_while_the_disclosure_is_visible(cx: &mut TestAppContext) {
    let Some(fixture_dir) =
        isolated_workspace_fixture(cx, "OXIDETERM_SIDEBAR_SEARCH_GATE_TEST_DIR")
    else {
        return;
    };
    let (workspace, cx) = workspace_with_console_profiles(cx, &fixture_dir);

    workspace.update(cx, |workspace, cx| {
        workspace.set_sidebar_section(SidebarSection::Connections, cx);
        workspace
            .connections
            .session_manager
            .update(cx, |manager, _cx| {
                manager.search_query = "web".into();
                manager.focused_input = Some(SessionManagerInput::Search);
            });

        // With the disclosure closed the field must not capture keys, so the
        // active terminal keeps its keyboard model.
        assert_eq!(workspace.active_session_manager_input(cx), None);

        workspace
            .connections
            .session_manager
            .update(cx, SessionManagerState::open_sidebar_search);
        assert_eq!(
            workspace.active_session_manager_input(cx),
            Some(SessionManagerInput::Search)
        );

        // The header sort menu owns the panel keyboard while it is open.
        workspace
            .connections
            .session_manager
            .update(cx, |manager, cx| {
                manager.set_sidebar_sort_open(true, cx);
            });
        assert_eq!(workspace.active_session_manager_input(cx), None);
        workspace
            .connections
            .session_manager
            .update(cx, |manager, cx| {
                manager.set_sidebar_sort_open(false, cx);
            });

        // Escape collapses the disclosure and drops the draft, matching the
        // active-sessions search.
        let escape = gpui::KeyDownEvent {
            keystroke: gpui::Keystroke {
                modifiers: gpui::Modifiers::default(),
                key: "escape".into(),
                key_char: None,
            },
            is_held: false,
            prefer_character_input: false,
        };
        assert!(workspace.handle_session_manager_key(&escape, cx));
        assert!(
            !workspace
                .connections
                .session_manager
                .read(cx)
                .sidebar_search_open
        );
        assert!(
            workspace
                .connections
                .session_manager
                .read(cx)
                .search_query
                .is_empty()
        );
        assert_eq!(
            workspace
                .connections
                .session_manager
                .read(cx)
                .focused_input(),
            None
        );
    });

    workspace.update(cx, |workspace, cx| {
        let visible_count = workspace
            .session_manager_catalog_environment(true, cx)
            .items
            .len();
        assert!(visible_count > 1);
        workspace
            .connections
            .session_manager
            .update(cx, SessionManagerState::open_sidebar_search);
        workspace
            .connections
            .session_manager
            .update(cx, |manager, _| {
                manager.search_query = "telnet".into();
                manager.focused_input = Some(SessionManagerInput::Search);
            });
        assert_eq!(
            workspace
                .session_manager_catalog_environment(true, cx)
                .items
                .len(),
            1
        );
        workspace.set_sidebar_section(SidebarSection::Sessions, cx);
        workspace.set_sidebar_section(SidebarSection::Connections, cx);
        assert!(
            !workspace
                .connections
                .session_manager
                .read(cx)
                .sidebar_search_open
        );
        assert_eq!(
            workspace
                .session_manager_catalog_environment(true, cx)
                .items
                .len(),
            visible_count
        );
        assert_eq!(
            workspace
                .connections
                .session_manager
                .read(cx)
                .focused_input(),
            None
        );
    });
}

#[gpui::test]
fn group_dialog_name_field_owns_keys_without_the_session_manager_tab(cx: &mut TestAppContext) {
    let Some(fixture_dir) = isolated_workspace_fixture(cx, "OXIDETERM_GROUP_DIALOG_GATE_TEST_DIR")
    else {
        return;
    };
    let (workspace, cx) = workspace_with_console_profiles(cx, &fixture_dir);

    workspace.update(cx, |workspace, cx| {
        workspace.set_sidebar_section(SidebarSection::Connections, cx);
        workspace
            .connections
            .session_manager
            .update(cx, |manager, _cx| {
                manager.focused_input = Some(SessionManagerInput::GroupName);
            });

        // While no dialog is open the draft field must not capture keys, so
        // the active terminal keeps its keyboard model.
        assert_eq!(workspace.active_session_manager_input(cx), None);

        // The root mounts the group manager dialog for the sidebar form, so
        // its field owns keys while the dialog is open even though no
        // Session Manager tab exists underneath.
        workspace
            .connections
            .session_manager
            .update(cx, |manager, _cx| {
                manager.show_group_manager = true;
            });
        assert_eq!(
            workspace.active_session_manager_input(cx),
            Some(SessionManagerInput::GroupName)
        );
    });

    cx.windows()[0]
        .update(cx, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                assert!(
                    workspace
                        .tabs(cx)
                        .iter()
                        .all(|tab| tab.kind != TabKind::SessionManager)
                );
                let escape = KeyDownEvent {
                    keystroke: gpui::Keystroke::parse("escape").unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                };
                // Keep the group manager open behind a valid batch confirmation.
                workspace
                    .connections
                    .session_manager
                    .update(cx, |manager, _| {
                        manager
                            .selected_items
                            .insert(SessionManagerSelectionTarget::Telnet(
                                "shared-profile-id".into(),
                            ));
                    });
                workspace
                    .connections
                    .session_manager
                    .update(cx, SessionManagerState::request_selected_delete);
                assert!(
                    workspace
                        .connections
                        .session_manager
                        .read(cx)
                        .delete_confirm
                        .is_some()
                );
                assert!(workspace.capture_active_window_modal_key(&escape, window, cx));
                assert!(
                    workspace
                        .connections
                        .session_manager
                        .read(cx)
                        .delete_confirm
                        .is_none()
                );
                assert!(
                    workspace
                        .connections
                        .session_manager
                        .read(cx)
                        .show_group_manager
                );
                assert!(workspace.capture_active_window_modal_key(&escape, window, cx));
                assert!(
                    !workspace
                        .connections
                        .session_manager
                        .read(cx)
                        .show_group_manager
                );
                assert_eq!(
                    workspace.connection_store.telnet_profiles()[0].name,
                    "Telnet"
                );
            })
        })
        .unwrap();
}

#[gpui::test]
fn session_manager_sidebar_loads_ssh_config_without_opening_a_tab(cx: &mut TestAppContext) {
    let Some(fixture_dir) = isolated_workspace_fixture(cx, "OXIDETERM_SIDEBAR_SSH_CONFIG_TEST_DIR")
    else {
        return;
    };
    let ssh_dir = oxideterm_portable_runtime::portable_ssh_dir()
        .unwrap()
        .unwrap();
    assert!(ssh_dir.starts_with(&fixture_dir));
    std::fs::create_dir_all(&ssh_dir).unwrap();
    std::fs::write(
        ssh_dir.join("config"),
        "Host sidebar-fixture\n    HostName server.invalid\n    User demo\n",
    )
    .unwrap();
    let (workspace, cx) = workspace_with_console_profiles(cx, &fixture_dir);
    let (loaded, receiver) = tokio::sync::oneshot::channel();
    let (observation, runtime) = workspace.update(cx, |workspace, cx| {
        let manager = workspace.connections.session_manager.clone();
        assert!(manager.read(cx).ssh_config_hosts.is_empty());
        let mut loaded = Some(loaded);
        let observation = cx.observe(&manager, move |_, manager, cx| {
            let manager = manager.read(cx);
            if (!manager.ssh_config_hosts.is_empty() || manager.status.is_some())
                && let Some(loaded) = loaded.take()
            {
                let _ = loaded.send(());
            }
        });
        workspace
            .settings_store
            .settings_mut()
            .ssh_config
            .auto_load_hosts = true;
        workspace.set_sidebar_section(SidebarSection::Connections, cx);
        (observation, workspace.forwarding_runtime.clone())
    });
    let load =
        runtime.spawn(async move { tokio::time::timeout(Duration::from_secs(5), receiver).await });
    cx.foreground_executor()
        .block_test(load)
        .unwrap()
        .expect("sidebar SSH config discovery timed out")
        .expect("discovery observer must stay alive until completion");
    drop(observation);
    workspace.read_with(cx, |workspace, cx| {
        assert!(
            workspace
                .tabs(cx)
                .iter()
                .all(|tab| tab.kind != TabKind::SessionManager)
        );
        let aliases = workspace
            .session_manager_catalog_environment(true, cx)
            .items
            .iter()
            .filter_map(|item| match &item.target {
                SessionManagerOpenTarget::SshConfig(_) => Some(item.name.clone()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(aliases, ["sidebar-fixture"]);
    });
}

#[gpui::test]
fn sftp_dialog_below_the_session_manager_is_visible_and_owns_escape(cx: &mut TestAppContext) {
    use crate::workspace::sftp::{SftpDialog, SftpPane, SftpRemoteId, SftpSurfaceId};
    use oxideterm_gpui_ui::motion::ExitPhase;

    let Some(fixture_dir) = isolated_workspace_fixture(cx, "OXIDETERM_SIDEBAR_SFTP_MODAL_TEST_DIR")
    else {
        return;
    };
    let (workspace, cx) = workspace_with_console_profiles(cx, &fixture_dir);
    cx.windows()[0]
        .update(cx, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.set_sidebar_section(SidebarSection::Connections, cx);
                let node = NodeId::new("sidebar-sftp-fixture");
                workspace.embedded_sftp =
                    oxideterm_gpui_sftp::EmbeddedSftpSidebar::FollowFocus(Some(node.clone()));
                workspace.sftp_view.update(cx, |sftp, _| {
                    sftp.activate_view(SftpSurfaceId::Sidebar, SftpRemoteId::Node(node));
                    sftp.set_dialog(SftpDialog::Delete {
                        pane: SftpPane::Remote,
                        files: vec!["sample.txt".into()].into(),
                        paths: Vec::new(),
                    });
                });
                assert!(matches!(
                    workspace.embedded_sftp_sidebar_dialog_view(cx).and_then(|view| view.dialog()),
                    Some(SftpDialog::Delete { files, .. }) if files.as_slice() == ["sample.txt"]
                ));
                let escape = KeyDownEvent {
                    keystroke: gpui::Keystroke::parse("escape").unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                };
                assert!(workspace.capture_active_window_modal_key(&escape, window, cx));
                assert!(
                    workspace
                        .embedded_sftp_sidebar_dialog_view(cx)
                        .is_none_or(|view| view.dialog_phase() == ExitPhase::Exiting)
                );
            })
        })
        .unwrap();
}

#[gpui::test]
fn cloud_sync_enable_sensitive_confirm_renders_and_enables_scope(cx: &mut TestAppContext) {
    use crate::workspace::cloud_sync::CloudSyncConfirm;
    use oxideterm_cloud_sync::BackendType;
    use oxideterm_gpui_cloud_sync::{CloudSyncSelectAction, CloudSyncTab};
    use oxideterm_gpui_ui::motion::ExitPhase;

    let Some(fixture_dir) =
        isolated_workspace_fixture(cx, "OXIDETERM_CLOUD_SYNC_CONFIRM_RENDER_TEST_DIR")
    else {
        return;
    };
    let (workspace, cx) = workspace_with_console_profiles(cx, &fixture_dir);
    let window_handle = cx.windows()[0];
    window_handle
        .update(cx, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace.open_cloud_sync_tab(window, cx);
                workspace.cloud_sync.update(cx, |sync, cx| {
                    sync.view.set_active_tab(CloudSyncTab::Configure);
                    sync.apply_select_action(
                        CloudSyncSelectAction::Backend(BackendType::GithubGist),
                        cx,
                    );
                    sync.view.confirm = Some(CloudSyncConfirm::EnableSensitiveSync);
                    sync.view.confirm_presence.reopen();
                    sync.view.confirm_focused_action = None;
                    cx.notify();
                });
            });
        })
        .unwrap();

    // Drawing the main window renders CloudSyncConfirmPortal, whose frame
    // builder queries selectable-text/IME state while GPUI holds the portal
    // render lease.
    window_handle
        .update(cx, |_, window, cx| {
            window.draw(cx).clear(cx);
        })
        .unwrap();

    workspace.read_with(cx, |workspace, cx| {
        assert_eq!(
            workspace.active_window_modal_owner(cx),
            Some(
                crate::workspace::root::modal_owner::ActiveWindowModalOwner::CloudSync {
                    phase: ExitPhase::Visible,
                }
            )
        );
    });

    window_handle
        .update(cx, |_, window, cx| {
            workspace.update(cx, |workspace, cx| {
                for key in ["tab", "tab", "enter"] {
                    let event = KeyDownEvent {
                        keystroke: gpui::Keystroke::parse(key).unwrap(),
                        is_held: false,
                        prefer_character_input: false,
                    };
                    assert!(workspace.capture_active_window_modal_key(&event, window, cx));
                }
            });
            window.draw(cx).clear(cx);
        })
        .unwrap();

    workspace.read_with(cx, |workspace, cx| {
        assert_eq!(
            workspace
                .cloud_sync
                .read(cx)
                .controller
                .store
                .state()
                .sync_scope
                .sync_sensitive_credentials,
            Some(true)
        );
    });
}
