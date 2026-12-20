use super::*;
use crate::workspace::{
    WorkspaceWindowShell, session_manager::tests::isolated_workspace_fixture,
    window_registry::WindowRole, window_shell::observe_window_close,
};
use gpui::{AppContext, TestAppContext};
use oxideterm_public_mcp::{ApprovalStatus, ClientApprovalMode, RegisteredClient, ToolGroup};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::TcpStream,
    time::Instant,
};
use zeroize::Zeroizing;

fn wait_for(
    cx: &mut TestAppContext,
    description: &str,
    mut ready: impl FnMut(&mut TestAppContext) -> bool,
) {
    eprintln!("MCP discovery: {description}");
    let deadline = Instant::now() + Duration::from_secs(10);
    let executor = cx.executor();
    loop {
        // A live provider and PTY can keep scheduling work. Check the deadline
        // between dispatches rather than requiring the entire app to go idle.
        let dispatched = executor.tick();
        assert!(Instant::now() < deadline, "timed out: {description}");
        if ready(cx) {
            return;
        }
        if !dispatched {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

fn install_inventory() {
    use std::fs;
    let path = oxideterm_settings::default_settings_path();
    let plugin = "org.example.inventory";
    let dir = oxideterm_plugin_registry::native_plugins_dir(&path).join(plugin);
    fs::create_dir_all(&dir).unwrap();
    let (provider_entry, terminal_entry) = if cfg!(windows) {
        ("provider.cmd", "terminal.exe")
    } else {
        ("provider", "terminal")
    };
    fs::write(dir.join("plugin.json"), json!({
        "id":plugin,"name":"Inventory","version":"1.0.0","engines":{"oxideterm":">=2.2.4"},
        "runtime":{"kind":"process","entry":provider_entry},
        "permissions":{"capabilities":["ui.write"]},
        "contributes":{"discoveryProviders":[{"id":"hosts","title":"Hosts","icon":"server","protocolVersion":1,
            "launchKinds":["ssh","terminal"],"terminalEntry":terminal_entry,"form":{}}]}
    }).to_string()).unwrap();
    fs::write(dir.join("list.json"), json!({"targets":[{"id":"shell","label":"Provider ssh://user:fixture@host"},{"id":"ssh","label":"SSH form"}]}).to_string()).unwrap();
    fs::write(dir.join("shell.json"), json!({"kind":"ready","owner":"provider","launch":{"kind":"terminal","args":if cfg!(windows) {vec!["/D", "/Q"]} else {vec![]}}}).to_string()).unwrap();
    fs::write(dir.join("ssh.json"), json!({"kind":"ready","owner":"host","launch":{"kind":"ssh","endpoint":{"host":"fixture.invalid","port":22}}}).to_string()).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let provider = r#"#!/bin/sh
while IFS= read -r frame; do
  id=$(printf '%s\n' "$frame" | sed -n 's/.*"requestId":"\([^"]*\)".*/\1/p')
  case "$frame" in
    *'"command":"discovery.list"'*) value=$(cat list.json) ;;
    *'"command":"discovery.prepareOpen"'*'"targetId":"shell"'*|*'"targetId":"shell"'*'"command":"discovery.prepareOpen"'*)
        value=$(cat shell.json) ;;
    *'"command":"discovery.prepareOpen"'*) value=$(cat ssh.json) ;;
    *) value='{}' ;;
  esac
  printf '{"protocolVersion":1,"requestId":"%s","payload":{"requestId":"%s","result":{"status":"ok","value":%s}}}\n' "$id" "$id" "$value"
