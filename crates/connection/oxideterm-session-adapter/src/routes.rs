// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Saved route identity and credential refresh. A profile key alone is never
//! sufficient to select a live node or replace its authentication owner.

use oxideterm_connections::SshChannelStrategy;
use oxideterm_ssh::{NodeId, NodeReadiness, NodeRouter, ProxyHopConfig, SshConfig};

pub fn should_use_dedicated_terminal_connection(
    allow_dedicated_connection: bool,
    saved_policy: Option<bool>,
    manual_node_policy: bool,
    channel_strategy: SshChannelStrategy,
) -> bool {
    // Initial tabs and reconnect remounts must consume the node connection that
    // was just authenticated. Only explicit additional terminals may isolate.
    allow_dedicated_connection
        && (channel_strategy.requires_dedicated_consumers()
            || saved_policy.unwrap_or(manual_node_policy))
}
pub type SshRouteEndpoint<'a> = (&'a str, u16, &'a str);

pub fn saved_node_route_matches_endpoints(
    node_router: &NodeRouter,
    node_id: &NodeId,
    proxy_hops: &[SshRouteEndpoint<'_>],
    target: SshRouteEndpoint<'_>,
) -> bool {
    let Ok(path) = node_router.path_to_node(node_id) else {
        return false;
    };
    if path.len() != proxy_hops.len() + 1 {
        return false;
    }

    // A saved-connection index is reusable only while every routed endpoint
    // still matches the current saved profile. Authentication and host-key
    // overrides may change without changing which remote node the path owns.
    path.iter()
        .zip(proxy_hops.iter().copied().chain(std::iter::once(target)))
        .all(
            |(node_id, (expected_host, expected_port, expected_username))| {
                let Some(actual) = node_router.node_metadata(node_id) else {
                    return false;
                };
                actual.host == expected_host
                    && actual.port == expected_port
                    && actual.username == expected_username
            },
        )
}

pub fn saved_node_can_refresh_credentials(node_router: &NodeRouter, node_id: &NodeId) -> bool {
    node_router.node_state(node_id).is_ok_and(|node| {
        matches!(
            node.state.readiness,
            NodeReadiness::Disconnected | NodeReadiness::Error
        )
    })
}

fn copy_host_key_policy(config: &mut SshConfig, requested: &SshConfig) {
    config.strict_host_key_checking = requested.strict_host_key_checking;
    config.trust_host_key = requested.trust_host_key;
    config
        .expected_host_key_fingerprint
        .clone_from(&requested.expected_host_key_fingerprint);
    config
        .host_key_replacement
        .clone_from(&requested.host_key_replacement);
}

fn saved_node_matches_transport_policy(
    node_router: &NodeRouter,
    node_id: &NodeId,
    requested: &SshConfig,
) -> bool {
    let Some(mut node) = node_router.node_runtime_snapshot(node_id) else {
        return false;
    };
    if saved_node_can_refresh_credentials(node_router, node_id) {
        // This logical node will run a fresh handshake under the user's current trust policy.
        copy_host_key_policy(&mut node.config, requested);
        node.config.shell_login.clone_from(&requested.shell_login);
        // Compare the handshake the offline node would actually run. A bound transport
        // or shared credential must still match its original authentication owner.
        if node.connection_id.is_none()
            && node.config.auth.shared_login_credential().is_none()
            && requested.auth.shared_login_credential().is_none()
        {
            node.config.auth.clone_from(&requested.auth);
        }
    }
    // ProxyExpansion applies the upstream proxy only to the root transport.
    // Restored routes may also carry it on descendants.
    if node.parent_id.is_some()
        && node.config.upstream_proxy.is_none()
        && requested.upstream_proxy.is_some()
    {
        let mut child = requested.clone();
        child.upstream_proxy = None;
        return node.config.connection_key() == child.connection_key();
    }
    node.config.connection_key() == requested.connection_key()
}

pub fn saved_node_route_matches_config(
    node_router: &NodeRouter,
    node_id: &NodeId,
    requested_config: &SshConfig,
) -> bool {
    let mut requested_target = requested_config.clone();
    let hops = requested_target.proxy_chain.take().unwrap_or_default();
    if !saved_node_matches_transport_policy(node_router, node_id, &requested_target) {
        return false;
    }
    let Ok(path) = node_router.path_to_node(node_id) else {
        return false;
    };
    // Materialized nodes carry one hop each, not the original embedded chain.
    // Compare each hop's policy as well as the route's endpoint identities.
    if path.len() != hops.len() + 1
        || !path.iter().zip(hops).all(|(id, hop)| {
            saved_node_matches_transport_policy(
                node_router,
                id,
                &ssh_config_from_proxy_hop(hop, requested_config),
            )
        })
    {
        return false;
    }
    let proxy_hops = requested_config
        .proxy_chain
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|hop| (hop.host.as_str(), hop.port, hop.username.as_str()))
        .collect::<Vec<_>>();
    saved_node_route_matches_endpoints(
        node_router,
        node_id,
        &proxy_hops,
        (
            requested_config.host.as_str(),
            requested_config.port,
            requested_config.username.as_str(),
        ),
    )
}

