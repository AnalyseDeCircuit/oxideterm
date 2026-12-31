// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Workspace node metadata and the saved-route index. Live transports and
//! authentication material stay in NodeRouter and its connection registry.

use oxideterm_connections::{ConnectionStore, ConnectionTerminalOptions, SshChannelStrategy};
use oxideterm_gpui_connections::{
    launch::AuthReceipt, preflight::ssh_connection_display_title, saved_auth::SavedAuthSaveTarget,
};
use oxideterm_session_adapter::{
    restore::{deduplicate_restored_routes, saved_tree_node_profile},
    routes::{
        refresh_saved_node_for_connect, saved_connection_proxy_route,
        saved_node_owner_matches_connection, saved_node_route_matches_config,
        saved_node_route_matches_endpoints,
    },
};
use oxideterm_ssh::{
    NodeId, NodeOrigin, NodeReadiness, NodeRouter, NodeTreeExpansion, NodeTreeSnapshot, RouteError,
    SshConfig,
};
use oxideterm_workspace::TerminalSessionId;
use std::collections::HashMap;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkspaceSshNodeEndpoint {
    pub host: String,
    pub port: u16,
    pub username: String,
}

impl WorkspaceSshNodeEndpoint {
    pub fn from_config(config: &SshConfig) -> Self {
        // The UI mirror retains only display-safe endpoint metadata. Authentication
        // material remains in the node runtime and live connection owners.
        Self {
            host: config.host.clone(),
            port: config.port,
            username: config.username.clone(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct PendingAuthSave {
    pub target: SavedAuthSaveTarget,
    pub receipt: Option<AuthReceipt>,
}

#[derive(Clone, Debug)]
pub struct WorkspaceSshNode {
    pub saved_connection_id: Option<String>,
    pub endpoint: WorkspaceSshNodeEndpoint,
    pub title: String,
    /// Retains terminal-only overrides for manual connections that have no saved owner.
    pub terminal_options: ConnectionTerminalOptions,
    /// Manual nodes retain the SSH-only physical connection policy outside terminal overrides.
    pub dedicated_new_terminal_connection: bool,
    /// The UI mirror retains only the non-secret consumer allocation policy.
    pub ssh_channel_strategy: SshChannelStrategy,
    pub terminal_ids: Vec<TerminalSessionId>,
    pub readiness: NodeReadiness,
    pub pending_auth_save_target: Option<PendingAuthSave>,
}

impl WorkspaceSshNode {
    pub fn apply_saved_terminal_policy(&mut self, store: &ConnectionStore, id: &str) {
        (
            self.terminal_options,
            self.dedicated_new_terminal_connection,
            self.ssh_channel_strategy,
        ) = store
            .get(id)
            .map(|saved| {
                let options = &saved.options;
                (
                    options.ssh_terminal(),
                    options.dedicated_new_terminal_connection,
                    options.ssh_channel_strategy,
                )
            })
            .unwrap_or_default();
    }

    pub fn new(
        saved_connection_id: Option<String>,
        config: &SshConfig,
        title: String,
        terminal_ids: Vec<TerminalSessionId>,
        readiness: NodeReadiness,
    ) -> Self {
        Self {
            saved_connection_id,
            endpoint: WorkspaceSshNodeEndpoint::from_config(config),
            title,
            terminal_options: ConnectionTerminalOptions::default(),
            dedicated_new_terminal_connection: false,
            ssh_channel_strategy: config.ssh_channel_strategy,
            terminal_ids,
            readiness,
            pending_auth_save_target: None,
        }
    }
}
const SSH_ROOT_NODE_ID_PREFIX: &str = "ssh";

fn next_available_ssh_root_node_id(
    next_sequence: &mut u64,
    mut node_exists: impl FnMut(&NodeId) -> bool,
) -> NodeId {
    loop {
        let sequence = *next_sequence;
        // Restored session trees can already own numeric ids while the workspace counter
        // starts from one, so allocation must skip every live logical node owner.
        *next_sequence = sequence.wrapping_add(1).max(1);
        let node_id = NodeId::new(format!("{SSH_ROOT_NODE_ID_PREFIX}-{sequence}"));
        if !node_exists(&node_id) {
            return node_id;
        }
    }
}

fn attach_saved_owner_to_reused_ssh_node(
    node: &mut WorkspaceSshNode,
    saved_connection_id: &str,
) -> bool {
    // Saved SSH credentials are node-owned. Attach an owner only when the user
    // reached this node through an explicit saved-connection action.
    let saved_connection_id = saved_connection_id.trim();
    if saved_connection_id.is_empty() || node.saved_connection_id.is_some() {
        return false;
    }
    node.saved_connection_id = Some(saved_connection_id.to_string());
    true
}

fn indexed_saved_node_matches_connection(
    node_router: &NodeRouter,
    node_id: &NodeId,
    node: &WorkspaceSshNode,
    requested_config: &SshConfig,
    saved_connection_id: &str,
) -> bool {
    saved_node_route_matches_config(node_router, node_id, requested_config)
        && saved_node_owner_matches_connection(node_router, node_id, saved_connection_id)
        && node.saved_connection_id.as_deref() == Some(saved_connection_id)
        && node.endpoint.host == requested_config.host
        && node.endpoint.port == requested_config.port
        && node.endpoint.username == requested_config.username
}

pub fn reusable_indexed_saved_node_for_config(
    saved_ssh_nodes: &HashMap<String, NodeId>,
    ssh_nodes: &HashMap<NodeId, WorkspaceSshNode>,
    node_router: &NodeRouter,
    saved_connection_id: &str,
    requested_config: &SshConfig,
) -> Option<NodeId> {
    let node_id = saved_ssh_nodes.get(saved_connection_id)?;
    let node = ssh_nodes.get(node_id)?;
    indexed_saved_node_matches_connection(
        node_router,
        node_id,
        node,
        requested_config,
        saved_connection_id,
    )
    .then(|| node_id.clone())
}

pub fn prepare_saved_proxy_reuse(
    index: &mut HashMap<String, NodeId>,
    nodes: &mut HashMap<NodeId, WorkspaceSshNode>,
    router: &NodeRouter,
    store: &ConnectionStore,
    id: &str,
    config: &SshConfig,
    title: &str,
) -> Option<NodeId> {
    let Some(target) = reusable_indexed_saved_node_for_config(index, nodes, router, id, config)
    else {
        // Invalidate only the lookup. Historical transports and their consumers keep their owners.
        index.remove(id);
        return None;
    };
    refresh_saved_node_for_connect(router, &target, config)?;
    for node_id in router.path_to_node(&target).ok()? {
        let Some(node) = nodes.get_mut(&node_id) else {
            continue;
        };
        let Some(metadata) = router.node_metadata(&node_id) else {
            continue;
        };
        node.title = if node_id == target {
            ssh_connection_display_title(title)
        } else {
            saved_tree_node_title(store, &metadata.origin, &metadata.username, &metadata.host)
        };
        if let Some(profile) = saved_tree_node_profile(store, &metadata.origin) {
            node.terminal_options = profile.options.ssh_terminal();
            node.dedicated_new_terminal_connection =
                profile.options.dedicated_new_terminal_connection;
            node.ssh_channel_strategy = profile.options.ssh_channel_strategy;
        } else {
            node.terminal_options = ConnectionTerminalOptions::default();
            node.dedicated_new_terminal_connection = false;
            node.ssh_channel_strategy = SshChannelStrategy::default();
        }
    }
    Some(target)
}

pub fn indexed_saved_node_matches_saved_connection(
    node_router: &NodeRouter,
    store: &oxideterm_connections::ConnectionStore,
    node_id: &NodeId,
    node: &WorkspaceSshNode,
    connection: &oxideterm_connections::SavedConnection,
    saved_connection_id: &str,
) -> bool {
    if connection.id != saved_connection_id
        || node.saved_connection_id.as_deref() != Some(saved_connection_id)
        || node.endpoint.host != connection.host
        || node.endpoint.port != connection.port
        || node.endpoint.username != connection.username
    {
        return false;
    }
    let Some(proxy_hops) = saved_connection_proxy_route(store, connection) else {
        return false;
    };
    let Ok(path) = node_router.path_to_node(node_id) else {
        return false;
    };
    let runtime = node_router.runtime_store();
    if !path
        .iter()
        .zip(
            proxy_hops
                .iter()
                .map(|(_, auth)| *auth)
                .chain(std::iter::once(&connection.auth)),
        )
        .all(
            |(node, expected)| match runtime.shared_login_credential(node) {
                Some(binding) => binding.matches_saved_auth(store, expected),
                None => expected.shared_credential_id().is_none(),
            },
        )
    {
        return false;
    }
    let endpoints = proxy_hops
        .into_iter()
        .map(|(endpoint, _)| endpoint)
        .collect::<Vec<_>>();
    saved_node_route_matches_endpoints(
        node_router,
        node_id,
        &endpoints,
        (
            connection.host.as_str(),
            connection.port,
            connection.username.as_str(),
        ),
    ) && saved_node_owner_matches_connection(node_router, node_id, saved_connection_id)
}

pub fn saved_tree_node_title(
    store: &ConnectionStore,
    origin: &NodeOrigin,
    username: &str,
    host: &str,
) -> String {
    let title = saved_tree_node_profile(store, origin).map(|connection| connection.name.as_str());
    title.map_or_else(
        || format!("{username}@{host}"),
        ssh_connection_display_title,
    )
}

pub struct SavedNodeIndex<'a> {
    pub ssh_nodes: &'a mut HashMap<NodeId, WorkspaceSshNode>,
    pub saved_ssh_nodes: &'a mut HashMap<String, NodeId>,
    pub node_router: &'a NodeRouter,
}

impl SavedNodeIndex<'_> {
    pub fn ensure_from_runtime(&mut self, node_id: &NodeId, store: &ConnectionStore) -> bool {
        if self.ssh_nodes.contains_key(node_id) {
            return false;
        }
        let Some(snapshot) = self.node_router.node_metadata(node_id) else {
            return false;
        };
        let saved = snapshot
            .origin
            .saved_connection_id()
            .and_then(|id| store.get(id));
        let title = saved
            .map(|connection| ssh_connection_display_title(&connection.name))
            .unwrap_or_else(|| format!("{}@{}", snapshot.username, snapshot.host));
        let ssh_channel_strategy = saved
            .map(|connection| connection.options.ssh_channel_strategy)
            .unwrap_or_default();
        self.ssh_nodes.insert(
            node_id.clone(),
            WorkspaceSshNode {
                saved_connection_id: snapshot.origin.saved_connection_id().map(str::to_string),
                endpoint: WorkspaceSshNodeEndpoint {
                    host: snapshot.host,
                    port: snapshot.port,
                    username: snapshot.username,
                },
                title,
                terminal_options: ConnectionTerminalOptions::default(),
                dedicated_new_terminal_connection: false,
                ssh_channel_strategy,
                terminal_ids: Vec::new(),
                readiness: snapshot.readiness,
                pending_auth_save_target: None,
            },
        );
        true
    }

    /// A changed owner must be persisted by the workspace.
    pub fn associate(&mut self, node_id: &NodeId, saved_connection_id: &str) -> bool {
        let saved_connection_id = saved_connection_id.trim();
        if saved_connection_id.is_empty() {
            return false;
        }
        let attached = self
            .ssh_nodes
            .get_mut(node_id)
            .is_some_and(|node| attach_saved_owner_to_reused_ssh_node(node, saved_connection_id));
        let owned_by_saved_connection = self
            .ssh_nodes
            .get(node_id)
            .is_some_and(|node| node.saved_connection_id.as_deref() == Some(saved_connection_id));
        if !attached && !owned_by_saved_connection {
            return false;
        }

        let saved_connection_id = saved_connection_id.trim().to_string();
        self.saved_ssh_nodes
            .insert(saved_connection_id.clone(), node_id.clone());
        let runtime_origin_needs_owner =
            self.node_router
                .node_metadata(node_id)
                .is_some_and(|snapshot| {
                    snapshot.origin.saved_connection_id() != Some(saved_connection_id.as_str())
                        && snapshot.origin.ssh_tools_profile_id()
                            != Some(saved_connection_id.as_str())
                });
        if attached || runtime_origin_needs_owner {
            // This is an explicit saved-connection open that reaches an
            // existing node. Promote runtime origin so persisted node ownership
            // and SSH privilege scope agree after restart.
            let _ = self.node_router.update_node_origin(
                node_id,
                NodeOrigin::Restored {
                    saved_connection_id,
                },
            );
        }
        attached || runtime_origin_needs_owner
    }

    /// Return the selected node and whether its durable identity changed.
    pub fn materialize_root(
        &mut self,
        next_sequence: &mut u64,
        config: SshConfig,
        title: String,
        saved_connection_id: Option<String>,
    ) -> (NodeId, bool) {
        let indexed_node_id = saved_connection_id
            .as_ref()
            .and_then(|saved_connection_id| self.saved_ssh_nodes.get(saved_connection_id))
            .cloned();
        if let Some(saved_connection_id) = saved_connection_id.as_ref()
            && let Some(node_id) = reusable_indexed_saved_node_for_config(
                self.saved_ssh_nodes,
                self.ssh_nodes,
                self.node_router,
                saved_connection_id,
                &config,
            )
            && refresh_saved_node_for_connect(self.node_router, &node_id, &config).is_some()
        {
            let changed = self.associate(&node_id, saved_connection_id);
            return (node_id, changed);
        }
        if indexed_node_id.is_some()
            && let Some(saved_connection_id) = saved_connection_id.as_ref()
        {
            // Every direct caller, including gateway and public API paths, must
            // invalidate stale routing before materializing a replacement node.
            self.saved_ssh_nodes.remove(saved_connection_id);
        }

        let node_id = next_available_ssh_root_node_id(next_sequence, |node_id| {
            self.node_router.contains_node(node_id) || self.ssh_nodes.contains_key(node_id)
        });
        let origin = saved_connection_id
            .as_ref()
            .map(|id| NodeOrigin::Restored {
                saved_connection_id: id.clone(),
            })
            .unwrap_or(NodeOrigin::Direct);
        let ui_node = WorkspaceSshNode::new(
            saved_connection_id.clone(),
            &config,
            title,
            Vec::new(),
            NodeReadiness::Disconnected,
        );
        self.node_router
            .upsert_node_with_origin(node_id.clone(), config, origin);
        self.ssh_nodes.insert(node_id.clone(), ui_node);
        if let Some(saved_connection_id) = saved_connection_id {
            self.saved_ssh_nodes
                .insert(saved_connection_id, node_id.clone());
        }
        (node_id, true)
    }

    pub fn register_expansion(
        &mut self,
        store: &ConnectionStore,
        index_saved_target: Option<&str>,
        expansion: &NodeTreeExpansion,
        target_title: String,
    ) {
        for node_id in &expansion.path_node_ids {
            let Some(snapshot) = self.node_router.node_metadata(node_id) else {
                continue;
            };
            let title = if node_id == &expansion.target_node_id {
                ssh_connection_display_title(&target_title)
            } else {
                saved_tree_node_title(store, &snapshot.origin, &snapshot.username, &snapshot.host)
            };
            self.ssh_nodes.insert(
                node_id.clone(),
                WorkspaceSshNode {
                    saved_connection_id: snapshot.origin.saved_connection_id().map(str::to_string),
                    endpoint: WorkspaceSshNodeEndpoint {
                        host: snapshot.host,
                        port: snapshot.port,
                        username: snapshot.username,
                    },
                    title,
                    terminal_options: ConnectionTerminalOptions::default(),
                    dedicated_new_terminal_connection: false,
                    ssh_channel_strategy: SshChannelStrategy::default(),
                    terminal_ids: Vec::new(),
                    readiness: NodeReadiness::Disconnected,
                    pending_auth_save_target: None,
                },
            );
        }
        if let Some(saved_connection_id) = index_saved_target {
            self.saved_ssh_nodes.insert(
                saved_connection_id.to_string(),
                expansion.target_node_id.clone(),
            );
        }
    }
}

pub struct RestoredNodes {
    pub nodes: Vec<(NodeId, WorkspaceSshNode)>,
    pub saved_targets: HashMap<String, NodeId>,
    pub cleaned: bool,
}

pub fn restore_nodes(
    router: &NodeRouter,
    store: &ConnectionStore,
    mut snapshot: NodeTreeSnapshot,
) -> Result<RestoredNodes, RouteError> {
    let before = snapshot.nodes.len();
    let saved_targets = deduplicate_restored_routes(&mut snapshot, store);
    let cleaned = snapshot.nodes.len() != before;
    let mut ui_nodes = Vec::with_capacity(snapshot.nodes.len());
    for node in &snapshot.nodes {
        let title = saved_tree_node_title(
            store,
            &node.origin,
            &node.config.username,
            &node.config.host,
        );
        ui_nodes.push((
            node.id.clone(),
            WorkspaceSshNode::new(
                node.origin
                    .saved_connection_id()
                    .or_else(|| node.origin.ssh_tools_profile_id())
                    .map(str::to_string),
                &node.config,
                title,
                Vec::new(),
                NodeReadiness::Disconnected,
            ),
        ));
    }
    // Move the only reconstructed secret-bearing tree into NodeRouter after
    // deriving the display-safe projection; do not clone the full snapshot.
    router.apply_tree_snapshot(snapshot)?;
    Ok(RestoredNodes {
        nodes: ui_nodes,
        saved_targets,
        cleaned,
    })
}

#[cfg(test)]
mod tests;