done
"#;
        for (name, body) in [
            ("provider", provider),
            ("terminal", "#!/bin/sh\nexec cat\n"),
        ] {
            let entry = dir.join(name);
            fs::write(&entry, body).unwrap();
            fs::set_permissions(&entry, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    #[cfg(windows)]
    {
        fs::copy(
            std::path::Path::new(&std::env::var_os("SystemRoot").unwrap()).join("System32/cmd.exe"),
            dir.join(terminal_entry),
        )
        .unwrap();
        fs::write(dir.join(provider_entry), "@echo off\r\npowershell.exe -NoProfile -NonInteractive -File \"%~dp0provider.ps1\"\r\n").unwrap();
        fs::write(dir.join("provider.ps1"), r#"
while ($null -ne ($line = [Console]::ReadLine())) {
    $id = ($line | ConvertFrom-Json).requestId
    $value = if ($line.Contains('"command":"discovery.list"')) { Get-Content -Raw "$PSScriptRoot/list.json" }
        elseif ($line.Contains('"command":"discovery.prepareOpen"')) {
            if ($line.Contains('"targetId":"shell"')) { Get-Content -Raw "$PSScriptRoot/shell.json" } else { Get-Content -Raw "$PSScriptRoot/ssh.json" }
        } else { '{}' }
    [Console]::WriteLine(('{{"protocolVersion":1,"requestId":"{0}","payload":{{"requestId":"{0}","result":{{"status":"ok","value":{1}}}}}}}' -f $id,$value))
}
"#).unwrap();
    }
    oxideterm_plugin_registry::NativePluginRegistry::discover(&path)
        .set_plugin_enabled(plugin, true)
        .unwrap();
    let mut settings = oxideterm_settings::SettingsStore::load_from_path(path).unwrap();
    settings.settings_mut().onboarding_completed = true;
    settings.settings_mut().ssh_config.auto_load_hosts = false;
    settings.save().unwrap();
    settings
        .replace_discovery_sources(vec![oxideterm_discovery::DiscoverySource {
            id: "inventory".into(),
            name: "Fleet".into(),
            plugin_id: Some(plugin.into()),
            provider_id: "hosts".into(),
            ..Default::default()
        }])
        .unwrap();
}

#[gpui::test]
fn public_mcp_closing_discovery_window_releases_only_its_ssh_form(cx: &mut TestAppContext) {
    let Some(_dir) = isolated_workspace_fixture(cx, "OXIDETERM_MCP_DISCOVERY_WINDOW") else {
        return;
    };
    eprintln!("MCP discovery: initializing isolated inventory and workspace");
    install_inventory();
    cx.executor().allow_parking();
    let origin = cx.add_window(|window, cx| {
        let ws = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
        WorkspaceWindowShell::new(ws, window, cx)
    });
    let ws = origin
        .read_with(cx, |shell, _| shell.session_entity())
        .unwrap();
    let (state, server, discovery) = ws.update(cx, |ws, cx| {
        ws.bootstrap_native_plugin_runtime(cx);
        let state = ws.public_mcp.state.clone();
        let server = oxideterm_public_mcp::start_http_server(
            ws.forwarding_runtime.handle(),
            state.clone(),
            0,
        )
        .unwrap();
        // Public MCP starts lazily when zero clients are registered, so pair the
        // ephemeral test server with the workspace delivery pump explicitly.
        ws.start_public_mcp_delivery_pump(cx);
        (state, server, ws.discovery.clone())
    });
    wait_for(cx, "discovery provider activation", |cx| {
        ws.read_with(cx, |ws, cx| {
            ws.plugin_entity
                .read(cx)
                .discovery_process("org.example.inventory", "hosts")
                .is_some()
        })
    });
    ws.update(cx, |ws, cx| ws.reconcile_discovery_sources(cx));
    discovery.request_directory("inventory", true);
    wait_for(cx, "fixture inventory", |_| {
        discovery
            .snapshot("inventory")
            .is_some_and(|s| s.targets.len() == 2)
    });
    let register = |label| {
        state
            .clients
            .register(
                label,
                ClientApprovalMode::Unattended,
                false,
                [
                    ToolGroup::Basic,
                    ToolGroup::ConnectionDirectory,
                    ToolGroup::TerminalSession,
                    ToolGroup::NodeSession,
                    ToolGroup::TerminalObserve,
                ],
            )
            .unwrap()
    };
    let owner = register("owner");
    let foreign = register("foreign");
    let call = |cx: &mut TestAppContext,
                client: &RegisteredClient,
                name: &str,
                args: Value,
                approve: bool| {
        let port = server.port();
        let body = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}}).to_string();
        let request = Zeroizing::new(format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nMCP-Protocol-Version: 2025-06-18\r\nAuthorization: Bearer {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            client.credential.expose(),
            body.len()
        ));
        let response = std::thread::spawn(move || {
            let mut socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
            socket
                .set_write_timeout(Some(Duration::from_secs(12)))
                .unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(12)))
                .unwrap();
            socket.write_all(request.as_bytes()).unwrap();
            let mut response = String::new();
            socket.read_to_string(&mut response).unwrap();
            let body = response.split_once("\r\n\r\n").unwrap().1;
            serde_json::from_str::<Value>(body).unwrap()["result"]["structuredContent"].clone()
        });
        let mut approved = false;
        wait_for(cx, name, |_| {
            for pending in state
                .approvals
                .list()
                .into_iter()
                .filter(|p| p.status == ApprovalStatus::Pending)
            {
                assert!(
                    approve && !approved,
                    "unexpected pending approval for {name}"
                );
                assert_eq!(pending.client_ref, client.projection.client_ref);
                state
                    .approvals
                    .set_status(&pending.approval_ref, ApprovalStatus::Approved)
                    .unwrap();
                approved = true;
            }
            response.is_finished()
        });
        assert_eq!(approved, approve);
        response.join().unwrap()
    };
    let page = call(
        cx,
        &owner,
        "connections_browse",
        json!({"origin":"discovered"}),
        false,
    );
    let targets = page["data"]["discovered_targets"].as_array().unwrap();
    let target = |label| {
        targets
            .iter()
            .find(|t| t["name"].as_str() == Some(label))
            .unwrap()["target_ref"]
            .clone()
    };
    let open = |target| json!({"source":{"kind":"discovery","target_ref":target}});
    let ssh = target("SSH form");
    assert_eq!(
        call(
            cx,
            &owner,
            "terminals_open",
            open(json!("discovery_target_invalid")),
            false
        )["error_code"],
        "invalid_arguments"
    );
    assert_eq!(
        call(cx, &foreign, "terminals_open", open(ssh.clone()), false)["outcome"],
        "failed"
    );
    let operation = |cx: &mut TestAppContext, id: &Value| {
        call(
            cx,
            &owner,
            "mcp_operation",
            json!({"operation_ref":id}),
            false,
        )["data"]
            .clone()
    };
    let pty = call(
        cx,
        &owner,
        "terminals_open",
        open(target("Provider [URI]")),
        true,
    )["data"]["operation_ref"]
        .clone();
    let deadline = Instant::now() + Duration::from_secs(10);
    let kept = loop {
        let result = operation(cx, &pty);
        if result["stage"] == "completed" {
            break result["terminal_ref"].clone();
        }
        assert!(
            result["stage"] == "preparing" && Instant::now() < deadline,
            "{result}"
        );
    };
    let terminal = |cx: &mut TestAppContext| {
        call(
            cx,
            &owner,
            "terminals_state",
            json!({"terminal_ref":kept}),
            false,
        )["data"]["terminal"]
            .clone()
    };
    assert_eq!(terminal(cx)["title"], "Fleet · Provider [URI]");
    let pending =
        call(cx, &owner, "terminals_open", open(ssh.clone()), true)["data"]["operation_ref"]
            .clone();
    wait_for(cx, "discovery SSH form", |cx| {
        ws.read_with(cx, |ws, cx| {
            ws.connection_form_state(cx)
                .form
                .as_ref()
                .is_some_and(|f| f.discovery_origin.is_some())
        })
    });
    eprintln!("MCP discovery: attaching pending session and independent challenge");
    let (undelivered, mut answer) = origin
        .update(cx, |_, window, cx| {
            ws.update(cx, |ws, cx| {
                let instance = &ws
                    .connection_form_state(cx)
                    .form
                    .as_ref()
                    .unwrap()
                    .discovery_origin
                    .as_ref()
                    .unwrap()
                    .instance_id;
                let op = ws.public_mcp.discovery_open_for_instance(instance).unwrap();
                let (session, backend) = ws
                    .create_local_terminal_tab_with_owned_session(
                        Default::default(),
                        "pending".into(),
                        window,
                        cx,
                    )
                    .unwrap();
                op.set_session(session, &backend);
                let (response, answer) = tokio::sync::oneshot::channel();
                ws.connections.flow.update(cx, |flow, cx| {
                    assert!(flow.open_keyboard_interactive_challenge(
                        oxideterm_ssh::KeyboardInteractivePromptRequest {
                            flow_id: "independent".into(),
                            name: "other session".into(),
                            instructions: String::new(),
                            prompts: vec![oxideterm_ssh::KeyboardInteractivePrompt {
                                prompt: "Code".into(),
                                echo: false
                            }],
                            chained: false
                        },
                        response,
                        cx
                    ));
                });
                (session, answer)
            })
        })
        .unwrap();
    eprintln!("MCP discovery: opening survivor");
    // Keep the workspace and its delivery route alive without mounting the
    // origin's focused TerminalPane in two host windows at once.
    let survivor = cx.add_window(|_, _| gpui::Empty);
    let _survivor_close = survivor
        .update(cx, |_, window, cx| {
            let session = ws.clone();
            let registration = session.update(cx, |ws, cx| {
                let registration = ws.reserve_workspace_window(WindowRole::Main);
                assert!(ws.commit_workspace_window(registration, window.window_handle(), cx));
                registration
            });
            observe_window_close(window, cx, move |id, cx| {
                session.update(cx, |ws, cx| {
                    ws.release_workspace_window(registration, id, cx);
                });
            })
        })
        .unwrap();
    eprintln!("MCP discovery: closing origin");
    origin
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    wait_for(cx, "origin window cleanup", |cx| {
        ws.read_with(cx, |ws, cx| {
            ws.terminal_pane_for_session(undelivered, cx).is_none()
                && ws.connection_form_state(cx).form.is_none()
        })
    });
    assert_eq!(operation(cx, &pending)["stage"], "cancelled");
    assert_eq!(terminal(cx)["lifecycle"], "running");
    ws.update(cx, |ws, cx| {
        assert_eq!(
            ws.window_registry.handle_for_role(WindowRole::Main),
            Some(survivor.into())
        );
        assert!(ws.terminal_pane_for_session(undelivered, cx).is_none());
        assert!(ws.connection_form_state(cx).form.is_none());
        ws.connections.flow.update(cx, |flow, cx| {
            assert_eq!(
                flow.keyboard_interactive_challenge()
                    .unwrap()
                    .request
                    .flow_id,
                "independent"
            );
            flow.paste_keyboard_interactive_response("answer", cx);
            flow.submit_keyboard_interactive_challenge(cx);
        });
    });
    assert_eq!(answer.try_recv().unwrap().unwrap().as_slice(), ["answer"]);
    eprintln!("MCP discovery: withdrawing the source");
    ws.update(cx, |ws, cx| {
        ws.settings_store.replace_discovery_sources(vec![]).unwrap();
        ws.reconcile_discovery_sources(cx);
    });
    assert_eq!(
        call(cx, &owner, "terminals_open", open(ssh), false)["outcome"],
        "failed"
    );
    eprintln!("MCP discovery: shutting down the fixture");
}
