// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Reconstruct disconnected routes from saved metadata before they enter
//! the live router. Runtime endpoints and sessions must never survive restart.
use std::collections::{HashMap, HashSet};

use crate::routes::saved_connection_proxy_route;
use oxideterm_connections::ConnectionStore;
use oxideterm_settings::PersistedSettings;
use oxideterm_ssh::{
    NodeId, NodeOrigin, NodeReadiness, NodeState, NodeTreePersistenceSnapshot, NodeTreeSnapshot,
    NodeTreeSnapshotNode, SshConfig,
};

pub fn reconstruct_session_tree(
    persisted: NodeTreePersistenceSnapshot,
    store: &ConnectionStore,
    settings: &PersistedSettings,
) -> NodeTreeSnapshot {
    let mut restored_nodes = Vec::new();
    let mut restored_ids = HashSet::new();

    for mut node in persisted.nodes {
        let config = if node.origin.saved_connection_id().is_some()
            || node.origin.ssh_tools_profile_id().is_some()
        {
            saved_origin_config(store, settings, &mut node.origin)
        } else {
            // A plain session file is not authorization to run a command from an older snapshot.
            node.config
                .filter(|c| c.pre_connect_command.is_none() && c.post_connect_command.is_none())
        };
        let Some(config) = config else {
            continue;
        };
        restored_ids.insert(node.id.clone());
        restored_nodes.push(NodeTreeSnapshotNode {
            id: node.id,
            parent_id: node.parent_id,
            children_ids: node.children_ids,
            depth: node.depth,
            config,
            origin: node.origin,
            state: NodeState::default(),
            connection_id: None,
            terminal_session_id: None,
            terminal_endpoints: Vec::new(),
            sftp_session_id: None,
            created_at_ms: node.created_at_ms,
            generation: node.generation,
        });
    }

    // A missing jump host invalidates its descendants, never unrelated roots.
    // Do not rely on the order of nodes in older snapshots.
    let mut by_parent = HashMap::<_, Vec<_>>::new();
    let mut missing = Vec::new();
    for node in &restored_nodes {
        if let Some(parent) = &node.parent_id {
            if restored_ids.contains(parent) {
                by_parent.entry(parent).or_default().push(&node.id);
            } else {
                missing.push(&node.id);
            }
        }
    }
    while let Some(id) = missing.pop() {
        restored_ids.remove(id);
        if let Some(children) = by_parent.remove(&id) {
            missing.extend(children);
        }
    }
    restored_nodes.retain(|node| restored_ids.contains(&node.id));
    for node in &mut restored_nodes {
        node.children_ids.retain(|id| restored_ids.contains(id));
    }

    let restored_roots = persisted
        .root_ids
        .into_iter()
        .filter(|id| restored_ids.contains(id))
        .collect::<Vec<_>>();
    NodeTreeSnapshot {
        version: persisted.version,
        exported_at_ms: persisted.exported_at_ms,
        root_ids: restored_roots,
        nodes: restored_nodes,
    }
}

fn restored_route_matches(
    nodes: &[NodeTreeSnapshotNode],
    positions: &HashMap<&NodeId, usize>,
    target: usize,
    endpoints: &[(&str, u16, &str)],
) -> bool {
    let mut current = Some(&nodes[target].id);
    for &endpoint in endpoints.iter().rev() {
        let Some(&index) = current.and_then(|id| positions.get(id)) else {
            return false;
        };
        let step = &nodes[index];
        let config = &step.config;
        if (config.host.as_str(), config.port, config.username.as_str()) != endpoint {
            return false;
        }
        current = step.parent_id.as_ref();
    }
    current.is_none()
}

