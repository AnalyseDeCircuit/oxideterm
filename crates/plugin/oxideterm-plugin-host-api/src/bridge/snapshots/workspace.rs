// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Public and capability-gated views must be built independently: a full
//! payload is never a fallback for the metadata-only Host API.
use oxideterm_notification_center::{
    NotificationEntry, NotificationKind, NotificationScope, NotificationSeverity,
    NotificationStatus,
};
use oxideterm_quick_commands::{QuickCommand, QuickCommandCategory};
use oxideterm_theme::{BUILT_IN_THEMES, ThemeTokens};
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc};

/// One cache per plugin workspace. Immutable snapshots may outlive the next delivery.
#[derive(Default)]
pub struct ActivityCache {
    events: Option<(u64, Arc<Vec<Value>>)>,
    notices: Option<(u64, bool, Arc<Value>, Arc<Value>)>,
}

impl ActivityCache {
    pub fn snapshot(
        &mut self,
        state: &oxideterm_notification_center::NotificationCenterState,
    ) -> (Arc<Vec<Value>>, Arc<Value>, Arc<Value>) {
        let log = &state.event_log;
        let n = &state.notifications;
        if self
            .events
            .as_ref()
            .is_none_or(|(version, _)| *version != log.revision)
        {
            self.events = Some((
                log.revision,
                Arc::new(super::native_plugin_event_log_entries(log.entries.iter())),
            ));
        }
        if self
            .notices
            .as_ref()
            .is_none_or(|(version, dnd, ..)| *version != n.revision || *dnd != n.dnd_enabled)
        {
            let summary = native_plugin_notification_summary(
                &n.entries,
                n.unread_count,
                n.unread_critical_count,
                n.dnd_enabled,
            );
            let full = match &self.notices {
                Some((version, _, _, full)) if *version == n.revision => full.clone(),
                _ => Arc::new(native_plugin_notifications_snapshot(&n.entries)),
            };
            self.notices = Some((n.revision, n.dnd_enabled, Arc::new(summary), full));
        }
        let (_, _, summary, full) = self.notices.as_ref().unwrap();
        (
            self.events.as_ref().unwrap().1.clone(),
            summary.clone(),
            full.clone(),
        )
    }
}

/// Projects saved connection configuration without credential or local-path fields.
pub fn native_plugin_saved_connection_snapshot(
    connection: &oxideterm_connections::ConnectionInfo,
) -> Value {
    let proxy_chain = connection
        .proxy_chain
        .iter()
        .map(|hop| {
            json!({
                "host": &hop.host,
                "port": hop.port,
                "username": &hop.username,
                "authType": &hop.auth_type,
                "agentForwarding": hop.agent_forwarding,
                "legacySshCompatibility": hop.legacy_ssh_compatibility,
            })
        })
        .collect::<Vec<_>>();
    let upstream_proxy = match &connection.upstream_proxy {
        oxideterm_connections::SavedUpstreamProxyPolicy::UseGlobal => {
            json!({ "mode": "use_global" })
        }
        oxideterm_connections::SavedUpstreamProxyPolicy::Direct => {
            json!({ "mode": "direct" })
        }
        oxideterm_connections::SavedUpstreamProxyPolicy::Custom { proxy } => json!({
            "mode": "custom",
            "protocol": &proxy.protocol,
            "host": &proxy.host,
            "port": proxy.port,
            "hasAuth": !matches!(
                proxy.auth,
                oxideterm_connections::SavedUpstreamProxyAuth::None
            ),
            "remoteDns": proxy.remote_dns,
        }),
    };
    json!({
        "id": &connection.id,
        "name": oxideterm_ai::sanitize_for_ai(&connection.name),
        "group": connection.group.as_deref().map(oxideterm_ai::sanitize_for_ai),
        "host": &connection.host,
        "port": connection.port,
        "username": &connection.username,
        "authType": &connection.auth_type,
        "proxyChain": proxy_chain,
        "upstreamProxy": upstream_proxy,
        "createdAt": &connection.created_at,
        "lastUsedAt": &connection.last_used_at,
        "color": &connection.color,
        "icon": &connection.icon,
        "tags": &connection.tags,
        "agentForwarding": connection.agent_forwarding,
        "legacySshCompatibility": connection.legacy_ssh_compatibility,
    })
}

