// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::selection::{
    active_session_row_removal_target, active_session_selection_range,
    planned_active_session_removals,
};
use super::*;
use crate::standalone as standalone_connections;
use oxideterm_workspace::{ActiveSessionNode, ActiveSessionReadiness, TerminalSessionId};
mod terminal_open_tests {
    use super::*;

    #[test]
    fn node_row_actions_expose_disconnect_and_remove_for_live_sessions() {
        use SessionNodeRowAction::*;
        for (status, expected) in [
            (
                ActiveSessionStatus::Active,
                [Some(Disconnect), Some(DisconnectAndRemove)],
            ),
            (
                ActiveSessionStatus::Connected,
                [Some(Disconnect), Some(DisconnectAndRemove)],
            ),
            (
                ActiveSessionStatus::Connecting,
                [Some(Disconnect), Some(DisconnectAndRemove)],
            ),
            (ActiveSessionStatus::Error, [Some(Reconnect), Some(Remove)]),
            (ActiveSessionStatus::Idle, [Some(Connect), Some(Remove)]),
        ] {
            assert_eq!(session_node_row_actions(status, false), expected);
            assert_eq!(
                session_node_row_actions(status, true),
                [Some(CancelReconnect), Some(DisconnectAndRemove)]
            );
        }
    }

    #[test]
    fn standalone_lifecycle_actions_expose_disconnect_and_remove_for_live_sessions() {
        use SessionNodeRowAction::*;
        for (status, expected) in [
            (
                ActiveSessionStatus::Active,
                [Some(Disconnect), Some(DisconnectAndRemove)],
            ),
            (
                ActiveSessionStatus::Connected,
                [Some(Disconnect), Some(DisconnectAndRemove)],
            ),
            (
                ActiveSessionStatus::Connecting,
                [Some(Disconnect), Some(DisconnectAndRemove)],
            ),
            (ActiveSessionStatus::Error, [Some(Reconnect), Some(Remove)]),
            (ActiveSessionStatus::Idle, [Some(Reconnect), Some(Remove)]),
        ] {
            assert_eq!(standalone_session_actions(status), expected);
        }
    }
}
mod sorting_tests {
    use super::*;

    fn row(id: &str, title: &str, parent: Option<&str>, ready: bool) -> ActiveSessionSidebarRow {
        ActiveSessionSidebarRow {
            node_id: NodeId::new(id),
            parent_id: parent.map(NodeId::new),
            saved_connection_id: None,
            title: title.into(),
            host: String::new(),
            username: String::new(),
            port: 22,
            node_view: ActiveSessionNode {
                id: id.into(),
                title: title.into(),
                port: 22,
                terminal_ids: Vec::new(),
                readiness: if ready {
                    ActiveSessionReadiness::Ready
                } else {
                    ActiveSessionReadiness::Disconnected
                },
            },
            depth: usize::from(parent.is_some()),
            is_last: false,
            has_children: false,
            terminal_group: None,
            active_local_session_count: 0,
            standalone_session: None,
            plugin_session: None,
            group: None,
        }
    }

    #[test]
    fn manual_reorder_moves_siblings_with_their_subtrees() {
        let ids = |rows: &[ActiveSessionSidebarRow]| {
            rows.iter()
                .map(|row| row.node_id.0.as_str())
                .collect::<Vec<_>>()
                .join(",")
        };
        let rows = vec![
            row("ssh", "SSH", None, true),
            row("child", "Child", Some("ssh"), true),
            row("mosh", "Mosh", None, true),
            row("last", "Last", None, false),
        ];
        let order =
            reordered_session_ids(&rows, &NodeId::new("ssh"), &NodeId::new("last")).unwrap();
        let sorted = sort_active_session_rows(rows.clone(), SessionSortOrder::Default, &order);
        assert_eq!(ids(&sorted), "mosh,last,ssh,child");
        assert_eq!(sorted[3].parent_id, Some(NodeId::new("ssh")));
        let order =
            reordered_session_ids(&sorted, &NodeId::new("ssh"), &NodeId::new("mosh")).unwrap();
        assert_eq!(
            ids(&sort_active_session_rows(
                sorted,
                SessionSortOrder::Default,
                &order
            )),
            "ssh,child,mosh,last"
        );
        assert_eq!(
            reordered_session_ids(&rows, &NodeId::new("child"), &NodeId::new("mosh")),
            None
        );
        assert_eq!(
            reordered_session_ids(&rows, &NodeId::new("missing"), &NodeId::new("mosh")),
            None
        );
        let order = vec!["mosh".to_string(), "ssh".to_string()];
        assert_eq!(
            ids(&sort_active_session_rows(
                rows,
                SessionSortOrder::Default,
                &order
            )),
            "mosh,ssh,child,last"
        );
    }

