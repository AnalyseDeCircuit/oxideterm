// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::runtime::{connection_fields, ssh_terminal_command};
use super::*;

#[test]
fn connection_fields_follow_installed_schema_without_exposing_unknown_slots() {
    let schema = serde_json::from_value(serde_json::json!({
        "controls": [{"kind":"text","id":"host"}, {"kind":"markdown","id":"help"}],
        "sections": [{"id":"auth","controls":[{"kind":"row","children":[
            {"kind":"password","id":"token"}, {"kind":"checkbox","id":"tls"}
        ]}]}]
    }))
    .unwrap();
    assert_eq!(
        connection_fields(&schema),
        [
            ("root/host".into(), false),
            ("auth/token".into(), true),
            ("auth/tls".into(), false)
        ]
        .into()
    );
}

#[test]
fn ssh_connection_arguments_remain_literal_and_cannot_edit_the_command_line() {
    let request = serde_json::json!({"shell":"posix","nodeId":"node-one","argv":["tool","a b","it's; $(touch bad)",""]});
    let (node, command) = ssh_terminal_command(&request).unwrap();
    assert_eq!(node.0, "node-one");
    assert_eq!(command, "'tool' 'a b' 'it'\\''s; $(touch bad)' ''");
    for argument in ["\n", "\r", "\0", "\u{1b}", "\u{f}", "\t"] {
        let mut invalid = request.clone();
        invalid["argv"][1] = serde_json::json!(argument);
        assert!(ssh_terminal_command(&invalid).is_none(), "{argument:?}");
    }
    let mut unsupported = request;
    unsupported["shell"] = serde_json::json!("powershell");
    assert!(ssh_terminal_command(&unsupported).is_none());
}

#[test]
fn connection_views_route_by_instance_and_stop_with_the_provider() {
    let mut connections = PluginConnections::default();
    for (id, plugin) in [
        ("one", "provider"),
        ("two", "provider"),
        ("other", "another-provider"),
    ] {
        connections.sessions.insert(
            id.into(),
            PluginConnectionSession {
                plugin_id: plugin.into(),
                profile_id: "same-saved-profile".into(),
                definition: None,
                schema: None,
                localized_schema: std::cell::RefCell::new(None),
                started: true,
                cancel: tokio_util::sync::CancellationToken::new(),
                status: "connected",
                terminal: None,
                tab: TabId(1),
            },
        );
    }
    let update = |plugin: &str, instance: &str, value: &str| {
        plugin_runtime::PluginOutboundMessage::RegisterContribution {
            registration: plugin_runtime::PluginRegistration {
                registration_id: instance.into(),
                plugin_id: plugin.into(),
                kind: plugin_runtime::PluginRegistrationKind::Tab,
                metadata: serde_json::json!({"connectionId":instance,"schema":{"controls":[{"kind":"text","id":"message","value":value}]}}),
            },
        }
    };
    connections
        .apply_message("provider", &update("provider", "one", "first message"))
        .unwrap()
        .unwrap();
    connections
        .apply_message("provider", &update("provider", "two", "second message"))
        .unwrap()
        .unwrap();
    assert_eq!(
        connections.sessions["one"]
            .schema
            .as_ref()
            .unwrap()
            .controls[0]
            .value,
        Some(serde_json::json!("first message"))
    );
    assert_eq!(
        connections.sessions["two"]
            .schema
            .as_ref()
            .unwrap()
            .controls[0]
            .value,
        Some(serde_json::json!("second message"))
    );
    let cached_first = connections.sessions["one"]
        .localized_schema(oxideterm_i18n::Locale::En)
        .unwrap();
    let cached_second = connections.sessions["one"]
        .localized_schema(oxideterm_i18n::Locale::En)
        .unwrap();
    assert!(Arc::ptr_eq(&cached_first, &cached_second));
    let locale_switched = connections.sessions["one"]
        .localized_schema(oxideterm_i18n::Locale::ZhCn)
        .unwrap();
    assert!(!Arc::ptr_eq(&cached_first, &locale_switched));
    connections
        .apply_message("provider", &update("provider", "one", "updated message"))
        .unwrap()
        .unwrap();
    let refreshed = connections.sessions["one"]
        .localized_schema(oxideterm_i18n::Locale::ZhCn)
        .unwrap();
    assert!(!Arc::ptr_eq(&locale_switched, &refreshed));
    assert_eq!(
        refreshed.controls[0].value,
        Some(serde_json::json!("updated message"))
    );
    assert_eq!(
        connections
            .apply_message("provider", &update("provider", "other", "wrong owner"))
            .unwrap(),
        Err("Invalid connection view owner".into())
    );
    assert!(connections.sessions["other"].schema.is_none());
    connections.sessions.remove("one");
    connections
        .apply_message("provider", &update("provider", "one", "late message"))
        .unwrap()
        .unwrap();
    assert!(!connections.sessions.contains_key("one"));
    connections.stop_plugin("provider");
    connections
        .apply_message("provider", &update("provider", "two", "retired message"))
        .unwrap()
        .unwrap();
    assert_eq!(connections.sessions["two"].status, "unavailable");
    assert!(connections.sessions["two"].schema.is_none());
    assert!(connections.sessions["two"].cancel.is_cancelled());
    assert_eq!(connections.sessions["other"].status, "connected");
    assert!(!connections.sessions["other"].cancel.is_cancelled());
}