/// Exposes notification content only through the capability-gated full snapshot.
pub fn native_plugin_notifications_snapshot(
    entries: &std::collections::VecDeque<Arc<NotificationEntry>>,
) -> Value {
    Value::Array(
        entries
            .iter()
            .map(|entry| {
                let created_at = entry
                    .created_at
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|duration| duration.as_millis() as u64)
                    .unwrap_or_default();
                let scope = match &entry.scope {
                    NotificationScope::Global => json!({ "kind": "global" }),
                    NotificationScope::Node(node_id) => {
                        json!({ "kind": "node", "nodeId": node_id })
                    }
                    NotificationScope::Connection(connection_id) => {
                        json!({ "kind": "connection", "connectionId": connection_id })
                    }
                };
                json!({
                    "id": entry.id,
                    "createdAt": created_at,
                    "kind": format!("{:?}", entry.kind).to_ascii_lowercase(),
                    "severity": format!("{:?}", entry.severity).to_ascii_lowercase(),
                    "status": format!("{:?}", entry.status).to_ascii_lowercase(),
                    "title": &entry.title,
                    "body": &entry.body,
                    "scope": scope,
                })
            })
            .collect(),
    )
}

/// Returns discoverable theme identities without exposing custom theme source payloads.
pub fn native_plugin_available_themes(
    settings: &oxideterm_settings::PersistedSettings,
    active: &str,
) -> Value {
    let mut custom_ids = settings.custom_themes.keys().cloned().collect::<Vec<_>>();
    custom_ids.sort();
    json!({
        "active": active,
        "builtIn": BUILT_IN_THEMES.iter().map(|theme| theme.id).collect::<Vec<_>>(),
        "custom": custom_ids,
    })
}

/// Projects notification state to counts so default access never reveals user-facing content.
pub fn native_plugin_notification_summary(
    entries: &std::collections::VecDeque<Arc<NotificationEntry>>,
    unread_count: u32,
    unread_critical_count: u32,
    dnd_enabled: bool,
) -> Value {
    // Include zero-valued buckets so plugins can consume a stable shape without
    // reconstructing the host's current enum variants.
    let mut by_kind = BTreeMap::from([
        ("agent", 0usize),
        ("connection", 0),
        ("health", 0),
        ("plugin", 0),
        ("security", 0),
        ("transfer", 0),
        ("update", 0),
    ]);
    let mut by_severity = BTreeMap::from([
        ("critical", 0usize),
        ("error", 0),
        ("info", 0),
        ("warning", 0),
    ]);
    let mut by_status = BTreeMap::from([("read", 0usize), ("unread", 0)]);
    for entry in entries {
        let kind = match entry.kind {
            NotificationKind::Connection => "connection",
            NotificationKind::Security => "security",
            NotificationKind::Transfer => "transfer",
            NotificationKind::Update => "update",
            NotificationKind::Health => "health",
            NotificationKind::Plugin => "plugin",
            NotificationKind::Agent => "agent",
        };
        let severity = match entry.severity {
            NotificationSeverity::Info => "info",
            NotificationSeverity::Warning => "warning",
            NotificationSeverity::Error => "error",
            NotificationSeverity::Critical => "critical",
        };
        let status = match entry.status {
            NotificationStatus::Unread => "unread",
            NotificationStatus::Read => "read",
        };
        *by_kind.entry(kind).or_default() += 1;
        *by_severity.entry(severity).or_default() += 1;
        *by_status.entry(status).or_default() += 1;
    }
    json!({
        "total": entries.len(),
        "unread": unread_count,
        "unreadCritical": unread_critical_count,
        "dndEnabled": dnd_enabled,
        "byKind": by_kind,
        "bySeverity": by_severity,
        "byStatus": by_status,
    })
}