    #[test]
    fn batch_delete_targets_only_cover_rows_with_a_remove_action() {
        let idle = row("idle", "Idle", None, false);
        assert_eq!(
            active_session_row_removal_target(&idle),
            Some(ActiveSessionSelectionTarget::Node(NodeId::new("idle")))
        );
        let mut errored = row("errored", "Errored", None, false);
        errored.node_view.readiness = ActiveSessionReadiness::Error;
        assert_eq!(
            active_session_row_removal_target(&errored),
            Some(ActiveSessionSelectionTarget::Node(NodeId::new("errored")))
        );
        // Jump children are their own records, so they stay selectable.
        let child = row("child", "Child", Some("parent"), false);
        assert_eq!(
            active_session_row_removal_target(&child),
            Some(ActiveSessionSelectionTarget::Node(NodeId::new("child")))
        );
        let mut active = row("active", "Active", None, true);
        active.node_view.terminal_ids = vec![TerminalSessionId(1)];
        assert_eq!(active_session_row_removal_target(&active), None);
        let mut connecting = row("connecting", "Connecting", None, false);
        connecting.node_view.readiness = ActiveSessionReadiness::Connecting;
        assert_eq!(active_session_row_removal_target(&connecting), None);
        let mut standalone_idle = row("mosh", "Mosh", None, false);
        standalone_idle.standalone_session = Some(StandaloneActiveSession {
            connection_id: "mosh".into(),
            kind: standalone_connections::StandaloneConnectionKind::Mosh,
            target: None,
        });
        assert_eq!(
            active_session_row_removal_target(&standalone_idle),
            Some(ActiveSessionSelectionTarget::Standalone("mosh".into()))
        );
        let mut standalone_connected = row("rdp", "Rdp", None, true);
        standalone_connected.standalone_session = Some(StandaloneActiveSession {
            connection_id: "rdp".into(),
            kind: standalone_connections::StandaloneConnectionKind::Rdp,
            target: None,
        });
        assert_eq!(
            active_session_row_removal_target(&standalone_connected),
            None
        );
        let plugin_idle = ActiveSessionSidebarRow::plugin(
            "Prod PG".into(),
            None,
            0,
            PluginActiveSession {
                instance_id: "pg-idle".into(),
                plugin_id: "com.oxideterm.database".into(),
                profile_id: "profile-1".into(),
                icon: "database".into(),
                badge: Some("PG".into()),
                summary: None,
                error_message: None,
                status: "disconnected".into(),
                busy: false,
                has_unsaved_changes: false,
                supports_reconnect: true,
                tab: None,
                terminal: None,
            },
        );
        assert_eq!(
            active_session_row_removal_target(&plugin_idle),
            Some(ActiveSessionSelectionTarget::Plugin("pg-idle".into()))
        );
        let plugin_degraded = ActiveSessionSidebarRow::plugin(
            "Staging PG".into(),
            None,
            0,
            PluginActiveSession {
                instance_id: "pg-degraded".into(),
                plugin_id: "com.oxideterm.database".into(),
                profile_id: "profile-2".into(),
                icon: "database".into(),
                badge: Some("PG".into()),
                summary: Some("replica lag".into()),
                error_message: None,
                status: "degraded".into(),
                busy: false,
                has_unsaved_changes: false,
                supports_reconnect: true,
                tab: None,
                terminal: None,
            },
        );
        assert_eq!(active_session_row_removal_target(&plugin_degraded), None);
        assert_eq!(active_connection_count(&[plugin_idle, plugin_degraded]), 1);
        let mut group = row("host-group", "Host", None, false);
        group.group = Some(SessionGroupRow {
            user_level: false,
            label: "Host".into(),
            connection_name: None,
            members: Vec::new(),
        });
        assert_eq!(active_session_row_removal_target(&group), None);
        let mut local = row("local", "Local", None, false);
        local.terminal_group = Some(TerminalGroup::Local);
        assert_eq!(active_session_row_removal_target(&local), None);
    }

