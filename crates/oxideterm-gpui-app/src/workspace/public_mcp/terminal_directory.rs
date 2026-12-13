use super::{
    ClientRef, DomainRequest, PublicMcpTerminalRecord, PublicToolCall, ToolEnvelope, ToolGroup,
    WorkspaceApp, finish_serialized,
};
use gpui::{App, Context};
use oxideterm_gpui_terminal::TerminalPane;
use oxideterm_public_mcp::{TerminalControlAction, TerminalInputState, TerminalRef};
use oxideterm_public_mcp_host::VisibleTerminal;
use oxideterm_terminal::TerminalSessionKind;
use oxideterm_workspace::TerminalSessionId;
use serde_json::json;
use std::sync::Arc;

fn transport(kind: TerminalSessionKind) -> &'static str {
    match kind {
        TerminalSessionKind::LocalPty => "local",
        TerminalSessionKind::SshPty => "ssh",
        TerminalSessionKind::Telnet => "telnet",
        TerminalSessionKind::Mosh => "mosh",
        TerminalSessionKind::Et => "et",
        TerminalSessionKind::Serial => "serial",
        TerminalSessionKind::Ble => "ble",
        TerminalSessionKind::ContainerExec => "container",
        TerminalSessionKind::SftpConsole => "sftp_console",
    }
}

impl WorkspaceApp {
    pub(in crate::workspace) fn mark_manual_terminal_created(
        &mut self,
        id: TerminalSessionId,
        cx: &App,
    ) {
        // Callers identify manual product launches. Raw pane registration also covers
        // restored, plugin, ACP, and synthetic views and is deliberately insufficient.
        if !manual_ui_request() {
            return;
        }
        self.record_terminal_creator(id, None, cx);
    }

    pub(in crate::workspace) fn mark_public_mcp_terminal_created(
        &mut self,
        id: TerminalSessionId,
        client: &ClientRef,
        cx: &mut Context<Self>,
    ) {
        self.record_terminal_creator(id, Some(client.clone()), cx);
    }

    pub(in crate::workspace) fn mark_manual_terminal_split(
        &mut self,
        parent: oxideterm_workspace::PaneId,
        child: TerminalSessionId,
        cx: &App,
    ) {
        if !manual_ui_request() {
            return;
        }
        // Only inherit a stored display label. An unknown parent's live title may contain shell output.
        let label = self
            .tab_host
            .read(cx)
            .terminal_session_id_for_pane(parent)
            .and_then(|id| self.public_mcp.terminal_creators.get(&id))
            .map(|(_, label)| label.clone())
            .unwrap_or_default();
        self.public_mcp
            .terminal_creators
            .insert(child, (None, label));
    }

    fn record_terminal_creator(
        &mut self,
        id: TerminalSessionId,
        creator: Option<ClientRef>,
        cx: &App,
    ) {
        let host = self.tab_host.read(cx);
        let Some(tab) = host
            .terminal_location(id)
            .and_then(|loc| host.tab_by_id(loc.tab_id))
        else {
            return;
        };
        // This is the name selected by the product at launch, never the running
        // terminal's OSC title, current directory, shell arguments or endpoint URI.
        let title = safe_name(&tab.title);
        self.public_mcp
            .terminal_creators
            .insert(id, (creator, title));
    }

    pub(in crate::workspace) fn remember_manual_terminal_rename(
        &mut self,
        tab: oxideterm_workspace::TabId,
        title: &str,
        cx: &App,
    ) {
        let mut ids = Vec::new();
        if let Some(root) = self
            .tab_host
            .read(cx)
            .tab_by_id(tab)
            .and_then(|t| t.root_pane.as_ref())
        {
            root.collect_session_ids(&mut ids);
        }
        for id in ids {
            if let Some((_, label)) = self.public_mcp.terminal_creators.get_mut(&id) {
                *label = safe_name(title);
            }
        }
    }

