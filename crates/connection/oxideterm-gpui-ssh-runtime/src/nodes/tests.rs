// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_ssh::{ConnectionPoolConfig, SshConnectionRegistry};
use std::collections::HashSet;

#[test]
fn workspace_ssh_node_keeps_only_non_secret_endpoint_metadata() {
    let config = SshConfig::password(
        "runtime.example.test",
        2202,
        "operator",
        "node-secret-sentinel",
    );
    let node = WorkspaceSshNode::new(
        None,
        &config,
        "Runtime".to_string(),
        Vec::new(),
        NodeReadiness::Disconnected,
    );

    assert_eq!(node.endpoint.host, "runtime.example.test");
    assert_eq!(node.endpoint.port, 2202);
    assert_eq!(node.endpoint.username, "operator");
    // Debug output represents the UI projection and must never retain auth material.
    assert!(!format!("{node:?}").contains("node-secret-sentinel"));
}
#[test]
fn ssh_root_node_allocator_skips_restored_node_ids() {
    let occupied_node_ids = HashSet::from([
        NodeId::new("ssh-1"),
        NodeId::new("ssh-2"),
        NodeId::new("direct-restored"),
    ]);
    let mut next_sequence = 1;

    let node_id = next_available_ssh_root_node_id(&mut next_sequence, |node_id| {
        occupied_node_ids.contains(node_id)
    });

    assert_eq!(node_id, NodeId::new("ssh-3"));
    assert_eq!(next_sequence, 4);
}

#[test]
fn reused_ssh_node_accepts_a_saved_owner_without_replacing_it() {
    let mut node = WorkspaceSshNode::new(
        None,
        &SshConfig::default(),
        "lipsc@100.118.61.75".to_string(),
        vec![TerminalSessionId(1)],
        NodeReadiness::Ready,
    );

    assert!(attach_saved_owner_to_reused_ssh_node(&mut node, "home-100"));
    assert_eq!(node.saved_connection_id.as_deref(), Some("home-100"));
    assert!(!attach_saved_owner_to_reused_ssh_node(
        &mut node,
        "other-owner"
    ));
    assert_eq!(node.saved_connection_id.as_deref(), Some("home-100"));
}

#[test]
fn indexed_saved_lookup_requires_current_owner_route_and_negotiation_policy() {
    let router = NodeRouter::new(SshConnectionRegistry::new(ConnectionPoolConfig::default()));
    let node_id = NodeId::new("saved-node");
    let requested = SshConfig::password("shared.example.com", 22, "ops", "new-secret");
    router.upsert_node_with_origin(
        node_id.clone(),
        SshConfig::password("shared.example.com", 22, "ops", "runtime-secret"),
        NodeOrigin::Restored {
            saved_connection_id: "saved-a".to_string(),
        },
    );
    let node = WorkspaceSshNode::new(
        Some("saved-a".to_string()),
        &requested,
        "Saved A".to_string(),
        Vec::new(),
        NodeReadiness::Ready,
    );
    let mut ssh_nodes = HashMap::from([(node_id.clone(), node)]);
    let saved_ssh_nodes = HashMap::from([
        ("saved-a".to_string(), node_id.clone()),
        ("saved-b".to_string(), node_id.clone()),
    ]);

    assert_eq!(
        reusable_indexed_saved_node_for_config(
            &saved_ssh_nodes,
            &ssh_nodes,
            &router,
            "saved-a",
            &requested,
        ),
        Some(node_id.clone())
    );
    assert_eq!(
        reusable_indexed_saved_node_for_config(
            &saved_ssh_nodes,
            &ssh_nodes,
            &router,
            "saved-b",
            &requested,
        ),
        None
    );

    let mut changed_legacy_policy = requested.clone();
    changed_legacy_policy.legacy_ssh_compatibility = true;
    let mut changed_algorithms = requested.clone();
    changed_algorithms.ssh_algorithms.mac = vec!["hmac-sha1".to_string()];
    for config in [changed_legacy_policy, changed_algorithms] {
        assert_eq!(
            reusable_indexed_saved_node_for_config(
                &saved_ssh_nodes,
                &ssh_nodes,
                &router,
                "saved-a",
                &config,
            ),
            None,
        );
    }

    router
        .update_node_origin(
            &node_id,
            NodeOrigin::Restored {
                saved_connection_id: "saved-b".to_string(),
            },
        )
        .unwrap();
    for owner in ["saved-a", "saved-b"] {
        assert_eq!(
            reusable_indexed_saved_node_for_config(
                &saved_ssh_nodes,
                &ssh_nodes,
                &router,
                owner,
                &requested,
            ),
            None,
            "mismatched runtime and workspace owners: {owner}",
        );
    }
    ssh_nodes.get_mut(&node_id).unwrap().saved_connection_id = Some("saved-b".to_string());
    assert_eq!(
        reusable_indexed_saved_node_for_config(
            &saved_ssh_nodes,
            &ssh_nodes,
            &router,
            "saved-b",
            &requested,
        ),
        Some(node_id),
    );

    let stale_config = SshConfig::password("changed.example.com", 22, "ops", "new-secret");
    assert_eq!(
        reusable_indexed_saved_node_for_config(
            &saved_ssh_nodes,
            &ssh_nodes,
            &router,
            "saved-b",
            &stale_config,
        ),
        None
    );
}