    #[test]
    fn shift_range_covers_the_contiguous_removable_span() {
        let target = |id: &str| ActiveSessionSelectionTarget::Node(NodeId::new(id));
        let visible = vec![target("a"), target("b"), target("c"), target("d")];
        assert_eq!(
            active_session_selection_range(&visible, &target("b"), &target("d")),
            Some(vec![target("b"), target("c"), target("d")])
        );
        assert_eq!(
            active_session_selection_range(&visible, &target("d"), &target("b")),
            Some(vec![target("b"), target("c"), target("d")])
        );
        assert_eq!(
            active_session_selection_range(&visible, &target("b"), &target("b")),
            Some(vec![target("b")])
        );
        assert_eq!(
            active_session_selection_range(&visible, &target("gone"), &target("b")),
            None
        );
        assert_eq!(
            active_session_selection_range(&visible, &target("b"), &target("gone")),
            None
        );
    }

    #[test]
    fn planned_batch_removals_follow_row_order_and_skip_stale_targets() {
        let idle = row("idle", "Idle", None, false);
        let mut live = row("live", "Live", None, true);
        live.node_view.terminal_ids = vec![TerminalSessionId(1)];
        let mut standalone_idle = row("mosh", "Mosh", None, false);
        standalone_idle.standalone_session = Some(StandaloneActiveSession {
            connection_id: "mosh".into(),
            kind: standalone_connections::StandaloneConnectionKind::Mosh,
            target: None,
        });
        let mut standalone_connected = row("rdp", "Rdp", None, true);
        standalone_connected.standalone_session = Some(StandaloneActiveSession {
            connection_id: "rdp".into(),
            kind: standalone_connections::StandaloneConnectionKind::Rdp,
            target: None,
        });
        let selection: HashSet<ActiveSessionSelectionTarget> = [
            ActiveSessionSelectionTarget::Node(NodeId::new("idle")),
            ActiveSessionSelectionTarget::Node(NodeId::new("live")),
            ActiveSessionSelectionTarget::Node(NodeId::new("ghost")),
            ActiveSessionSelectionTarget::Standalone("mosh".into()),
            ActiveSessionSelectionTarget::Standalone("rdp".into()),
        ]
        .into_iter()
        .collect();
        // Active sessions, a connected standalone record, and a target whose
        // row no longer exists must not reach the delete loop; the remaining
        // targets execute in render order.
        assert_eq!(
            planned_active_session_removals(
                &[live, idle, standalone_connected, standalone_idle],
                &selection,
            ),
            vec![
                ActiveSessionSelectionTarget::Node(NodeId::new("idle")),
                ActiveSessionSelectionTarget::Standalone("mosh".into()),
            ]
        );
        assert!(
            planned_active_session_removals(&[row("idle2", "Idle", None, false)], &HashSet::new(),)
                .is_empty()
        );
    }

    #[test]
    fn local_session_search_keeps_the_group_and_its_terminal_instances() {
        let mut local = row("local-terminal-group", "Local Terminal", None, true);
        local.terminal_group = Some(TerminalGroup::Local);
        local.host = "Zsh /projects Bash /tmp".into();
        local.node_view.terminal_ids = vec![TerminalSessionId(7), TerminalSessionId(8)];
        let remote = row("ssh", "Zsh server", None, true);

        let filtered = filter_active_session_rows(vec![remote, local], "local zsh");
        assert_eq!(
            filtered
                .iter()
                .map(|row| row.node_id.0.as_str())
                .collect::<Vec<_>>(),
            vec!["local-terminal-group"],
        );
        assert_eq!(
            filtered[0].node_view.terminal_ids,
            vec![TerminalSessionId(7), TerminalSessionId(8)],
        );
    }

    #[test]
    fn session_search_retains_ancestors_and_respects_sort_order() {
        let mut a = row("a", "Alpha", Some("parent"), true);
        a.host = "prod.example".into();
        a.username = "ops".into();
        let mut z = row("z", "Zulu", Some("parent"), false);
        z.host = "prod.example".into();
        z.username = "ops".into();
        let rows = vec![
            row("parent", "Gateway", None, true),
            z,
            a,
            row("other", "Unrelated", None, true),
        ];
        for (order, expected) in [
            (SessionSortOrder::NameAscending, vec!["parent", "a", "z"]),
            (SessionSortOrder::NameDescending, vec!["parent", "z", "a"]),
        ] {
            let sorted = sort_active_session_rows(rows.clone(), order, &[]);
            let filtered = filter_active_session_rows(sorted, " PROD ops ");
            assert_eq!(
                filtered
                    .iter()
                    .map(|row| row.node_id.0.as_str())
                    .collect::<Vec<_>>(),
                expected
            );
            assert!(filtered[0].has_children);
            assert!(!filtered[1].is_last);
            assert!(filtered[2].is_last);
        }
        assert_eq!(
            filter_active_session_rows(rows.clone(), " ")
                .iter()
                .map(|row| row.node_id.0.as_str())
                .collect::<Vec<_>>(),
            vec!["parent", "z", "a", "other"]
        );
        assert!(filter_active_session_rows(rows, "missing").is_empty());
    }

