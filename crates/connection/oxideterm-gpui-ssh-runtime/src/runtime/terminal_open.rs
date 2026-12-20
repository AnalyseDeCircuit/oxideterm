// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    nodes::{SavedNodeIndex, WorkspaceSshNode, reusable_indexed_saved_node_for_config},
    runtime::WorkspaceRuntimeEntity,
};
use anyhow::Result;
use gpui::Context;
use oxideterm_connections::ConnectionStore;
use oxideterm_gpui_connections::{
    form_state::TerminalLaunchOrigin,
    launch::{SshConnectionIntent, SshTerminalConnectionOptions},
};
use oxideterm_session_adapter::{
    managed_key_resolver_from_store,
    routes::{
        reusable_direct_root_node_for_saved_config, should_use_dedicated_terminal_connection,
    },
};
use oxideterm_ssh::{
    ConnectionConsumer, NodeId, NodeReadiness, NodeRouter, SshConfig, X11ForwardPolicy,
};
use oxideterm_terminal::SshSessionConfig;
use oxideterm_workspace::TerminalSessionId;
use std::{collections::HashMap, sync::Arc};

pub enum SavedRoute {
    Indexed(NodeId),
    Proxy,
    Direct(NodeId),
    Fresh,
}

impl SavedNodeIndex<'_> {
    pub fn route_for_open(&mut self, saved_connection_id: &str, config: &SshConfig) -> SavedRoute {
        if let Some(node) = reusable_indexed_saved_node_for_config(
            self.saved_ssh_nodes,
            self.ssh_nodes,
            self.node_router,
            saved_connection_id,
            config,
        ) {
            return SavedRoute::Indexed(node);
        }
        // Keep an already-running historical node alive for its existing
        // consumers, but never let a stale saved-profile index route a new tab.
        self.saved_ssh_nodes.remove(saved_connection_id);
        if config
            .proxy_chain
            .as_ref()
            .is_some_and(|chain| !chain.is_empty())
        {
            return SavedRoute::Proxy;
        }
        reusable_direct_root_node_for_saved_config(self.node_router, config, saved_connection_id)
            .map_or(SavedRoute::Fresh, SavedRoute::Direct)
    }
}

// A trace ID is optional even after verification. Only the session tree
// opens a disconnected root without having run the form's host-key check.
pub enum SshOpenPreflight<'a> {
    SessionTree,
    Verified(Option<&'a str>),
}
impl<'a> SshOpenPreflight<'a> {
    pub fn resolve(
        self,
        router: &NodeRouter,
        node_id: &NodeId,
        active: impl FnOnce() -> bool,
        origin: TerminalLaunchOrigin,
        mark_used: Option<&str>,
        saved_connection_id: Option<String>,
        open_sftp_on_connect: bool,
        node: Option<&WorkspaceSshNode>,
    ) -> (Option<SshConnectionIntent>, Option<&'a str>) {
        let target_has_parent = router
            .node_metadata(node_id)
            .and_then(|snapshot| snapshot.parent_id)
            .is_some();
        let (check, trace) = match self {
            Self::SessionTree => (!active(), None),
            Self::Verified(attempt) => (
                target_has_parent && router.connection_id_for_node(node_id).is_none(),
                attempt,
            ),
        };
        let intent = check.then(|| {
            // A manual root open requests a new shell, not a focus/reopen of
            // an existing saved terminal when the preflight completes.
            mark_used
                .map(str::to_owned)
                .or_else(|| saved_connection_id.filter(|_| target_has_parent))
                .map(|id| SshConnectionIntent::ConnectSaved {
                    preflight_attempt_id: None,
                    origin,
                    id,
                    auth_save_target: None,
                    open_sftp_on_connect,
                })
                .unwrap_or_else(|| {
                    let terminal_options = node
                        .map(|node| node.terminal_options.clone())
                        .unwrap_or_default();
                    SshConnectionIntent::Connect(SshTerminalConnectionOptions {
                        preflight_attempt_id: None,
                        ssh_tools: router.node_ssh_tools(node_id).unwrap_or_default(),
                        origin,
                        terminal: terminal_options,
                        dedicated_new_terminal_connection: node
                            .is_some_and(|node| node.dedicated_new_terminal_connection),
                        sftp_on_connect_policy: if open_sftp_on_connect {
                            oxideterm_connections::ConnectionSftpOnConnectPolicy::Enabled
                        } else {
                            oxideterm_connections::ConnectionSftpOnConnectPolicy::Disabled
                        },
                        ssh_channel_strategy: node
                            .map(|node| node.ssh_channel_strategy)
                            .unwrap_or_default(),
                    })
                })
        });
        (intent, trace)
    }
}