    fn visible_mcp_terminals(&self, cx: &App) -> Vec<VisibleTerminal> {
        let host = self.tab_host.read(cx);
        let mut rows = Vec::new();
        let (mut main_tab, mut detached_windows) = (0, 0);
        for tab in host.tabs() {
            let (window, tab_index) = if host.detached_window_handle(tab.id).is_some() {
                detached_windows += 1;
                (1 + detached_windows, 1)
            } else {
                if host.is_outside_main_window(tab.id) {
                    continue;
                }
                main_tab += 1;
                (1, main_tab)
            };
            let Some(root) = &tab.root_pane else {
                continue;
            };
            let mut panes = Vec::new();
            root.collect_pane_ids(&mut panes);
            for (index, pane_id) in panes.into_iter().enumerate() {
                let Some(session_id) = root.session_id_for_pane(pane_id) else {
                    continue;
                };
                let Some((creator, label)) = self.public_mcp.terminal_creators.get(&session_id)
                else {
                    continue;
                };
                let Some(pane) = host
                    .terminal_location(session_id)
                    .filter(|l| l.tab_id == tab.id && l.pane_id == pane_id)
                    .and_then(|l| host.panes().get(&l.pane_id))
                else {
                    continue;
                };
                let pane = pane.read(cx);
                let kind = if host
                    .local_sessions
                    .get(&session_id)
                    .is_some_and(|local| local.discovery.is_some())
                {
                    "discovery_terminal"
                } else {
                    transport(pane.session_kind())
                };
                rows.push(VisibleTerminal {
                    session_id,
                    session: pane.shared_session(),
                    creator: creator.clone(),
                    title: if label.is_empty() {
                        kind.to_owned()
                    } else {
                        label.clone()
                    },
                    transport: kind,
                    window,
                    tab: tab_index,
                    pane: index + 1,
                });
            }
        }
        rows
    }

    pub(super) fn public_mcp_visible_terminal_label(
        &self,
        client: &ClientRef,
        target: &str,
        cx: &App,
    ) -> Option<String> {
        let target_ref = target.split_whitespace().next()?;
        let id = target_ref.parse::<TerminalRef>().ok()?;
        let record = self.public_mcp.observable_terminal(client, &id)?;
        let row = self
            .visible_mcp_terminals(cx)
            .into_iter()
            .find(|r| r.session_id == record.session_id)?;
        Some(
            format!(
                "{} · {} {} / {} {} / {} {} {}",
                row.title,
                self.i18n.t("menu.window"),
                row.window,
                self.i18n.t("sftp.presentation.tab"),
                row.tab,
                self.i18n.t("ai.reference.pane"),
                row.pane,
                target.strip_prefix(target_ref)?.trim()
            )
            .trim_end()
            .to_string(),
        )
    }

    pub(super) fn handle_public_mcp_terminal_browse(&mut self, request: DomainRequest, cx: &App) {
        let PublicToolCall::BrowseTerminals(args) = &request.call else {
            return;
        };
        let rows = self.visible_mcp_terminals(cx);
        match self
            .public_mcp
            .browse_visible_terminals(&request.client_ref, args, rows)
        {
            Ok(result) => finish_serialized(request, result),
            Err(reason) => request.finish(ToolEnvelope::failed(reason)),
        }
    }

    pub(super) fn handle_public_mcp_terminal_release(&self, request: DomainRequest) {
        let PublicToolCall::ReleaseTerminal(args) = &request.call else {
            return;
        };
        match self
            .public_mcp
            .release_borrowed_terminal(&request.client_ref, &args.terminal_ref)
        {
            Ok(()) => finish_serialized(request, json!({"released": true})),
            Err(reason) => request.finish(ToolEnvelope::failed(reason)),
        }
    }

    pub(super) fn release_public_mcp_borrowed_terminals(&self, client: &ClientRef) {
        for id in self.public_mcp.client_terminals(client) {
            let _ = self.public_mcp.release_borrowed_terminal(client, &id);
        }
    }

