// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_ssh::{
    AuthMethod, ConnectionConsumer, ConnectionPoolConfig, ConnectionState, NodeOrigin,
    SshConnectionRegistry,
};
use std::sync::Arc;

#[test]
fn proxy_hop_conversion_moves_auth_and_preserves_transport_options() {
    let connect_timeout_seconds = 180;
    let config = ssh_config_from_proxy_hop(
        ProxyHopConfig {
            totp: None,
            host: "jump.example.com".to_string(),
            port: 2202,
            username: "operator".to_string(),
            auth: AuthMethod::password("runtime-secret"),
            agent_forwarding: true,
            identity_agent: Some("/tmp/identity-agent.sock".to_string()),
            agent_forwarding_socket: Some("/tmp/forward-agent.sock".to_string()),
            legacy_ssh_compatibility: true,
            ssh_algorithms: oxideterm_connections::SshAlgorithmPreferences::default(),
            strict_host_key_checking: true,
            trust_host_key: Some(false),
            expected_host_key_fingerprint: Some("SHA256:test".to_string()),
        },
        &SshConfig {
            timeout_secs: connect_timeout_seconds,
            ..SshConfig::default()
        },
    );

    assert_eq!(config.host, "jump.example.com");
    assert_eq!(config.port, 2202);
    assert_eq!(config.username, "operator");
    assert_eq!(config.timeout_secs, connect_timeout_seconds);
    assert!(config.agent_forwarding);
    assert_eq!(
        config.identity_agent.as_deref(),
        Some("/tmp/identity-agent.sock")
    );
    assert_eq!(
        config.agent_forwarding_socket.as_deref(),
        Some("/tmp/forward-agent.sock")
    );
    assert!(config.legacy_ssh_compatibility);
    assert!(config.strict_host_key_checking);
    assert_eq!(config.trust_host_key, Some(false));
    assert_eq!(
        config.expected_host_key_fingerprint.as_deref(),
        Some("SHA256:test")
    );
    match config.auth {
        AuthMethod::Password { password, .. } => {
            assert_eq!(password.as_str(), "runtime-secret");
        }
        _ => panic!("proxy hop password authentication was not preserved"),
    }
}

#[test]
fn dedicated_policy_applies_only_to_explicit_additional_terminals() {
    assert!(!should_use_dedicated_terminal_connection(
        false,
        Some(true),
        true,
        SshChannelStrategy::DedicatedPerConsumer,
    ));
    assert!(should_use_dedicated_terminal_connection(
        true,
        Some(true),
        false,
        SshChannelStrategy::Multiplexed,
    ));
    assert!(should_use_dedicated_terminal_connection(
        true,
        None,
        true,
        SshChannelStrategy::Multiplexed,
    ));
    assert!(!should_use_dedicated_terminal_connection(
        true,
        Some(false),
        true,
        SshChannelStrategy::Multiplexed,
    ));
    assert!(should_use_dedicated_terminal_connection(
        true,
        Some(false),
        false,
        SshChannelStrategy::DedicatedPerConsumer,
    ));
}

#[test]
fn saved_node_reconnect_uses_credentials_entered_after_restore() {
    for accept_new_host_key in [false, true] {
        let router = NodeRouter::new(SshConnectionRegistry::new(ConnectionPoolConfig::default()));
        let node_id = NodeId::new("restored-node");
        let restored = SshConfig {
            auth: AuthMethod::password_prompt(),
            ..SshConfig::password("target.example.com", 22, "ops", "")
        };
        router.upsert_node_with_origin(
            node_id.clone(),
            restored,
            NodeOrigin::Restored {
                saved_connection_id: "saved-a".to_string(),
            },
        );
        let mut entered =
            SshConfig::password("target.example.com", 22, "ops", "entered-test-secret");
        if accept_new_host_key {
            entered.strict_host_key_checking = true;
            entered.trust_host_key = Some(true);
            entered.expected_host_key_fingerprint = Some("SHA256:accepted-test-key".to_string());
        }
        assert!(saved_node_route_matches_config(&router, &node_id, &entered));
        let launched = updated_saved_node_config_for_connect(&router, &node_id, &entered).unwrap();
        assert_eq!(
            launched.expected_host_key_fingerprint.as_deref(),
            accept_new_host_key.then_some("SHA256:accepted-test-key")
        );
        assert_eq!(
            launched.auth,
            AuthMethod::password("entered-test-secret"),
            "the first transport must receive the entered password: accept_new_host_key={accept_new_host_key}",
        );
        let owner = router.node_runtime_snapshot(&node_id).unwrap();
        assert_eq!(
            owner.config.auth,
            AuthMethod::password("entered-test-secret")
        );
        assert_eq!(owner.origin.saved_connection_id(), Some("saved-a"));
    }
}

