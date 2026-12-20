// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::nodes::WorkspaceSshNode;
use oxideterm_ai::tool_resources::{AiSshNodeTargetInput, AiTargetCapture};
use oxideterm_gpui_connections::active_sessions::ActiveSessionSidebarRow;
use oxideterm_ssh::{NodeId, NodeReadiness, NodeRouter};
use oxideterm_workspace::{ActiveSessionNode, ActiveSessionReadiness};
use std::collections::HashMap;
pub fn active_session_readiness(readiness: &NodeReadiness) -> ActiveSessionReadiness {
    match readiness {
        NodeReadiness::Ready => ActiveSessionReadiness::Ready,
        NodeReadiness::Connecting => ActiveSessionReadiness::Connecting,
        NodeReadiness::Error => ActiveSessionReadiness::Error,
        NodeReadiness::Disconnected => ActiveSessionReadiness::Disconnected,
    }
}
pub fn ai_node_readiness(node: &WorkspaceSshNode) -> ActiveSessionReadiness {
    active_session_readiness(&node.readiness)
}
pub fn resolve_ssh_node_post_connect_command(
    saved_connection: Option<&oxideterm_connections::SavedConnection>,
    node_router: &NodeRouter,
    node_id: &NodeId,
) -> Option<String> {
    if let Some(connection) = saved_connection {
        // An explicitly cleared saved command must not fall back to an older runtime value.
        return connection.post_connect_command().map(ToOwned::to_owned);
    }
    // Temporary nodes have no saved profile. Read their zeroizing config only
    // for an explicit terminal open or reconnect and move the command into the request.
    node_router
        .node_runtime_snapshot(node_id)
        .and_then(|mut snapshot| snapshot.config.post_connect_command.take())
}

/// Whether the whole subtree under `node_id` is safe to drop: every node must
/// be disconnected with no live connection, terminal, SFTP session, reconnect
/// job or connecting lock. Search and grouping can hide descendants that a
/// removal would still affect, so this walks the router instead of the
/// visible rows.
pub fn session_subtree_is_inactive(
    router: &NodeRouter,
    node_id: &NodeId,
    has_workspace_owner: impl Fn(&NodeId) -> bool,
) -> bool {
    router.subtree_postorder(node_id).into_iter().all(|id| {
        router.node_metadata(&id).is_some_and(|node| {
            matches!(
                node.readiness,
                NodeReadiness::Disconnected | NodeReadiness::Error
            ) && node.connection_id.is_none()
                && node.terminal_session_id.is_none()
                && node.sftp_session_id.is_none()
                && !has_workspace_owner(&id)
        })
    })
}

pub fn session_rows(
    router: &NodeRouter,
    nodes: &HashMap<NodeId, WorkspaceSshNode>,
) -> Vec<ActiveSessionSidebarRow> {
    let tree_nodes = router.flatten_tree();
    let flat_node_child_counts = tree_nodes
        .iter()
        .filter_map(|node| node.parent_id.as_ref())
        .fold(HashMap::<String, usize>::new(), |mut counts, parent_id| {
            *counts.entry(parent_id.clone()).or_default() += 1;
            counts
        });

    tree_nodes
        .into_iter()
        .filter_map(|flat_node| {
            let flat_node_id = flat_node.id;
            let node_id = NodeId::new(flat_node_id.clone());
            let node = nodes.get(&node_id)?;
            let node_view = ActiveSessionNode {
                id: flat_node_id.clone(),
                title: node.title.clone(),
                port: flat_node.port,
                terminal_ids: node.terminal_ids.clone(),
                readiness: active_session_readiness(&node.readiness),
            };
            Some(ActiveSessionSidebarRow {
                node_id,
                parent_id: flat_node.parent_id.map(NodeId::new),
                saved_connection_id: node.saved_connection_id.clone(),
                title: node.title.clone(),
                host: node.endpoint.host.clone(),
                username: node.endpoint.username.clone(),
                port: node.endpoint.port,
                node_view,
                depth: flat_node.depth as usize,
                is_last: flat_node.is_last_child,
                has_children: flat_node_child_counts
                    .get(&flat_node_id)
                    .is_some_and(|count| *count > 0),
                terminal_group: None,
                active_local_session_count: 0,
                standalone_session: None,
                group: None,
            })
        })
        .collect()
}
pub fn append_ssh_targets<'a>(
    targets: &mut Vec<AiTargetCapture<'a>>,
    nodes: &'a HashMap<NodeId, WorkspaceSshNode>,
    router: &NodeRouter,
    sftp_tabs: impl Iterator<Item = &'a NodeId>,
) {
    let allows_sftp = |id: &NodeId| {
        router
            .available_node_ssh_tools(id)
            .is_some_and(|tools| tools.sftp)
    };

    for (node_id, node) in nodes {
        let resolved_connection = router.resolve_connection_now(node_id).ok();
        let sftp_session_id = resolved_connection
            .as_ref()
            .filter(|_| allows_sftp(node_id))
            .and_then(|resolved| resolved.sftp_session_id.clone());
        targets.push(AiTargetCapture::SshNode {
            target: AiSshNodeTargetInput {
                node_id: &node_id.0,
                connection_id: node.saved_connection_id.as_deref(),
                readiness: ai_node_readiness(node),
                host: &node.endpoint.host,
                port: node.endpoint.port,
                username: &node.endpoint.username,
                title: &node.title,
                terminal_ids: &node.terminal_ids,
                sftp_session_id: None,
            },
            sftp_session_id,
        });
    }

    for node_id in sftp_tabs.filter(|id| allows_sftp(id)) {
        let Some(node) = nodes.get(node_id) else {
            continue;
        };
        let Some(sftp_session_id) = router
            .resolve_connection_now(node_id)
            .ok()
            .and_then(|resolved| resolved.sftp_session_id)
        else {
            continue;
        };
        targets.push(AiTargetCapture::Sftp(oxideterm_ai::AiSftpTargetInput {
            node_id: node_id.0.clone(),
            session_id: sftp_session_id,
            connection_id: node.saved_connection_id.clone(),
            host: node.endpoint.host.clone(),
        }));
    }
}
