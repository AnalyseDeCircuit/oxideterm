use super::*;
use oxideterm_gpui_plugins::plugin_connections::{
    ConnectionLaunch, ParentNodeChange, PluginConnectionStateUpdate,
};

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

    pub(in crate::workspace) fn apply_plugin_connection_state_update(
        &mut self,
        plugin_id: &str,
        args: &serde_json::Value,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((instance_id, update)) = PluginConnectionStateUpdate::from_json(args) else {
            return false;
        };
        let Some(parent_change) = self.plugin_entity.update(cx, |plugins, _| {
            plugins
                .connections
                .update_state(plugin_id, &instance_id, update)
        }) else {
            return false;
        };
        if let ParentNodeChange::Changed(Some(parent_node_id)) = parent_change {
            // Plugin sessions hold an independent lease on their parent SSH node so
            // closing sibling terminal panes never tears down the jump transport.
            let lease = self
                .node_router
                .connection_id_for_node(&parent_node_id)
                .and_then(|connection_id| {
                    self.ssh_registry.lease_consumer(
                        &connection_id,
                        oxideterm_ssh::ConnectionConsumer::NodeRouter(format!(
                            "plugin:{plugin_id}:{instance_id}"
                        )),
                    )
                });
            self.plugin_entity.update(cx, |plugins, _| {
                plugins.connections.set_ssh_lease(&instance_id, lease);
            });
        }
        cx.notify();
        true
    }

    pub(in crate::workspace) fn reconnect_plugin_connection(
        &mut self,
        instance: &str,
        cx: &mut Context<Self>,
    ) {
        let open = self.plugin_entity.update(cx, |plugins, _| {
            plugins.prepare_connection_reconnect(instance, &self.connection_store)
        });
        if let Some(open) = open {
            let resolver = self.native_plugin_host_api_resolver(cx);
            self.plugin_entity.update(cx, |plugins, _| {
                plugins.open_prepared_connection(open, resolver);
            });
        } else {
            // If the plugin process was stopped or crashed, reactivating it will
            // drain the newly-marked "reconnecting" session via start_pending_plugin_connections.
            self.bootstrap_native_plugin_runtime(cx);
            self.start_pending_plugin_connections(cx);
        }
        cx.notify();
    }

    pub(in crate::workspace) fn focus_or_reopen_plugin_connection_tab(
        &mut self,
        instance: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((plugin_id, title, existing_tab, terminal)) = self
            .plugin_entity
            .read(cx)
            .connections
            .sessions
            .get(instance)
            .map(|session| {
                (
                    session.plugin_id.clone(),
                    session.title.clone(),
                    session.tab,
                    session.terminal.clone(),
                )
            })
        else {
            return;
        };
        if let Some(shared) = terminal {
            let pane_id = {
                let host = self.tab_host.read(cx);
                host.panes().iter().find_map(|(pane_id, pane)| {
                    Arc::ptr_eq(&pane.read(cx).shared_session(), &shared).then_some(*pane_id)
                })
            };
            if let Some(session_id) =
                pane_id.and_then(|pane_id| self.session_id_for_pane(pane_id, cx))
            {
                self.focus_terminal_session(session_id, window, cx);
                return;
            }
        }
        if let Some(tab_id) = existing_tab
            && self.tab_by_id(tab_id, cx).is_some()
        {
            self.set_active_tab(tab_id, window, cx);
            return;
        }
        let tab = self.alloc_tab_id(cx);
        self.insert_tab(
            Tab {
                id: tab,
                kind: TabKind::Plugin {
                    plugin_id,
                    tab_id: instance.to_string(),
                },
                title,
                title_source: TabTitleSource::Static,
                root_pane: None,
                active_pane_id: None,
            },
            cx,
        );
        self.plugin_entity.update(cx, |plugins, _| {
            plugins.connections.attach_tab(instance, tab);
        });
        self.set_active_tab(tab, window, cx);
        self.active_surface = ActiveSurface::Terminal;
        self.needs_active_pane_focus = false;
        cx.notify();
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

    pub(in crate::workspace) fn remove_plugin_connection(
        &mut self,
        instance: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let open_tab = self
            .plugin_entity
            .read(cx)
            .connections
            .sessions
            .get(instance)
            .and_then(|session| session.tab);
        self.disconnect_plugin_connection(instance, cx);
        self.plugin_entity.update(cx, |plugins, _| {
            plugins.connections.sessions.remove(instance);
        });
        self.expanded_standalone_connections
            .remove(&format!("plugin:{instance}"));
        if let Some(tab_id) = open_tab
            && self.tab_by_id(tab_id, cx).is_some()
        {
            self.close_tab_by_id(tab_id, window, cx);
        }
        cx.notify();
    }

    pub(in crate::workspace) fn disconnect_plugin_sessions_for_ssh_node(
        &mut self,
        node_id: &NodeId,
        cx: &mut Context<Self>,
    ) {
        let affected = self.plugin_entity.update(cx, |plugins, _| {
            let instances = plugins.connections.on_ssh_node_disconnected(node_id);
            instances
                .into_iter()
                .filter_map(|instance| {
                    let plugin_id = plugins
                        .connections
                        .sessions
                        .get(&instance)
                        .map(|session| session.plugin_id.clone())?;
                    Some((plugin_id, instance))
                })
                .collect::<Vec<_>>()
        });
        if affected.is_empty() {
            return;
        }
        self.invalidate_tab_affinities(cx);
        for (plugin, instance) in affected {
            self.close_plugin_connection_resource(&plugin, &instance, cx);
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
        let matches = self
            .plugin_entity
            .read(cx)
            .connections
            .sessions
            .iter()
            .filter(|(_, session)| session.tab == Some(tab) && session.terminal.is_none())
            .map(|(id, session)| {
                (
                    id.clone(),
                    session.keep_alive_in_sidebar() && session.is_live(),
                )
            })
            .collect::<Vec<_>>();
        for (instance, keep_alive) in matches {
            if keep_alive {
                // Closing the workbench tab detaches the view without tearing down
                // the live session; the user can reopen or disconnect from Active Sessions.
                self.plugin_entity.update(cx, |plugins, _| {
                    plugins.connections.detach_tab(&instance);
                });
            } else {
                self.disconnect_plugin_connection(&instance, cx);
                self.plugin_entity.update(cx, |plugins, _| {
                    plugins.connections.sessions.remove(&instance);
                });
            }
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
        let title = old_tab
            .and_then(|tab_id| self.tab_by_id(tab_id, cx).map(|tab| tab.title.clone()))
            .or_else(|| {
                self.plugin_entity
                    .read(cx)
                    .connections
                    .sessions
                    .get(instance)
                    .map(|session| session.title.clone())
            })
            .unwrap_or_default();
        let error_message = args
            .get("error")
            .and_then(|value| value.as_str())
            .map(str::trim)
            .filter(|message| !message.is_empty())
            .map(str::to_string);

        let workbench_status = match &launch {
            ConnectionLaunch::Workbench { initial_status } => {
                Some(initial_status.unwrap_or("connected"))
            }
            _ => None,
        };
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
                .finish_open(instance, terminal, workbench_status, error_message)
        });
        if connected
            && workbench_status.is_none()
            && let Some(old_tab) = old_tab
        {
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