    pub(in crate::workspace) fn revoke_borrowed_session_handles(&self, session: TerminalSessionId) {
        for (id, client) in self.public_mcp.terminals_for_session(session) {
            let _ = self.public_mcp.release_borrowed_terminal(&client, &id);
        }
    }

    pub(in crate::workspace) fn register_public_mcp_discovery_terminal(
        &mut self,
        client: &ClientRef,
        id: TerminalSessionId,
        title: String,
        cx: &mut Context<Self>,
    ) -> Result<TerminalRef, String> {
        if self
            .public_mcp
            .terminal_creators
            .get(&id)
            .and_then(|(owner, _)| owner.as_ref())
            != Some(client)
        {
            return Err("The new terminal does not belong to this open request".into());
        }
        let pane = self
            .terminal_pane_for_session(id, cx)
            .ok_or("The new terminal is no longer available")?;
        let transport = if pane.read(cx).session_kind() == TerminalSessionKind::LocalPty {
            "discovery_terminal"
        } else {
            "ssh"
        };
        let terminal_ref = TerminalRef::new();
        self.public_mcp.register_terminal(
            terminal_ref.clone(),
            PublicMcpTerminalRecord {
                backend_lifetime: pane.read(cx).shared_session().lock().backend_lifetime(),
                client_ref: client.clone(),
                session_id: id,
                transport,
                title,
                node_ref: None,
                borrowed_backend: None,
                discovered: true,
                input_state: None,
            },
        );
        Ok(terminal_ref)
    }

    pub(super) fn public_mcp_observed_terminal_pane(
        &self,
        client: &ClientRef,
        id: &TerminalRef,
        cx: &App,
    ) -> Result<(PublicMcpTerminalRecord, gpui::Entity<TerminalPane>), String> {
        let record = self
            .public_mcp
            .observable_terminal(client, id)
            .ok_or("The terminal handle is unavailable")?;
        let pane = self
            .terminal_pane_for_session(record.session_id, cx)
            .ok_or("The terminal session is no longer live")?;
        if record.borrowed_backend.is_none() && record.backend_lifetime.is_cancelled() {
            let live = pane.read(cx).shared_session().lock().backend_lifetime();
            let record = self
                .public_mcp
                .bind_replacement_backend(id, live)
                .ok_or("The terminal handle is unavailable")?;
            return Ok((record, pane));
        }
        if record.borrowed_backend.as_ref().is_some_and(|old| {
            record.backend_lifetime.is_cancelled()
                || !old.ptr_eq(&Arc::downgrade(&pane.read(cx).shared_session()))
        }) {
            let _ = self.public_mcp.release_borrowed_terminal(client, id);
            return Err("The borrowed terminal backend has been replaced".into());
        }
        Ok((record, pane))
    }

    pub(super) fn public_mcp_terminal_input_check(
        &self,
        client: &ClientRef,
        id: &TerminalRef,
        token: Option<&TerminalInputState>,
        action: Option<TerminalControlAction>,
        cx: &App,
    ) -> Result<bool, String> {
        let (record, pane) = self.public_mcp_observed_terminal_pane(client, id, cx)?;
        if record.borrowed_backend.is_none() {
            return Ok(record.discovered);
        }
        let policy = self
            .public_mcp
            .state
            .clients
            .get(client)
            .ok_or("The client is unavailable")?;
        if !pane.read(cx).session_kind().supports_observed_input()
            || !policy.enabled
            || !policy.include_user_terminals
            || ![ToolGroup::TerminalInput, ToolGroup::TerminalObserve]
                .iter()
                .all(|g| policy.tool_groups.contains(g))
            || action.is_some_and(|a| !matches!(a, TerminalControlAction::Interrupt))
        {
            return Err("This action is unavailable for the borrowed terminal".into());
        }
        let current = pane.read(cx).public_mcp_input_stamp();
        if !record
            .input_state
            .as_ref()
            .is_some_and(|(expected, stamp)| {
                token == Some(expected) && current.as_ref() == Some(stamp)
            })
        {
            return Err("Read the live terminal viewport again before sending input".into());
        }
        Ok(true)
    }
}