#[test]
fn saved_node_in_use_retains_its_current_authentication_owner() {
    for state in [ConnectionState::Active, ConnectionState::Connecting] {
        let registry = SshConnectionRegistry::new(ConnectionPoolConfig::default());
        let router = NodeRouter::new(registry.clone());
        let node_id = NodeId::new("shared-node");
        let current = SshConfig::password("target.example.com", 22, "ops", "active-test-secret");
        let handle = registry.acquire(
            current.clone(),
            ConnectionConsumer::NodeRouter(node_id.0.clone()),
        );
        let physical = Arc::new(());
        handle.set_physical(physical.clone());
        registry.mark_state(handle.connection_id(), state).unwrap();
        router.upsert_node_with_origin(
            node_id.clone(),
            current,
            NodeOrigin::Restored {
                saved_connection_id: "saved-a".to_string(),
            },
        );
        router
            .bind_connection(&node_id, handle.connection_id().to_string())
            .unwrap();
        let entered = SshConfig::password("target.example.com", 22, "ops", "entered-test-secret");
        let config = updated_saved_node_config_for_connect(&router, &node_id, &entered).unwrap();
        assert_eq!(config.auth, AuthMethod::password("active-test-secret"));
        assert_eq!(
            router.node_runtime_snapshot(&node_id).unwrap().config.auth,
            AuthMethod::password("active-test-secret")
        );
        assert!(Arc::ptr_eq(&handle.physical::<()>().unwrap(), &physical));
    }
}

#[test]
fn saved_node_route_rejects_a_different_proxy_chain() {
    let registry = SshConnectionRegistry::default();
    let router = NodeRouter::new(registry.clone());
    let jump_config = SshConfig {
        strict_host_key_checking: true,
        ..SshConfig::password("old-jump.example.com", 22, "ops", "pw")
    };
    let expansion = router
        .expand_manual_preset(
            "saved-a",
            vec![jump_config],
            SshConfig::password("target.example.com", 22, "ops", "pw"),
        )
        .unwrap();
    let mut requested = SshConfig {
        proxy_chain: Some(vec![ProxyHopConfig {
            totp: None,
            host: "old-jump.example.com".to_string(),
            port: 22,
            username: "ops".to_string(),
            auth: AuthMethod::password("pw"),
            agent_forwarding: false,
            identity_agent: None,
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: oxideterm_connections::SshAlgorithmPreferences::default(),
            strict_host_key_checking: true,
            trust_host_key: None,
            expected_host_key_fingerprint: None,
        }]),
        ..SshConfig::password("target.example.com", 22, "ops", "pw")
    };

    assert!(saved_node_route_matches_config(
        &router,
        &expansion.target_node_id,
        &requested,
    ));
    let hop_id = &expansion.path_node_ids[0];
    let hop = &mut requested.proxy_chain.as_mut().unwrap()[0];
    hop.trust_host_key = Some(false);
    hop.expected_host_key_fingerprint = Some("SHA256:accepted-jump".into());
    assert!(saved_node_route_matches_config(
        &router,
        &expansion.target_node_id,
        &requested
    ));
    updated_saved_node_config_for_connect(&router, &expansion.target_node_id, &requested).unwrap();
    let approved = router.node_runtime_snapshot(hop_id).unwrap().config;
    assert_eq!(
        approved.expected_host_key_fingerprint.as_deref(),
        Some("SHA256:accepted-jump")
    );
    let active = registry.acquire(approved, ConnectionConsumer::NodeRouter(hop_id.0.clone()));
    active.set_physical(Arc::new(()));
    registry.mark_state(active.connection_id(), ConnectionState::Active);
    router
        .bind_connection(hop_id, active.connection_id())
        .unwrap();
    requested.proxy_chain.as_mut().unwrap()[0].expected_host_key_fingerprint =
        Some("SHA256:different-jump".into());
    assert!(!saved_node_route_matches_config(
        &router,
        &expansion.target_node_id,
        &requested
    ));
    requested.proxy_chain.as_mut().unwrap()[0].expected_host_key_fingerprint =
        Some("SHA256:accepted-jump".into());
    requested.proxy_chain.as_mut().unwrap()[0].legacy_ssh_compatibility = true;
    assert!(!saved_node_route_matches_config(
        &router,
        &expansion.target_node_id,
        &requested
    ));
    requested.proxy_chain.as_mut().unwrap()[0].legacy_ssh_compatibility = false;
    requested.proxy_chain.as_mut().unwrap()[0].host = "new-jump.example.com".into();
    assert!(!saved_node_route_matches_config(
        &router,
        &expansion.target_node_id,
        &requested,
    ));
}

#[test]
fn direct_root_reuse_accepts_unowned_nodes_and_rejects_foreign_saved_owners() {
    for (origin, foreign_owner_allowed) in [
        (
            NodeOrigin::Restored {
                saved_connection_id: "saved-a".to_string(),
            },
            false,
        ),
        (NodeOrigin::Direct, true),
    ] {
        let router = NodeRouter::new(SshConnectionRegistry::new(ConnectionPoolConfig::default()));
        let node_id = NodeId::new("saved-node");
        let requested = SshConfig::password("shared.example.com", 22, "ops", "pw");
        router.upsert_node_with_origin(node_id.clone(), requested.clone(), origin);

        assert_eq!(
            reusable_direct_root_node_for_saved_config(&router, &requested, "saved-a"),
            Some(node_id.clone()),
        );
        assert_eq!(
            reusable_direct_root_node_for_saved_config(&router, &requested, "saved-b"),
            foreign_owner_allowed.then_some(node_id),
        );
    }
}
