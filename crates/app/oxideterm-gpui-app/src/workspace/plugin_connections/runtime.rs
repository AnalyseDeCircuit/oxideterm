use super::*;
use oxideterm_gpui_plugins::plugin_connections::ConnectionLaunch;

impl WorkspaceApp {
    pub(in crate::workspace) fn open_plugin_connection(
        &mut self,
        id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(profile) = self
            .connection_store
            .plugin_profiles()
            .iter()
            .find(|p| p.id == id)
            .cloned()
        else {
            return;
        };
        let definition = self
            .plugin_connection_types(cx)
            .into_iter()
            .find(|(plugin, definition)| {
                plugin == &profile.plugin_id && definition.id == profile.type_id
            })
            .map(|(_, definition)| definition);
        let instance = uuid::Uuid::new_v4().to_string();
        let tab = self.alloc_tab_id(cx);
        self.insert_tab(
            Tab {
                id: tab,
                kind: TabKind::Plugin {
                    plugin_id: profile.plugin_id.clone(),
                    tab_id: instance.clone(),
                },
                title: profile.name.clone(),
                title_source: TabTitleSource::Static,
                root_pane: None,
                active_pane_id: None,
            },
            cx,
        );
        self.plugin_entity.update(cx, |plugins, _| {
            plugins
                .connections
                .insert_session(instance, profile, definition, tab)
        });
        self.set_main_window_active_tab(Some(tab), cx);
        self.active_surface = ActiveSurface::Terminal;
        self.needs_active_pane_focus = false;
        self.bootstrap_native_plugin_runtime(cx);
        self.start_pending_plugin_connections(cx);
        cx.notify();
    }

    pub(in crate::workspace) fn start_pending_plugin_connections(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let pending = self.plugin_entity.read(cx).connections.pending();
        for instance in pending {
            let Some(open) = self.plugin_entity.update(cx, |plugins, _| {
                plugins.prepare_connection_open(instance, &self.connection_store)
            }) else {
                continue;
            };
            let resolver = self.native_plugin_host_api_resolver(cx);
            self.plugin_entity.update(cx, |plugins, _| {
                plugins.open_prepared_connection(open, resolver)
            });
        }
    }

    pub(in crate::workspace) fn disconnect_plugin_connection(
        &mut self,
        instance: &str,
        cx: &mut Context<Self>,
    ) {
        let plugin = self
            .plugin_entity
            .update(cx, |plugins, _| plugins.disconnect_connection(instance));
        self.invalidate_tab_affinities(cx);
        if let Some(plugin) = plugin {
            self.close_plugin_connection_resource(&plugin, instance, cx);
        }
        cx.notify();
    }

    fn close_plugin_connection_resource(
        &mut self,
        plugin: &str,
        instance: &str,
        cx: &mut Context<Self>,
    ) {
        let resolver = self.native_plugin_host_api_resolver(cx);
        self.plugin_entity.read(cx).start_connection_close(
            plugin.into(),
            instance.into(),
            resolver,
        );
    }

    pub(in crate::workspace) fn close_plugin_connection_tab(
        &mut self,
        tab: TabId,
        cx: &mut Context<Self>,
    ) {
        let instances = self
            .plugin_entity
            .read(cx)
            .connections
            .sessions
            .iter()
            .filter(|(_, session)| session.tab == tab && session.terminal.is_none())
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for instance in instances {
            self.disconnect_plugin_connection(&instance, cx);
            self.plugin_entity.update(cx, |plugins, _| {
                plugins.connections.sessions.remove(&instance);
            });
        }
    }

    pub(in crate::workspace) fn close_plugin_connection_terminal(
        &mut self,
        terminal: &SharedTerminalSession,
        cx: &mut Context<Self>,
    ) {
        self.plugin_entity.update(cx, |plugins, _| {
            plugins.release_discovery_terminal(terminal)
        });
        let instance = self
            .plugin_entity
            .read(cx)
            .connections
            .instance_for_terminal(terminal)
            .map(str::to_owned);
        if let Some(instance) = instance {
            self.disconnect_plugin_connection(&instance, cx);
            self.plugin_entity.update(cx, |plugins, _| {
                plugins.connections.sessions.remove(&instance);
            });
        }
    }

    pub(in crate::workspace) fn apply_plugin_connection_opened(
        &mut self,
        plugin: &str,
        args: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(instance) = args.get("instanceId").and_then(|v| v.as_str()) else {
            return;
        };
        let Some((old_tab, profile_id, launch)) = self.plugin_entity.update(cx, |plugins, _| {
            plugins.connection_launch(plugin, instance, &args["value"])
        }) else {
            return;
        };
        let title = self
            .tab_by_id(old_tab, cx)
            .map(|tab| tab.title.clone())
            .unwrap_or_default();

        let workbench = matches!(launch, ConnectionLaunch::Workbench);
        let terminal = match launch {
            ConnectionLaunch::Local { path, arguments } => {
                let shell =
                    oxideterm_terminal::ShellInfo::new(plugin, &title, path).with_args(arguments);
                let config = LocalPtyConfig {
                    shell: Some(shell),
                    load_profile: false,
                    ..Default::default()
                };
                self.create_local_terminal_tab_with_owned_session(config, title, window, cx)
                    .ok()
                    .and_then(|(session_id, terminal)| {
                        let location = self.tab_host.read(cx).terminal_location(session_id)?;
                        Some((location.tab_id, terminal))
                    })
            }
            ConnectionLaunch::Ssh { node, command } if self.node_is_ready_for_terminal(&node) => {
                // The existing node owns SSH; this plugin receives only a terminal consumer.
                self.create_ssh_terminal_tab_for_existing_node(
                    &node,
                    Some(command),
                    title,
                    window,
                    cx,
                )
                .ok()
                .and_then(|session_id| {
                    let location = self.tab_host.read(cx).terminal_location(session_id)?;
                    let terminal = self
                        .terminal_pane_for_session(session_id, cx)?
                        .read(cx)
                        .shared_session();
                    Some((location.tab_id, terminal))
                })
            }
            _ => None,
        };
        // Attach the consumer before closing its placeholder tab.
        let connected = self.plugin_entity.update(cx, |plugins, _| {
            plugins
                .connections
                .finish_open(instance, terminal, workbench)
        });
        if connected && !workbench {
            self.invalidate_tab_affinities(cx);
            self.close_tab_by_id(old_tab, window, cx);
        }
        if !connected {
            self.close_plugin_connection_resource(plugin, instance, cx);
        }
        if connected {
            self.record_profile_usage(oxideterm_connections::UsageKind::Plugin, profile_id, cx);
        }
        cx.notify();
    }
}