fn manual_ui_request() -> bool {
    use oxideterm_audit::AuditSource;
    oxideterm_audit::AuditContext::current_request().is_none_or(|context| {
        matches!(
            context.source,
            AuditSource::User | AuditSource::CommandBar | AuditSource::QuickCommand
        )
    })
}

fn safe_name(title: &str) -> String {
    let title = title.trim();
    if title.contains("://") || title.chars().any(char::is_control) {
        return String::new();
    }
    oxideterm_audit::redact(title).chars().take(128).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::{
        WorkspaceWindowShell, session_manager::tests::isolated_workspace_fixture,
    };
    use gpui::AppContext;
    use oxideterm_public_mcp::{ClientApprovalMode, calls::BrowseTerminalsArgs};
    use oxideterm_terminal::{LocalPtyConfig, ShellInfo};

    #[gpui::test]
    fn public_mcp_queued_ssh_opens_expose_only_the_manual_session(cx: &mut gpui::TestAppContext) {
        use crate::workspace::{TerminalLaunchOrigin, runtime_entity::PendingSshTerminalOpen};
        use oxideterm_ssh::{ConnectionConsumer, ConnectionState, ProxyCommandConfig, SshConfig};
        let Some(_dir) = isolated_workspace_fixture(cx, "OXIDETERM_MCP_SSH_CREATOR") else {
            return;
        };
        cx.executor().allow_parking();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let ws = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(ws, window, cx)
        });
        let ws = shell.read_with(cx, |shell, _| shell.session_entity());
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                let config = SshConfig {
                    host: "provenance.invalid".into(),
                    proxy_command: Some(ProxyCommandConfig::Unavailable),
                    ..Default::default()
                };
                let node = ws.materialize_ssh_root_node(config.clone(), "SSH".into(), None);
                let handle = ws
                    .ssh_registry
                    .acquire(config, ConnectionConsumer::NodeRouter(node.0.clone()));
                handle.set_physical(Arc::new(()));
                ws.ssh_registry
                    .mark_state(handle.connection_id(), ConnectionState::Active);
                ws.node_router
                    .bind_connection(&node, handle.connection_id())
                    .unwrap();
                for (origin, title) in [
                    (TerminalLaunchOrigin::Other, "External SSH"),
                    (TerminalLaunchOrigin::Manual, "Manual SSH"),
                ] {
                    // Delivery runs outside the initiating plugin or UI request scope.
                    assert!(ws.open_ready_ssh_terminal_requests(
                        vec![PendingSshTerminalOpen {
                            origin,
                            node_id: node.clone(),
                            reconnect_session_id: None,
                            post_connect_command: None,
                            mark_used_connection_id: None,
                            save_after_open: None,
                            cleanup_node_id: None,
                            title: title.into(),
                            open_sftp_on_connect: false,
                        }],
                        window,
                        cx
                    ));
                }
                let names = ws
                    .visible_mcp_terminals(cx)
                    .into_iter()
                    .filter(|row| row.transport == "ssh")
                    .map(|row| row.title)
                    .collect::<Vec<_>>();
                assert_eq!(names, ["Manual SSH"]);
            })
        });
    }

    #[gpui::test]
    fn public_mcp_borrowed_same_name_windows_reject_input_after_local_typing(
        cx: &mut gpui::TestAppContext,
    ) {
        let Some(_dir) = isolated_workspace_fixture(cx, "OXIDETERM_MCP_BORROWED_WINDOWS") else {
            return;
        };
        let mut settings = oxideterm_settings::SettingsStore::load_from_path(
            oxideterm_settings::default_settings_path(),
        )
        .unwrap();
        settings.settings_mut().ssh_config.auto_load_hosts = false;
        settings.settings_mut().onboarding_completed = true;
        settings.save().unwrap();
        cx.executor().allow_parking();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let ws = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(ws, window, cx)
        });
        let ws = shell.read_with(cx, |shell, _| shell.session_entity());
        let browse = |ws: &mut WorkspaceApp, client: &_, cx: &App| {
            let rows = ws.visible_mcp_terminals(cx);
            ws.public_mcp
                .browse_visible_terminals(
                    client,
                    &BrowseTerminalsArgs {
                        query: None,
                        cursor: None,
                        limit: None,
                    },
                    rows,
                )
                .unwrap()
        };
        let (client, manual) = cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                let client = ws
                    .public_mcp
                    .state
                    .clients
                    .register(
                        "fixture",
                        ClientApprovalMode::Standard,
                        true,
                        [ToolGroup::TerminalObserve, ToolGroup::TerminalInput],
                    )
                    .unwrap()
                    .projection
                    .client_ref;
                #[cfg(unix)]
                let shell = ShellInfo::new("fixture", "Fixture", "/bin/sh");
                #[cfg(windows)]
                let shell = ShellInfo::new("fixture", "Fixture", "cmd.exe")
                    .with_args(vec!["/D".into(), "/Q".into()]);
                let config = LocalPtyConfig {
                    shell: Some(shell),
                    load_profile: false,
                    ..Default::default()
                };
                let before_cli = browse(ws, &client, cx);
                let audit =
                    oxideterm_audit::AuditService::start(_dir.join("cli-audit.db")).unwrap();
                let mut parent = oxideterm_audit::AuditContext::new(
                    audit.client(),
                    oxideterm_audit::AuditSource::Cli,
                );
                parent.parent_id = Some("handoff".into());
                for context in [None, Some(&parent)] {
                    let launch = oxideterm_ssh_launch::LocalTerminalLaunch::resolve(
                        Some(_dir.clone()),
                        Default::default(),
                    )
                    .unwrap();
                    oxideterm_audit::AuditContext::with_sync_request(context, || {
                        ws.open_native_connection_launch(
                            oxideterm_ssh_launch::NativeConnectionLaunch::Local(launch),
                            window,
                            cx,
                        )
                        .unwrap();
                    });
                    assert_eq!(browse(ws, &client, cx), before_cli);
                }
                let mut manual = Vec::new();
                for _ in 0..2 {
                    ws.create_local_terminal_tab_with_config(
                        config.clone(),
                        "Twin".into(),
                        window,
                        cx,
                    )
                    .unwrap();
                    manual.push((
                        ws.active_tab_id(cx).unwrap(),
                        ws.active_pane_id(cx).unwrap(),
                    ));
                }
                // A raw launch with the same display name has no manual provenance.
                ws.create_local_terminal_tab_with_owned_session(config, "Twin".into(), window, cx)
                    .unwrap();
                ws.detach_tab_to_window(manual[1].0, None, window, cx);
                (client, manual)
            })
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                let previous_active = ws.active_tab_id(cx);
                let rows = ws.visible_mcp_terminals(cx);
                let page = ws
                    .public_mcp
                    .browse_visible_terminals(
                        &client,
                        &BrowseTerminalsArgs {
                            query: Some("Twin".into()),
                            cursor: None,
                            limit: None,
                        },
                        rows,
                    )
                    .unwrap();
                let twins = page["terminals"].as_array().unwrap();
                assert_eq!(
                    twins
                        .iter()
                        .map(|r| (r["name"].as_str(), r["window"].as_u64(), r["pane"].as_u64()))
                        .collect::<Vec<_>>(),
                    [
                        (Some("Twin"), Some(1), Some(1)),
                        (Some("Twin"), Some(2), Some(1))
                    ]
                );
                for (row, (_, pane_id)) in twins.iter().zip(manual) {
                    let id: TerminalRef = row["terminal_ref"].as_str().unwrap().parse().unwrap();
                    let (_, pane) = ws
                        .public_mcp_observed_terminal_pane(&client, &id, cx)
                        .unwrap();
                    assert_eq!(pane, ws.tab_host.read(cx).panes()[&pane_id]);
                    let (_, _, stamp) = pane.read(cx).public_mcp_live_screen();
                    let token = ws
                        .public_mcp
                        .terminal_input_observation(&client, &id, stamp.unwrap())
                        .unwrap();
                    assert_eq!(
                        ws.public_mcp_terminal_input_check(&client, &id, Some(&token), None, cx),
                        Ok(true)
                    );
                    pane.read(cx)
                        .shared_session()
                        .lock()
                        .write_input(b"x")
                        .unwrap();
                    assert_eq!(
                        ws.public_mcp_terminal_input_check(&client, &id, Some(&token), None, cx),
                        Err("Read the live terminal viewport again before sending input".into())
                    );
                }
                assert_eq!(ws.active_tab_id(cx), previous_active);

                let parent = ws.active_pane_id(cx).unwrap();
                let parent_session = ws
                    .tab_host
                    .read(cx)
                    .terminal_session_id_for_pane(parent)
                    .unwrap();
                ws.mark_public_mcp_terminal_created(parent_session, &client, cx);
                ws.split_active_pane(oxideterm_workspace::SplitDirection::Horizontal, window, cx);
                let child = ws.active_pane_id(cx).unwrap();
                assert_ne!(child, parent);
                let rows = ws.visible_mcp_terminals(cx);
                let page = ws
                    .public_mcp
                    .browse_visible_terminals(
                        &client,
                        &BrowseTerminalsArgs {
                            query: Some("Twin".into()),
                            limit: None,
                            cursor: None,
                        },
                        rows,
                    )
                    .unwrap();
                let tab = page["terminals"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|r| r["window"] == 1 && r["pane"] == 2)
                    .expect("manual split is borrowable");
                let child_ref = tab["terminal_ref"].as_str().unwrap().parse().unwrap();
                let (_, child_pane) = ws
                    .public_mcp_observed_terminal_pane(&client, &child_ref, cx)
                    .unwrap();
                assert_eq!(child_pane, ws.tab_host.read(cx).panes()[&child]);
                assert_eq!(tab["origin"], "user");

                ws.create_container_terminal_tab_for_connection(
                    oxideterm_docker::ContainerConnectionConfig {
                        engine: oxideterm_docker::EngineTarget::DockerSocket {
                            socket_path: _dir.join("fixture.sock").display().to_string(),
                        },
                        container_id: "fixture".into(),
                        label: "Container".into(),
                        namespace: None,
                        pod_container: None,
                        user: None,
                        working_dir: None,
                        launch: oxideterm_docker::ContainerLaunchMode::Shell { shell: None },
                    },
                    Default::default(),
                    "Container".into(),
                    None,
                    window,
                    cx,
                )
                .unwrap();
                let page = browse(ws, &client, cx);
                let row = page["terminals"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|r| r["name"] == "Container")
                    .unwrap();
                let id: TerminalRef = serde_json::from_value(row["terminal_ref"].clone()).unwrap();
                let (record, pane) = ws
                    .public_mcp_observed_terminal_pane(&client, &id, cx)
                    .unwrap();
                let pane = pane.read(cx);
                let state = oxideterm_public_mcp_host::terminal_projection(
                    &record,
                    &id,
                    (80, 24),
                    false,
                    pane.session_kind(),
                    None,
                    pane.shared_session(),
                    &ws.public_mcp
                        .state
                        .clients
                        .get(&client)
                        .unwrap()
                        .tool_groups,
                );
                assert_eq!(state["capabilities"]["input"], false);
                assert_eq!(state["capabilities"]["interrupt"], false);
                assert_eq!(
                    ws.public_mcp_terminal_input_check(&client, &id, None, None, cx),
                    Err("This action is unavailable for the borrowed terminal".into())
                );
            })
        });
    }
}