pub struct TerminalRoute {
    node_id: NodeId,
    host: String,
    port: u16,
    username: String,
    connection_id: String,
    node_x11_forwarding: Option<X11ForwardPolicy>,
    dedicated_new_terminal_connection: bool,
    discovery_additional: bool,
}
impl TerminalRoute {
    pub fn resolve(
        ssh_nodes: &HashMap<NodeId, WorkspaceSshNode>,
        node_router: &NodeRouter,
        connection_store: &ConnectionStore,
        node_id: &NodeId,
        reuse_connection_id: Option<String>,
        allow_dedicated_connection: bool,
    ) -> Result<Self> {
        let (
            host,
            port,
            username,
            saved_connection_id,
            node_dedicated_new_terminal_connection,
            node_ssh_channel_strategy,
        ) = ssh_nodes
            .get(node_id)
            .map(|node| {
                (
                    node.endpoint.host.clone(),
                    node.endpoint.port,
                    node.endpoint.username.clone(),
                    node.saved_connection_id.clone(),
                    node.dedicated_new_terminal_connection,
                    node.ssh_channel_strategy,
                )
            })
            .ok_or_else(|| anyhow::anyhow!("SSH node {} not found", node_id.0))?;
        let saved_connection_policy = saved_connection_id
            .as_deref()
            .and_then(|id| connection_store.get(id))
            .map(|connection| {
                (
                    connection.options.dedicated_new_terminal_connection,
                    connection.options.ssh_channel_strategy,
                )
            });
        let discovery_origin = node_router.runtime_store().discovery_origin(node_id);
        let dedicated_new_terminal_connection = discovery_origin.is_none()
            && reuse_connection_id.is_none()
            && should_use_dedicated_terminal_connection(
                allow_dedicated_connection,
                saved_connection_policy.map(|policy| policy.0),
                node_dedicated_new_terminal_connection,
                saved_connection_policy
                    .map(|policy| policy.1)
                    .unwrap_or(node_ssh_channel_strategy),
            );
        let connection_id = reuse_connection_id
            .or_else(|| node_router.connection_id_for_node(node_id))
            .ok_or_else(|| anyhow::anyhow!("SSH node {} is not connected", node_id.0))?;
        if !node_router.contains_node(node_id) {
            return Err(anyhow::anyhow!(
                "SSH node {} has no runtime owner",
                node_id.0
            ));
        }
        let node_x11_forwarding = node_router
            .node_x11_forwarding(node_id)
            .map_err(|error| anyhow::anyhow!(error.to_string()))?;
        Ok(Self {
            node_id: node_id.clone(),
            host,
            port,
            username,
            connection_id,
            node_x11_forwarding,
            dedicated_new_terminal_connection,
            discovery_additional: allow_dedicated_connection && discovery_origin.is_some(),
        })
    }