/// Exposes command discovery metadata while retaining command text and host patterns in the host.
pub fn native_plugin_quick_command_metadata(
    categories: &[QuickCommandCategory],
    commands: &[QuickCommand],
) -> Value {
    json!({
        "categories": categories.iter().map(|category| json!({
            "id": category.id,
            "name": category.name,
            "icon": category.icon,
        })).collect::<Vec<_>>(),
        "commands": commands.iter().map(|command| json!({
            "id": command.id,
            "name": command.name,
            "category": command.category,
            "hasDescription": command.description.as_ref().is_some_and(|value| !value.is_empty()),
            "hostRestricted": !command.availability.host_patterns.is_empty(),
        })).collect::<Vec<_>>(),
    })
}

/// Serializes the effective token object so plugins see the same palette and layout values as GPUI.
pub fn native_plugin_theme_tokens_snapshot(tokens: &ThemeTokens, theme_name: &str) -> Value {
    let mut value = serde_json::to_value(tokens).unwrap_or_else(|_| json!({}));
    if let Some(object) = value.as_object_mut() {
        object.insert("name".to_string(), json!(theme_name));
    }
    value
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use oxideterm_connections::{
        AuthType, ConnectionInfo, ProxyHopInfo, SavedUpstreamProxyAuth, SavedUpstreamProxyConfig,
        SavedUpstreamProxyPolicy, SavedUpstreamProxyProtocol,
    };
    use oxideterm_notification_center::NotificationScope;
    use oxideterm_quick_commands::QuickCommandIcon;

    use super::*;

    #[test]
    fn saved_connection_snapshot_omits_secret_refs_paths_and_commands() {
        let connection = ConnectionInfo {
            totp_credential_id: None,
            empty_password: false,
            id: "saved-1".to_string(),
            name: "Production".to_string(),
            group: Some("Servers".to_string()),
            notes: None,
            host: "example.test".to_string(),
            port: 22,
            username: "operator".to_string(),
            shared_credential_id: None,
            auth_type: AuthType::Key,
            key_path: Some("/private/id_ed25519".to_string()),
            cert_path: Some("/private/id_ed25519-cert.pub".to_string()),
            managed_key_id: Some("managed-secret-ref".to_string()),
            managed_key_name: Some("Managed key".to_string()),
            gssapi_authentication: false,
            gssapi_server_identity: None,
            gssapi_delegate_credentials: false,
            proxy_chain: vec![ProxyHopInfo {
                saved_connection_id: None,
                totp_credential_id: None,
                empty_password: false,
                host: "jump.example.test".to_string(),
                port: 22,
                username: "jump-user".to_string(),
                shared_credential_id: None,
                auth_type: AuthType::Key,
                key_path: Some("/private/jump-key".to_string()),
                cert_path: None,
                managed_key_id: Some("jump-secret-ref".to_string()),
                managed_key_name: None,
                gssapi_authentication: false,
                gssapi_server_identity: None,
                gssapi_delegate_credentials: false,
                agent_forwarding: false,
                identity_agent: Some("/private/jump-agent.sock".to_string()),
                agent_forwarding_socket: None,
                legacy_ssh_compatibility: false,
                ssh_algorithms: oxideterm_connections::SshAlgorithmPreferences::default(),
            }],
            upstream_proxy: SavedUpstreamProxyPolicy::Custom {
                proxy: SavedUpstreamProxyConfig {
                    protocol: SavedUpstreamProxyProtocol::Socks5,
                    host: "proxy.example.test".to_string(),
                    port: 1080,
                    auth: SavedUpstreamProxyAuth::Password {
                        username: "proxy-user".to_string(),
                        keychain_id: Some("proxy-secret-ref".to_string()),
                        plaintext_password: None,
                    },
                    remote_dns: true,
                    no_proxy: "internal.example.test".to_string(),
                },
            },
            created_at: "2026-07-22T00:00:00Z".to_string(),
            last_used_at: None,
            color: None,
            icon_background_color: None,
            icon: None,
            tags: vec!["production".to_string()],
            agent_forwarding: false,
            identity_agent: Some("/private/agent.sock".to_string()),
            agent_forwarding_socket: Some("/private/forward-agent.sock".to_string()),
            legacy_ssh_compatibility: false,
            ssh_algorithms: oxideterm_connections::SshAlgorithmPreferences::default(),
            post_connect_command: Some("export TOKEN=private".to_string()),
            default_project_directory: None,
            pre_connect_command: Some("export TOKEN=private".to_string()),
        };

        let serialized = native_plugin_saved_connection_snapshot(&connection).to_string();
        for private_value in [
            "/private/id_ed25519",
            "/private/id_ed25519-cert.pub",
            "managed-secret-ref",
            "/private/jump-key",
            "/private/jump-agent.sock",
            "jump-secret-ref",
            "/private/agent.sock",
            "/private/forward-agent.sock",
            "proxy-secret-ref",
            "internal.example.test",
            "export TOKEN=private",
        ] {
            assert!(!serialized.contains(private_value));
        }
        assert!(serialized.contains("jump.example.test"));
        assert!(serialized.contains("proxy.example.test"));
        assert!(serialized.contains("\"hasAuth\":true"));
    }

    #[test]
    fn notification_summary_counts_entries_without_exposing_content() {
        let entries = VecDeque::from([std::sync::Arc::new(NotificationEntry {
            id: 1,
            created_at: std::time::UNIX_EPOCH,
            kind: NotificationKind::Security,
            severity: NotificationSeverity::Critical,
            title: "private notification title".to_string(),
            body: Some("private notification body".to_string()),
            status: NotificationStatus::Unread,
            scope: NotificationScope::Node("private-node".to_string()),
            dedupe_key: Some("private-dedupe".to_string()),
        })]);

        let summary = native_plugin_notification_summary(&entries, 1, 1, false);
        assert_eq!(summary["total"], 1);
        assert_eq!(summary["byKind"]["security"], 1);
        assert_eq!(summary["byKind"]["connection"], 0);
        assert_eq!(summary["bySeverity"]["critical"], 1);
        assert_eq!(summary["byStatus"]["unread"], 1);
        let serialized = summary.to_string();
        for private_value in [
            "private notification title",
            "private notification body",
            "private-node",
            "private-dedupe",
        ] {
            assert!(!serialized.contains(private_value));
        }
    }

    #[test]
    fn quick_command_metadata_retains_discovery_fields_without_executable_content() {
        let categories = vec![QuickCommandCategory {
            id: "ops".to_string(),
            name: "Operations".to_string(),
            icon: QuickCommandIcon::Server,
            icon_color: None,
            sort_order: 0,
        }];
        let commands = vec![QuickCommand {
            id: "restart".to_string(),
            name: "Restart service".to_string(),
            command: "private executable command".to_string(),
            category: "ops".to_string(),
            description: Some("Restarts the service".to_string()),
            parameters: Vec::new(),
            availability: oxideterm_quick_commands::QuickCommandAvailability {
                protocols: Vec::new(),
                host_patterns: vec!["private-host-*".to_string()],
                ..oxideterm_quick_commands::QuickCommandAvailability::default()
            },
            confirmation: oxideterm_quick_commands::QuickCommandConfirmationPolicy::Inherit,
            send_enter: true,
            sort_order: 0,
            created_at: 1,
            updated_at: 2,
        }];

        let metadata = native_plugin_quick_command_metadata(&categories, &commands);
        assert_eq!(metadata["categories"][0]["icon"], "server");
        assert_eq!(metadata["commands"][0]["hasDescription"], true);
        assert_eq!(metadata["commands"][0]["hostRestricted"], true);
        let command = &metadata["commands"][0];
        assert!(command.get("command").is_none());
        assert!(command.get("description").is_none());
        assert!(command.get("hostPattern").is_none());
        let serialized = metadata.to_string();
        assert!(!serialized.contains("private executable command"));
        assert!(!serialized.contains("private-host-*"));
    }

    #[test]
    fn theme_token_snapshot_contains_every_stable_token_group() {
        let tokens = oxideterm_theme::default_tokens();
        let snapshot = native_plugin_theme_tokens_snapshot(&tokens, "default");

        assert_eq!(snapshot["name"], "default");
        for group in [
            "terminal", "ui", "metrics", "radii", "spacing", "density", "motion",
        ] {
            assert!(snapshot.get(group).is_some(), "missing theme group {group}");
        }
        assert_eq!(
            snapshot["terminal"]["background"],
            tokens.terminal.background
        );
        assert_eq!(
            snapshot["metrics"]["titlebarHeight"],
            tokens.metrics.titlebar_height
        );
        assert_eq!(snapshot["density"], "comfortable");
    }
}