    #[test]
    fn session_sort_preserves_subtrees_and_updates_branch_ends() {
        let rows = vec![
            row("parent", "Zulu", None, true),
            row("z", "zeta", Some("parent"), false),
            row("a", "Alpha", Some("parent"), true),
            row("other", "Beta", None, false),
        ];
        let ids = |rows: &[ActiveSessionSidebarRow]| {
            rows.iter()
                .map(|row| row.node_id.0.as_str())
                .collect::<Vec<_>>()
                .join(",")
        };
        assert_eq!(
            ids(&sort_active_session_rows(
                rows.clone(),
                SessionSortOrder::Default,
                &[]
            )),
            "parent,z,a,other"
        );
        let sorted = sort_active_session_rows(rows.clone(), SessionSortOrder::NameAscending, &[]);
        assert_eq!(ids(&sorted), "other,parent,a,z");
        assert_eq!(
            sorted
                .iter()
                .map(|row| (row.depth, row.is_last))
                .collect::<Vec<_>>(),
            [(0, false), (0, true), (1, false), (1, true)]
        );
        assert_eq!(
            ids(&sort_active_session_rows(
                rows.clone(),
                SessionSortOrder::NameDescending,
                &[]
            )),
            "parent,z,a,other"
        );
        assert_eq!(
            ids(&sort_active_session_rows(
                rows,
                SessionSortOrder::ConnectedFirst,
                &[]
            )),
            "parent,a,z,other"
        );
    }
}
mod host_view_tests {
    use super::*;

    fn session_row(
        id: &str,
        title: &str,
        host: &str,
        username: &str,
        readiness: ActiveSessionReadiness,
    ) -> ActiveSessionSidebarRow {
        ActiveSessionSidebarRow {
            node_id: NodeId::new(id),
            parent_id: None,
            saved_connection_id: None,
            title: title.into(),
            host: host.into(),
            username: username.into(),
            port: 22,
            node_view: ActiveSessionNode {
                id: id.into(),
                title: title.into(),
                port: 22,
                terminal_ids: Vec::new(),
                readiness,
            },
            depth: 0,
            is_last: false,
            has_children: false,
            terminal_group: None,
            active_local_session_count: 0,
            standalone_session: None,
            plugin_session: None,
            group: None,
        }
    }

    fn ids(rows: &[ActiveSessionSidebarRow]) -> Vec<String> {
        rows.iter().map(|row| row.node_id.0.clone()).collect()
    }

