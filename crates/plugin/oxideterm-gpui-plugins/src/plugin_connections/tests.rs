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
                title: id.into(),
                definition: None,
                schema: None,
                localized_schema: std::cell::RefCell::new(None),
                started: true,
                cancel: tokio_util::sync::CancellationToken::new(),
                status: "connected",
                summary: None,
                error_message: None,
                busy: false,
                has_unsaved_changes: false,
                parent_node_id: None,
                ssh_lease: None,
                terminal: None,
                tab: Some(TabId(1)),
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

#[gpui::test]
fn batch_edit_plugin_preserves_unknown_fields_and_rejects_provider_changes(
    cx: &mut gpui::TestAppContext,
) {
    use crate::plugin_ui::{NativePluginUiControlContext, native_plugin_ui_control_context};
    use gpui::AppContext;
    let runtime = Arc::new(
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap(),
    );
    let entity = cx.new(|cx| {
        PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
    });
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("connections.json");
    let mut store = ConnectionStore::load(&path).unwrap();
    for (id, provider) in [("a", "example"), ("b", "example"), ("c", "another")] {
        let now = chrono::Utc::now();
        store
            .save_plugin_profile(PluginConnectionProfile {
                id: id.into(),
                plugin_id: provider.into(),
                type_id: "shell".into(),
                name: id.into(),
                group: None,
                config: [
                    "root/unknown",
                    "root/mode",
                    "root/note",
                    "root/untouched",
                    "root/radio",
                    "root/segment",
                ]
                .map(|key| (key.into(), serde_json::json!(id)))
                .into_iter()
                .chain([
                    ("root/enabled".into(), serde_json::json!(id == "a")),
                    (
                        "root/size".into(),
                        serde_json::json!(if id == "a" { 1 } else { 2 }),
                    ),
                ])
                .collect(),
                credential_refs: if id == "b" {
                    [("root/token".into(), Some("saved-b".into()))].into()
                } else {
                    Default::default()
                },
                created_at: now,
                updated_at: now,
                last_used_at: None,
            })
            .unwrap();
    }
    entity.update(cx, |plugins, _| {
        let mut f = plugins
            .connection_form(&store, "example", "shell", Some("a".into()))
            .unwrap();
        let i18n = oxideterm_i18n::I18n::default();
        let single = f.schema(&i18n, &store).unwrap();
        assert!(
            !single.sections[0]
                .controls
                .iter()
                .any(|control| control.id.as_deref() == Some("clearCredentials"))
        );
        assert!(!f.begin_batch(&store, &["a".into(), "c".into()]));
        assert!(f.begin_batch(&store, &["a".into(), "b".into()]));
        let schema = f.schema(&i18n, &store).unwrap();
        let controls = &schema.sections[0].controls;
        let clear = controls
            .iter()
            .find(|control| control.id.as_deref() == Some("clearCredentials"))
            .unwrap();
        assert_eq!(clear.kind, "switch");
        let clear_context =
            native_plugin_ui_control_context("example", "connectionForm", "a", "__profile", clear);
        plugins
            .ui_state_mut()
            .sync_control(clear_context.clone(), clear, 1);
        plugins.connections.form = Some(f);
        let mut group: Option<NativePluginUiControlContext> = None;
        for control in &controls[0].children {
            let context = native_plugin_ui_control_context(
                "example",
                "connectionForm",
                "a",
                "__profile",
                control,
            );
            if context.control_id == "group" {
                group = Some(context.clone());
            }
            plugins.ui_state_mut().sync_control(context, control, 1);
        }
        let context = |control| {
            native_plugin_ui_control_context("example", "connectionForm", "a", "root", control)
        };
        let choice = |kind, id| {
            serde_json::from_value(serde_json::json!({
                "kind":kind, "id":id, "options":[{"label":"Default","value":null}]
            }))
            .unwrap()
        };
        let choices = [
            choice("select", "mode"),
            choice("radioGroup", "radio"),
            choice("segmentedControl", "segment"),
            choice("switch", "enabled"),
            choice("slider", "size"),
        ];
        let other = choice("select", "untouched");
        let note =
            serde_json::from_value(serde_json::json!({"kind":"textarea","id":"note"})).unwrap();
        for control in choices.iter().chain([&other]) {
            let (_, value) = plugins.sync_choice(context(control), control, 1);
            assert_eq!(value, None);
        }
        plugins
            .ui_state_mut()
            .sync_control(context(&note), &note, 1);
        assert!(!plugins.batch_dirty());
        plugins
            .ui_state_mut()
            .set_context_value(&clear_context, serde_json::json!(true));
        assert_eq!(plugins.save_plugin_batch(&mut store, false).unwrap(), None);
        plugins
            .ui_state_mut()
            .set_context_value(&clear_context, serde_json::json!(false));
        assert!(!plugins.batch_dirty());
        plugins
            .ui_state_mut()
            .set_context_value(&context(&note), serde_json::json!("a\nb"));
        assert!(plugins.batch_dirty());
        plugins
            .ui_state_mut()
            .set_context_value(&context(&note), serde_json::json!(""));
        assert!(!plugins.batch_dirty());
        for (control, selected) in choices.iter().zip([
            serde_json::Value::Null,
            serde_json::Value::Null,
            serde_json::Value::Null,
            serde_json::json!(false),
            serde_json::json!(0),
        ]) {
            let (key, _) = plugins.sync_choice(context(control), control, 2);
            plugins
                .ui_state_mut()
                .commit_change(key, &selected)
                .unwrap();
            let (_, value) = plugins.sync_choice(context(control), control, 3);
            assert_eq!(value, Some(selected));
        }
        assert!(plugins.batch_dirty());
        plugins
            .ui_state_mut()
            .set_context_value(&context(&note), serde_json::json!("a\nb"));
        plugins
            .ui_state_mut()
            .set_context_value(&group.unwrap(), serde_json::json!("Lab"));
        assert_eq!(
            plugins.save_plugin_batch(&mut store, false).unwrap(),
            Some(oxideterm_connections::ProfileEdit::Saved)
        );
        let saved = ConnectionStore::load_read_only(&path).unwrap();
        for p in saved.plugin_profiles() {
            assert_eq!(p.name, p.id);
            if p.id == "b" {
                assert_eq!(p.credential_refs["root/token"].as_deref(), Some("saved-b"));
            }
            assert_eq!(p.config["root/unknown"], p.id);
            assert_eq!(p.config["root/untouched"], p.id);
            if p.id == "c" {
                assert_eq!(p.config["root/mode"], "c");
                assert_eq!(p.config["root/note"], "c");
            } else {
                for key in ["root/mode", "root/radio", "root/segment"] {
                    assert_eq!(p.config[key], serde_json::Value::Null);
                }
                assert_eq!(p.config["root/enabled"], false);
                assert_eq!(p.config["root/size"], 0);
                assert_eq!(p.config["root/note"], "a\nb");
            }
            assert_eq!(p.group.as_deref(), (p.id != "c").then_some("Lab"));
        }
    });
}