pub fn saved_connection_proxy_route<'a>(
    store: &'a oxideterm_connections::ConnectionStore,
    connection: &'a oxideterm_connections::SavedConnection,
) -> Option<Vec<(SshRouteEndpoint<'a>, &'a oxideterm_connections::SavedAuth)>> {
    if !connection.proxy_chain.is_empty() {
        return Some(
            connection
                .proxy_chain
                .iter()
                .map(|hop| {
                    (
                        (hop.host.as_str(), hop.port, hop.username.as_str()),
                        &hop.auth,
                    )
                })
                .collect(),
        );
    }
    let Some(jump_id) = connection.options.jump_host.as_deref() else {
        return Some(Vec::new());
    };
    if jump_id == connection.id {
        return None;
    }
    let jump = store.get(jump_id)?;
    Some(vec![(
        (jump.host.as_str(), jump.port, jump.username.as_str()),
        &jump.auth,
    )])
}

pub fn saved_node_owner_matches_connection(
    node_router: &NodeRouter,
    node_id: &NodeId,
    saved_connection_id: &str,
) -> bool {
    node_router
        .node_metadata(node_id)
        .is_some_and(|snapshot| snapshot.origin.saved_connection_id() == Some(saved_connection_id))
}

/// The connection worker reads the router's config when it actually needs it.
pub fn refresh_saved_node_for_connect(
    node_router: &NodeRouter,
    node_id: &NodeId,
    accepted_config: &SshConfig,
) -> Option<()> {
    if let Some(hops) = accepted_config
        .proxy_chain
        .as_ref()
        .filter(|hops| !hops.is_empty())
    {
        let path = node_router.path_to_node(node_id).ok()?;
        if path.len() != hops.len() + 1 {
            return None;
        }
        for (id, hop) in path.iter().zip(hops) {
            refresh_saved_node_credentials(
                node_router,
                id,
                &ssh_config_from_proxy_hop(hop.clone(), accepted_config),
            )?;
        }
    }
    refresh_saved_node_credentials(node_router, node_id, accepted_config)
}

fn refresh_saved_node_credentials(
    node_router: &NodeRouter,
    node_id: &NodeId,
    requested: &SshConfig,
) -> Option<()> {
    if !saved_node_can_refresh_credentials(node_router, node_id) {
        // A live connection retains its authentication owner, including on a second tab.
        return node_router.contains_node(node_id).then_some(());
    }
    let runtime_snapshot = node_router.node_runtime_snapshot(node_id)?;
    let mut config = runtime_snapshot.config;
    // An offline hop owns its own credentials; refresh them before the worker clones its config.
    config.auth = requested.auth.clone();
    config.totp = requested.totp.clone();
    config.shell_login.clone_from(&requested.shell_login);
    config
        .post_connect_command
        .clone_from(&requested.post_connect_command);
    config
        .pre_connect_command
        .clone_from(&requested.pre_connect_command);
    config.disable_remote_env_detection = requested.disable_remote_env_detection;
    config.pre_connect_completed = requested.pre_connect_completed;
    config.saved_open_identity = requested.saved_open_identity;
    config
        .direct_preflight
        .clone_from(&requested.direct_preflight);
    copy_host_key_policy(&mut config, requested);
    node_router.upsert_node_with_origin(node_id.clone(), config, runtime_snapshot.origin);
    Some(())
}

pub fn reusable_direct_root_node_for_saved_config(
    node_router: &NodeRouter,
    config: &SshConfig,
    saved_connection_id: &str,
) -> Option<NodeId> {
    // Physical pooling stays registry-owned; one saved profile must not borrow another profile's
    // logical node and terminal consumers merely because their transport endpoints are equal.
    node_router.root_node_ids().into_iter().find(|id| {
        node_router.node_metadata(id).is_some_and(|node| {
            node.depth == 0
                && node.host == config.host
                && node.port == config.port
                && node.username == config.username
                && node
                    .origin
                    .saved_connection_id()
                    .is_none_or(|owner| owner == saved_connection_id)
        }) && saved_node_matches_transport_policy(node_router, id, config)
    })
}

pub fn ssh_config_from_proxy_hop(hop: ProxyHopConfig, target: &SshConfig) -> SshConfig {
    let ProxyHopConfig {
        totp,
        host,
        port,
        username,
        auth,
        agent_forwarding,
        identity_agent,
        agent_forwarding_socket,
        legacy_ssh_compatibility,
        ssh_algorithms,
        strict_host_key_checking,
        trust_host_key,
        expected_host_key_fingerprint,
    } = hop;
    SshConfig {
        totp,
        host,
        port,
        username,
        auth,
        timeout_secs: target.timeout_secs,
        upstream_proxy: target.upstream_proxy.clone(),
        proxy_chain: None,
        agent_forwarding,
        identity_agent,
        agent_forwarding_socket,
        legacy_ssh_compatibility,
        ssh_algorithms,
        strict_host_key_checking,
        trust_host_key,
        expected_host_key_fingerprint,
        disable_remote_env_detection: target.disable_remote_env_detection,
        ..SshConfig::default()
    }
}

#[cfg(test)]
mod tests;