    #[test]
    fn host_view_groups_by_host_then_user() {
        let mut standalone = session_row(
            "standalone-connection-1",
            "Serial",
            "",
            "",
            ActiveSessionReadiness::Ready,
        );
        standalone.standalone_session = Some(StandaloneActiveSession {
            connection_id: "1".into(),
            kind: standalone_connections::StandaloneConnectionKind::Serial,
            target: None,
        });
        let mut local = session_row(
            "local-terminal-group",
            "Local",
            "",
            "",
            ActiveSessionReadiness::Ready,
        );
        local.terminal_group = Some(TerminalGroup::Local);

        let grouped = group_active_session_rows_by_host_user(vec![
            session_row(
                "node-a",
                "root@HKTkosl1102",
                "HKTkosl1102",
                "root",
                ActiveSessionReadiness::Ready,
            ),
            session_row(
                "node-b",
                "root@hktkosl1102",
                "hktkosl1102",
                "root",
                ActiveSessionReadiness::Ready,
            ),
            session_row(
                "node-c",
                "admin@hktkosl1102",
                "hktkosl1102",
                "admin",
                ActiveSessionReadiness::Disconnected,
            ),
            // Unix usernames are case-sensitive: `Root` is a different account
            // than `root` and must not be folded into the same user row.
            session_row(
                "node-d",
                "Root@hktkosl1102",
                "hktkosl1102",
                "Root",
                ActiveSessionReadiness::Disconnected,
            ),
            session_row(
                "node-empty-host",
                "orphan",
                "",
                "root",
                ActiveSessionReadiness::Disconnected,
            ),
            session_row(
                "node-anon",
                "anon",
                "other-host",
                "",
                ActiveSessionReadiness::Disconnected,
            ),
            standalone,
            local,
        ]);

        assert_eq!(
            ids(&grouped),
            vec![
                "session-host-group:hktkosl1102",
                "session-host-group:hktkosl1102\u{1}root",
                "session-host-group:hktkosl1102\u{1}admin",
                "session-host-group:hktkosl1102\u{1}Root",
                "session-host-group:other-host",
                "session-host-group:other-host\u{1}",
                "node-empty-host",
                "standalone-connection-1",
                "local-terminal-group",
            ]
        );

        let host = &grouped[0];
        let host_group = host.group.as_ref().unwrap();
        assert!(!host_group.user_level);
        assert_eq!(host_group.label, "HKTkosl1102");
        assert_eq!(
            host_group.connection_name, None,
            "host rows span connections and never name one"
        );
        assert_eq!(host.depth, 0);
        assert!(host.has_children);
        assert!(!host.is_last);

        let root = &grouped[1];
        assert_eq!(root.parent_id, Some(host.node_id.clone()));
        assert_eq!(root.depth, 1);
        assert!(!root.is_last);
        let root_group = root.group.as_ref().unwrap();
        assert!(root_group.user_level);
        assert_eq!(root_group.label, "root");
        assert_eq!(
            root_group
                .members
                .iter()
                .map(|member| (member.node_id.0.as_str(), member.host.as_str()))
                .collect::<Vec<_>>(),
            vec![("node-a", "HKTkosl1102"), ("node-b", "hktkosl1102")]
        );
        assert_eq!(root_group.members[1].title, "root@hktkosl1102");
        assert_eq!(
            root_group.connection_name, None,
            "nodes created without a saved connection have no name to show"
        );

        let admin = &grouped[2];
        assert_eq!(admin.parent_id, Some(host.node_id.clone()));
        assert!(!admin.is_last);
        assert_eq!(
            ids(&admin.group.as_ref().unwrap().members),
            vec!["node-c".to_string()]
        );
        let case_sensitive = &grouped[3];
        assert_eq!(case_sensitive.group.as_ref().unwrap().label, "Root");
        assert!(case_sensitive.is_last);

        let anon = &grouped[5];
        assert_eq!(anon.group.as_ref().unwrap().label, "—");
        assert_eq!(anon.username, "");

        assert_eq!(
            ids(&grouped[6..]),
            vec![
                "node-empty-host",
                "standalone-connection-1",
                "local-terminal-group"
            ]
        );
        for row in &grouped[6..8] {
            assert!(row.group.is_none());
            assert!(row.parent_id.is_none());
            assert_eq!(row.depth, 0);
            assert!(!row.is_last);
        }
        assert!(grouped[8].group.is_none());
        assert!(grouped[8].is_last);
    }

    #[test]
    fn host_view_user_row_names_its_saved_connections() {
        let saved = |id: &str, title: &str, connection: &str| {
            let mut row = session_row(
                id,
                title,
                "prod.example",
                "root",
                ActiveSessionReadiness::Ready,
            );
            row.saved_connection_id = Some(connection.into());
            row
        };
        // The same saved connection opened twice must not repeat its name, and a
        // second connection on the same host and user must still be reported.
        let grouped = group_active_session_rows_by_host_user(vec![
            saved("node-web", "prod-web", "conn-web"),
            saved("node-db", "prod-db", "conn-db"),
            saved("node-web-again", "prod-web", "conn-web"),
            session_row(
                "node-manual",
                "root@prod.example",
                "prod.example",
                "root",
                ActiveSessionReadiness::Disconnected,
            ),
        ]);

        assert_eq!(
            ids(&grouped),
            vec![
                "session-host-group:prod.example",
                "session-host-group:prod.example\u{1}root",
            ]
        );
        assert_eq!(
            grouped[1]
                .group
                .as_ref()
                .unwrap()
                .connection_name
                .as_deref(),
            Some("prod-web · prod-db")
        );
    }