// Only reconstructed startup data is eligible. Never remove nodes from a running router.
pub fn deduplicate_restored_routes(
    snapshot: &mut NodeTreeSnapshot,
    store: &ConnectionStore,
) -> HashMap<String, NodeId> {
    let nodes = &snapshot.nodes;
    let mut positions = HashMap::new();
    let mut targets: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut children = HashMap::new();
    for (i, node) in nodes.iter().enumerate() {
        positions.insert(&node.id, i);
        if let Some(owner) = node.origin.saved_target_id() {
            targets.entry(owner).or_default().push(i);
        }
        // Parent links are authoritative even if a historical child list is incomplete.
        if let Some(parent) = &node.parent_id {
            *children.entry(parent).or_insert(0usize) += 1;
        }
    }
    let mut winners = HashMap::new();
    let mut losers = HashSet::new();
    for (owner, candidates) in targets {
        if let [only] = candidates.as_slice() {
            winners.insert(owner.to_owned(), nodes[*only].id.clone());
            continue;
        }
        let route = store.get(owner).and_then(|connection| {
            let mut endpoints = saved_connection_proxy_route(store, connection)?
                .into_iter()
                .map(|(endpoint, _)| endpoint)
                .collect::<Vec<_>>();
            endpoints.push((
                connection.host.as_str(),
                connection.port,
                connection.username.as_str(),
            ));
            Some(endpoints)
        });
        let winner = candidates
            .iter()
            .copied()
            .max_by_key(|&i| {
                let node = &nodes[i];
                let matches = route
                    .as_ref()
                    .is_some_and(|route| restored_route_matches(nodes, &positions, i, route));
                (
                    matches,
                    restored_saved_node_rank(&node.origin),
                    node.created_at_ms,
                    i,
                )
            })
            .expect("each saved route has a target");
        winners.insert(owner.to_owned(), nodes[winner].id.clone());
        losers.extend(candidates.into_iter().filter(|&i| i != winner));
    }

    // A retained child blocks every ancestor. Revisit a parent only after its last child goes.
    let mut pending = losers.iter().copied().collect::<Vec<_>>();
    let mut pruned = HashSet::new();
    while let Some(i) = pending.pop() {
        let node = &nodes[i];
        if children.get(&node.id).copied().unwrap_or_default() != 0
            || node.state.readiness != NodeReadiness::Disconnected
            || node.connection_id.is_some()
            || node.sftp_session_id.is_some()
            || node.terminal_session_id.is_some()
            || !node.terminal_endpoints.is_empty()
            || node.state.sftp_ready
            || node.state.ws_endpoint.is_some()
            || !pruned.insert(node.id.clone())
        {
            continue;
        }
        let Some(parent) = node.parent_id.as_ref() else {
            continue;
        };
        let count = children.get_mut(parent).expect("counted parent link");
        *count -= 1;
        let Some(&parent_index) = positions.get(parent) else {
            continue;
        };
        if *count != 0 {
            continue;
        }
        let owner = match &node.origin {
            NodeOrigin::AutoRoute { route_id, .. } => Some(route_id.as_str()),
            origin => origin.saved_connection_id(),
        };
        let same_route_hop = match &nodes[parent_index].origin {
            NodeOrigin::ManualPreset {
                saved_connection_id,
                is_target: false,
                ..
            } => Some(saved_connection_id.as_str()) == owner,
            NodeOrigin::AutoRoute { route_id, .. } => Some(route_id.as_str()) == owner,
            _ => false,
        };
        if losers.contains(&parent_index) || same_route_hop {
            pending.push(parent_index);
        }
    }
    if !pruned.is_empty() {
        snapshot.nodes.retain(|node| !pruned.contains(&node.id));
        snapshot.root_ids.retain(|id| !pruned.contains(id));
        for node in &mut snapshot.nodes {
            node.children_ids.retain(|id| !pruned.contains(id));
        }
    }
    winners
}

fn restored_saved_node_rank(origin: &NodeOrigin) -> u32 {
    match origin {
        NodeOrigin::ManualPreset { hop_index, .. } => *hop_index,
        NodeOrigin::Restored { .. } => u32::MAX,
        NodeOrigin::AutoRoute { hop_index, .. } => *hop_index,
        NodeOrigin::DrillDown { .. } | NodeOrigin::Direct => 0,
    }
}

pub fn saved_tree_node_profile<'a>(
    store: &'a ConnectionStore,
    origin: &NodeOrigin,
) -> Option<&'a oxideterm_connections::SavedConnection> {
    let id = origin
        .saved_connection_id()
        .or_else(|| origin.ssh_tools_profile_id())?;
    let connection = store.get(id)?;
    if let NodeOrigin::ManualPreset { hop_index, .. } = origin {
        // The route owner is not the identity of each jump host.
        if let Some(hop) = connection.proxy_chain.get(*hop_index as usize) {
            return store.get(hop.saved_connection_id.as_deref()?);
        }
        if connection.proxy_chain.is_empty()
            && *hop_index == 0
            && let Some(jump_id) = connection.options.jump_host.as_deref()
        {
            return store.get(jump_id);
        }
    }
    Some(connection)
}

pub fn saved_origin_config(
    store: &ConnectionStore,
    settings: &PersistedSettings,
    origin: &mut NodeOrigin,
) -> Option<SshConfig> {
    match origin {
        NodeOrigin::Restored {
            saved_connection_id,
        } => {
            let connection = store.get(saved_connection_id)?;
            crate::ssh_config_from_saved_connection(store, settings, connection)
        }
        NodeOrigin::ManualPreset {
            saved_connection_id,
            hop_index,
            is_target,
        } => {
            let connection = store.get(saved_connection_id)?;
            let (config, target) =
                crate::resolve_saved_connection_hop(store, settings, connection, *hop_index)?;
            *is_target = target;
            Some(config)
        }
        NodeOrigin::DrillDown {
            saved_connection_id: Some(id),
            saved_prefix_count,
            ..
        } => {
            let connection = store.get(id)?;
            let mut config = crate::ssh_config_from_saved_connection(store, settings, connection)?;
            let prefix_count = saved_prefix_count.unwrap_or_default();
            if prefix_count > 0 {
                let chain = config
                    .proxy_chain
                    .as_mut()
                    .filter(|chain| chain.len() >= prefix_count)?;
                chain.drain(..prefix_count);
                if chain.is_empty() {
                    config.proxy_chain = None;
                }
            }
            Some(config)
        }
        NodeOrigin::AutoRoute { .. } | NodeOrigin::DrillDown { .. } | NodeOrigin::Direct => None,
    }
}