#[test]
fn plugin_connection_state_updates_enforce_ownership_quit_guard_and_ssh_parent_cascade() {
    let mut connections = PluginConnections::default();
    let make_session = |plugin: &str, tab: u64| PluginConnectionSession {
        plugin_id: plugin.into(),
        profile_id: "profile-1".into(),
        title: "Prod PG".into(),
        definition: None,
        schema: None,
        localized_schema: std::cell::RefCell::new(None),
        started: true,
        cancel: tokio_util::sync::CancellationToken::new(),
        status: "connecting",
        summary: None,
        error_message: Some("stale error".into()),
        busy: false,
        has_unsaved_changes: false,
        parent_node_id: None,
        ssh_lease: None,
        terminal: None,
        tab: Some(TabId(tab)),
    };
    connections
        .sessions
        .insert("pg-1".into(), make_session("com.oxideterm.database", 10));
    connections
        .sessions
        .insert("mqtt-1".into(), make_session("com.oxideterm.mqtt", 11));

    // Unknown status or cross-plugin ownership must be rejected without mutating state.
    assert!(
        PluginConnectionStateUpdate::from_json(&serde_json::json!({
            "instanceId": "pg-1",
            "status": "invented"
        }))
        .is_none()
    );
    let (id, update) = PluginConnectionStateUpdate::from_json(&serde_json::json!({
        "instanceId": "pg-1",
        "status": "connected",
        "summary": "pg 16 · prod_db\n",
        "busy": true,
        "hasUnsavedChanges": true,
        "parentNodeId": "ssh-bastion-1"
    }))
    .unwrap();
    assert_eq!(id, "pg-1");
    assert!(
        connections
            .update_state("com.oxideterm.mqtt", &id, update.clone())
            .is_none()
    );
    assert_eq!(connections.sessions["pg-1"].status, "connecting");
    assert!(!connections.has_unsaved_or_busy_sessions());

    // Owning plugin update transitions status, clears stale error, sets dirty quit guard, and reports parent SSH change.
    assert_eq!(
        connections.update_state("com.oxideterm.database", &id, update),
        Some(ParentNodeChange::Changed(Some(NodeId::new(
            "ssh-bastion-1"
        ))))
    );
    assert_eq!(connections.sessions["pg-1"].status, "connected");
    assert_eq!(
        connections.sessions["pg-1"].summary.as_deref(),
        Some("pg 16 · prod_db")
    );
    assert_eq!(connections.sessions["pg-1"].error_message, None);
    assert!(connections.has_unsaved_or_busy_sessions());

    // Detaching and reattaching a live workbench tab preserves session state and ownership.
    assert!(connections.detach_tab("pg-1"));
    assert_eq!(connections.sessions["pg-1"].tab, None);
    assert_eq!(connections.instance_for_page(TabId(10)), None);
    assert!(connections.attach_tab("pg-1", TabId(42)));
    assert_eq!(connections.instance_for_page(TabId(42)), Some("pg-1"));

    // Parent SSH disconnect cascades only to child plugin sessions and clears dirty/busy flags.
    let affected = connections.on_ssh_node_disconnected(&NodeId::new("ssh-bastion-1"));
    assert_eq!(affected, vec!["pg-1".to_string()]);
    assert_eq!(connections.sessions["pg-1"].status, "disconnected");
    assert!(connections.sessions["pg-1"].cancel.is_cancelled());
    assert!(!connections.has_unsaved_or_busy_sessions());
    assert_eq!(connections.sessions["mqtt-1"].status, "connecting");
}