    #[test]
    fn host_view_group_ids_stay_disjoint_from_real_node_ids() {
        // Restored snapshots are unvalidated strings, so a real node can already
        // own the id a host group would generate.
        let colliding = session_row(
            "session-host-group:prod",
            "real node",
            "elsewhere.test",
            "root",
            ActiveSessionReadiness::Ready,
        );
        let grouped = group_active_session_rows_by_host_user(vec![
            colliding,
            session_row(
                "node-prod",
                "root@prod",
                "prod",
                "root",
                ActiveSessionReadiness::Ready,
            ),
        ]);
        assert_eq!(
            ids(&grouped),
            vec![
                "session-host-group:elsewhere.test",
                "session-host-group:elsewhere.test\u{1}root",
                "session-host-group:prod#2",
                "session-host-group:prod\u{1}root",
            ]
        );
        // The real node keeps its own id; the synthetic host for `prod` had to
        // pick a different one.
        assert_eq!(
            grouped[1].group.as_ref().unwrap().members[0].node_id.0,
            "session-host-group:prod"
        );
        assert_ne!(grouped[2].node_id.0, "session-host-group:prod");
    }

    #[test]
    fn host_view_sort_orders_preserve_groups_and_readiness() {
        // Default ordering keeps pass-through rows after host groups even when
        // manual order ranks a dragged local row first.
        let mut local = session_row(
            "local-terminal-group",
            "Local",
            "",
            "",
            ActiveSessionReadiness::Ready,
        );
        local.terminal_group = Some(TerminalGroup::Local);
        let default_ordered = arrange_active_session_group_rows(
            vec![
                local,
                session_row(
                    "node-a",
                    "root@z-host",
                    "z-host",
                    "root",
                    ActiveSessionReadiness::Ready,
                ),
            ],
            SessionSortOrder::Default,
            &["local-terminal-group".to_string()],
        );
        assert_eq!(
            ids(&default_ordered),
            vec![
                "session-host-group:z-host",
                "session-host-group:z-host\u{1}root",
                "local-terminal-group",
            ]
        );
        assert_eq!(default_ordered[1].depth, 1);
        assert_eq!(default_ordered[2].depth, 0);
        assert!(default_ordered[2].is_last);

        // NameAscending orders hosts and nested user groups alphabetically.
        let name_sorted = sort_active_session_rows(
            group_active_session_rows_by_host_user(vec![
                session_row(
                    "b-node",
                    "b",
                    "b-host",
                    "root",
                    ActiveSessionReadiness::Disconnected,
                ),
                session_row(
                    "a-zed",
                    "z",
                    "a-host",
                    "zed",
                    ActiveSessionReadiness::Disconnected,
                ),
                session_row(
                    "a-bob",
                    "b",
                    "a-host",
                    "bob",
                    ActiveSessionReadiness::Disconnected,
                ),
            ]),
            SessionSortOrder::NameAscending,
            &[],
        );
        assert_eq!(
            ids(&name_sorted),
            vec![
                "session-host-group:a-host",
                "session-host-group:a-host\u{1}bob",
                "session-host-group:a-host\u{1}zed",
                "session-host-group:b-host",
                "session-host-group:b-host\u{1}root",
            ]
        );
        assert_eq!(name_sorted[1].depth, 1);
        assert_eq!(name_sorted[2].depth, 1);
        assert!(name_sorted[4].is_last);

        // ConnectedFirst uses aggregate readiness across all members (healthy
        // member sits between two disconnected ones).
        let connected_sorted = sort_active_session_rows(
            group_active_session_rows_by_host_user(vec![
                session_row(
                    "down-node",
                    "down",
                    "down-host",
                    "root",
                    ActiveSessionReadiness::Disconnected,
                ),
                session_row(
                    "up-idle",
                    "up",
                    "up-host",
                    "root",
                    ActiveSessionReadiness::Disconnected,
                ),
                session_row(
                    "up-ready",
                    "up",
                    "up-host",
                    "root",
                    ActiveSessionReadiness::Ready,
                ),
                session_row(
                    "up-admin",
                    "up",
                    "up-host",
                    "admin",
                    ActiveSessionReadiness::Disconnected,
                ),
            ]),
            SessionSortOrder::ConnectedFirst,
            &[],
        );
        assert_eq!(
            ids(&connected_sorted),
            vec![
                "session-host-group:up-host",
                "session-host-group:up-host\u{1}root",
                "session-host-group:up-host\u{1}admin",
                "session-host-group:down-host",
                "session-host-group:down-host\u{1}root",
            ]
        );
    }
}