    pub fn session(
        self,
        runtime: &WorkspaceRuntimeEntity,
        connection_store: &ConnectionStore,
        i18n: &oxideterm_i18n::I18n,
        session_id: TerminalSessionId,
    ) -> Result<SshSessionConfig> {
        let Self {
            node_id,
            host,
            port,
            username,
            connection_id,
            node_x11_forwarding,
            dedicated_new_terminal_connection,
            discovery_additional,
        } = self;
        let node_id = &node_id;
        let consumer = ConnectionConsumer::Terminal(session_id.0.to_string());
        let admission = if discovery_additional {
            runtime.ssh_registry.admit_terminal(&connection_id)
        } else {
            runtime.ssh_registry.admit_initial_terminal(&connection_id)
        }
        .ok_or_else(|| anyhow::anyhow!(i18n.t("settings_view.discovery.stale_target")))?;
        Ok(if dedicated_new_terminal_connection {
            // This zeroizing, secret-bearing snapshot moves directly into the
            // terminal task and is never copied into WorkspaceSshNode UI state.
            let runtime_snapshot = runtime
                .node_router
                .node_runtime_snapshot(node_id)
                .ok_or_else(|| anyhow::anyhow!("SSH node {} has no runtime config", node_id.0))?;
            let parent_connection_id = runtime_snapshot
                .parent_id
                .map(|parent_id| {
                    runtime
                        .node_router
                        .connection_id_for_node(&parent_id)
                        .ok_or_else(|| {
                            anyhow::anyhow!("SSH parent node {} is not connected", parent_id.0)
                        })
                })
                .transpose()?;
            let prompt_handler = runtime.native_ssh_prompt_handler();
            let prompt_handler =
                Arc::new(prompt_handler.as_ref().clone().for_node(node_id.clone()));
            SshSessionConfig::for_dedicated_connection(
                runtime_snapshot.config,
                parent_connection_id,
            )
            .with_prompt_handler(prompt_handler)
            .with_managed_key_resolver(managed_key_resolver_from_store(connection_store))
            .with_registry(runtime.ssh_registry.clone(), consumer)
        } else {
            // The default path adds a channel to the node-owned transport and
            // never clones its authentication configuration.
            SshSessionConfig::for_existing_connection(connection_id.clone(), host, port, username)
                .with_x11_forwarding_override(node_x11_forwarding)
                .with_registry(runtime.ssh_registry.clone(), consumer)
        }
        .with_terminal_route(connection_id, Some(admission)))
    }
}
impl WorkspaceRuntimeEntity {
    pub fn preferred_terminal(
        &self,
        node_id: &NodeId,
        lookup: impl Fn(
            TerminalSessionId,
        ) -> Option<gpui::Entity<oxideterm_gpui_terminal::TerminalPane>>,
        cx: &gpui::App,
    ) -> Option<(
        TerminalSessionId,
        gpui::Entity<oxideterm_gpui_terminal::TerminalPane>,
    )> {
        // The route is already selected. Rank its consumers, not the health of the transport.
        self.ssh_terminal_session_ids_for_node(node_id)
            .into_iter()
            .filter_map(|id| lookup(id).map(|pane| (id, pane)))
            .min_by_key(|(_, pane)| {
                let pane = pane.read(cx);
                if pane.ssh_reconnect_starting() {
                    1
                } else if pane.lifecycle().is_running() {
                    0
                } else {
                    2
                }
            })
    }

    pub fn resume_recovered_terminals(
        &mut self,
        node_id: &NodeId,
        connection_id: &str,
        recovered_connections: Vec<(NodeId, String)>,
        nodes: &mut HashMap<NodeId, WorkspaceSshNode>,
        cx: &mut Context<Self>,
    ) {
        for recovered_node_id in
            &self.apply_grace_recovery(node_id, connection_id, recovered_connections)
        {
            let projected_readiness = self
                .node_router
                .node_state(recovered_node_id)
                .map(|snapshot| snapshot.state.readiness)
                .unwrap_or(NodeReadiness::Disconnected);
            if let Some(node) = nodes.get_mut(recovered_node_id) {
                node.readiness = projected_readiness;
            }
            // Drain any queued terminal reconnect intents (e.g. Enter pressed
            // during the grace window) so waiting panes never stay stuck.
            self.publish_ssh_terminal_opens_for_connected_node(recovered_node_id, cx);
        }
    }

    pub fn discard_failed_opens(&mut self, node_id: &NodeId) -> Option<NodeId> {
        let cleanup = self.pending_ssh_terminal_open_cleanup_for_node(node_id);
        self.remove_pending_ssh_terminal_opens_for_node(node_id);
        cleanup
    }
}
