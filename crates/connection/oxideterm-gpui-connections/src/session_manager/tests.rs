use super::*;
use chrono::Utc;
use oxideterm_connections::{
    AuthType, ConnectionInfo, ConnectionStore, ConnectionTerminalOptions, EtIpFamily, FtpProfile,
    FtpSecurity, MoshIpFamily, MoshPredictionMode, MoshUdpPortSelection, SaveBleProfileRequest,
    SaveContainerProfileRequest, SaveEtProfileRequest, SaveFtpProfileRequest,
    SaveLocalTerminalProfileRequest, SaveMoshProfileRequest, SaveRemoteDesktopProfileRequest,
    SaveSerialProfileRequest, SaveStandaloneSftpProfileRequest, SaveTelnetProfileRequest,
    SavedAuth, SavedConnection, SavedUpstreamProxyPolicy, SecretString, SshAlgorithmPreferences,
    SshConfigHost, StandaloneSftpTransferMode,
};
use oxideterm_i18n::{I18n, Locale};
use oxideterm_settings::PersistedSettings;
use oxideterm_ssh::{KnownHostEntry, KnownHostsSnapshot};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

#[test]
fn portable_catalog_groups_keep_profiles_when_moved_renamed_or_deleted() {
    use SessionManagerOpenTarget as Open;
    let mut data = PortableCatalogData::default();
    data.ensure_group("Ops/Empty");
    data.ensure_group("Ops/DB");
    for (target, group) in [
        (Open::Connection("shared".into()), "Ops/DB"),
        (Open::StandaloneSftp("shared".into()), "Ops/DB"),
        (Open::Ble("radio".into()), "OpsWest"),
    ] {
        let mut row = CatalogRow::new(target, "profile");
        row.group = Some(group.into());
        data.items.push(row);
    }
    data.move_to_group(
        &[SessionManagerSelectionTarget::StandaloneSftp(
            "shared".into(),
        )],
        Some("OpsWest"),
    );
    assert!(!data.rename_group("Ops", "OpsWest"));
    assert!(data.rename_group("Ops", "Fleet"));
    assert_eq!(data.items[0].group.as_deref(), Some("Fleet/DB"));
    assert_eq!(
        data.group_paths(),
        ["Fleet", "Fleet/Empty", "Fleet/DB", "OpsWest"]
            .map(String::from)
            .into()
    );
    data.delete_group("Fleet");
    assert_eq!(
        data.items
            .iter()
            .map(|r| (&r.target, r.group.as_deref()))
            .collect::<Vec<_>>(),
        vec![
            (&Open::Connection("shared".into()), None),
            (&Open::StandaloneSftp("shared".into()), Some("OpsWest")),
            (&Open::Ble("radio".into()), Some("OpsWest")),
        ],
    );
    assert_eq!(data.group_paths(), ["OpsWest".to_owned()].into());
}

fn saved_connection_fixture(auth: SavedAuth) -> SavedConnection {
    let now = Utc::now();
    SavedConnection {
        id: "conn-1".to_string(),
        version: 1,
        name: "Home".to_string(),
        group: Some("Ungrouped".to_string()),
        notes: None,
        host: "192.168.1.2".to_string(),
        port: 22,
        username: "me".to_string(),
        auth,
        proxy_chain: Vec::new(),
        upstream_proxy: SavedUpstreamProxyPolicy::UseGlobal,
        proxy_command: None,
        options: oxideterm_connections::ConnectionOptions::default(),
        created_at: now,
        last_used_at: None,
        updated_at: Some(now),
        color: None,
        icon_background_color: None,
        icon: None,
        tags: Vec::new(),
        post_connect_command: None,
        privilege_credentials: Vec::new(),
    }
}

#[test]
pub(super) fn ssh_config_display_projection_never_copies_proxy_command_secrets() {
    let host = SshConfigHost {
        alias: "safe-alias".to_string(),
        hostname: Some("example.com".to_string()),
        proxy_command: Some(vec![SecretString::new("secret-proxy-token")]),
        ..SshConfigHost::default()
    };
    let item =
        SessionManagerDisplayItem::SshConfig(SessionManagerSshConfigDisplayItem::from(&host));

    let search_text = item.search_text();
    assert!(search_text.contains("safe-alias"));
    assert!(!search_text.contains("secret-proxy-token"));
}

#[gpui::test]
fn discovery_projection_routes_the_displayed_source_and_target(cx: &mut gpui::TestAppContext) {
    use gpui::AppContext;
    let west = oxideterm_discovery::CatalogEntry {
        row_id: "discovery:4:west42".into(),
        source_id: "west".into(),
        target_id: "42".into(),
        label: "api".into(),
        detail: Some("db.internal".into()),
        source_name: "West".into(),
        scope: Some("production".into()),
        tags: vec![],
        group_paths: vec![
            vec![oxideterm_discovery::DiscoveryGroupSegment {
                id: "a/b".into(),
                label: "On/Call".into(),
            }],
            vec![
                oxideterm_discovery::DiscoveryGroupSegment {
                    id: "a".into(),
                    label: "Operations".into(),
                },
                oxideterm_discovery::DiscoveryGroupSegment {
                    id: "b".into(),
                    label: "On/Call".into(),
                },
            ],
            vec![oxideterm_discovery::DiscoveryGroupSegment {
                id: "a".into(),
                label: "Operations".into(),
            }],
        ],
    };
    let east = oxideterm_discovery::CatalogEntry {
        row_id: "discovery:4:east42".into(),
        source_id: "east".into(),
        source_name: "East".into(),
        ..west.clone()
    };
    let item = SessionManagerDisplayItem::Discovery(west.clone().into());
    assert_eq!(item.subtitle(), "db.internal · West · production");
    assert_eq!(
        item.open_target(),
        SessionManagerOpenTarget::Discovery(("west".into(), "42".into()))
    );
    let group = DiscoveryCatalogGroup {
        id: "west".into(),
        name: "West".into(),
        failed: false,
        hint: None,
    };
    let empty = DiscoveryCatalogGroup {
        id: "unavailable".into(),
        name: "West".into(),
        failed: true,
        hint: Some("Sign in".into()),
    };
    let actions = empty.menu_actions();
    assert!(matches!(
        actions.as_slice(),
        [(_, _, CatalogAction::RefreshDiscovery(refresh)), (_, _, CatalogAction::EditDiscoverySource(edit))]
            if refresh == "unavailable" && edit == refresh
    ));
    let groups = [group.clone(), empty.clone()];
    let roots = vec!["West".to_owned()];
    let expanded = HashSet::from([vec!["unavailable".into()]]);
    let rows = session_manager_tree_with_sources(
        std::slice::from_ref(&item),
        &roots,
        &HashMap::new(),
        false,
        &HashSet::new(),
        &HashSet::new(),
        &groups,
        &expanded,
        false,
    );
    assert!(
        matches!(&rows[..], [SessionManagerTreeRow::Group{path,..},SessionManagerTreeRow::DiscoveryGroup{group: populated,expanded:false,..}, SessionManagerTreeRow::DiscoveryGroup{group: vacant,expanded:true,..},SessionManagerTreeRow::DiscoveryStatus(hint)] if path=="West" && populated.id=="west" && vacant.id=="unavailable" && hint=="Sign in")
    );
    let row = CatalogRow::from(item);
    assert!(row.matches_query("on/call"));
    let rows = [row];
    let matches = session_manager_tree_with_sources(
        &rows,
        &[],
        &HashMap::new(),
        false,
        &HashSet::new(),
        &HashSet::new(),
        &groups,
        &expanded,
        true,
    );
    assert!(matches!(&matches[..], [
            SessionManagerTreeRow::DiscoveryGroup{group,expanded:true,count:1},
            SessionManagerTreeRow::DiscoverySubgroup{label, ..},
            SessionManagerTreeRow::Item{item_index:0, depth:2},
            SessionManagerTreeRow::DiscoverySubgroup{count:1,..},
            SessionManagerTreeRow::DiscoverySubgroup{label: nested, count:1, ..},
            SessionManagerTreeRow::Item{item_index:0,depth:3},
            SessionManagerTreeRow::Item{item_index:0,depth:2},
        ] if group.id=="west" && label=="On/Call" && nested==label));
    let open = HashSet::from([vec!["west".into()], vec!["west".into(), "a/b".into()]]);
    let folded = session_manager_tree_with_sources(
        &rows,
        &[],
        &HashMap::new(),
        false,
        &HashSet::new(),
        &HashSet::new(),
        &groups[..1],
        &open,
        false,
    );
    assert!(matches!(
        &folded[..],
        [
            SessionManagerTreeRow::DiscoveryGroup { count: 1, .. },
            SessionManagerTreeRow::DiscoverySubgroup { expanded: true, .. },
            SessionManagerTreeRow::Item {
                item_index: 0,
                depth: 2
            },
            SessionManagerTreeRow::DiscoverySubgroup {
                expanded: false,
                ..
            },
        ]
    ));
    let manager = cx.new(SessionManagerState::new);
    manager.update(cx, |manager, cx| {
        manager.update_discovery(vec![east.clone(), west.clone()], groups.to_vec(), cx);
        manager.focus_discovery_target(west.key(), cx);
        manager.update_discovery(vec![west.clone(), east.clone()], groups.to_vec(), cx);
        assert_eq!(
            manager.focused_discovery,
            Some(("west".into(), "42".into()))
        );
        manager.update_discovery(vec![east], groups.to_vec(), cx);
        assert_eq!(manager.focused_discovery, None);
    });
}

#[test]
pub(super) fn row_menu_selection_target_maps_saved_profiles_and_skips_unselectable_rows() {
    // Every saved-profile kind participates in the row-menu multi-delete, so a
    // missing arm would silently downgrade that kind to single-row deletion.
    let saved_kinds = [
        (
            SessionManagerRowActionTarget::Tunnel("t".into()),
            SessionManagerSelectionTarget::Tunnel("t".into()),
        ),
        (
            SessionManagerRowActionTarget::Plugin("p".into()),
            SessionManagerSelectionTarget::Plugin("p".into()),
        ),
        (
            SessionManagerRowActionTarget::Connection("c".into()),
            SessionManagerSelectionTarget::Connection("c".into()),
        ),
        (
            SessionManagerRowActionTarget::Serial("s".into()),
            SessionManagerSelectionTarget::Serial("s".into()),
        ),
        (
            SessionManagerRowActionTarget::Ble("b".into()),
            SessionManagerSelectionTarget::Ble("b".into()),
        ),
        (
            SessionManagerRowActionTarget::LocalTerminal("l".into()),
            SessionManagerSelectionTarget::LocalTerminal("l".into()),
        ),
        (
            SessionManagerRowActionTarget::Telnet("te".into()),
            SessionManagerSelectionTarget::Telnet("te".into()),
        ),
        (
            SessionManagerRowActionTarget::Ftp("f".into()),
            SessionManagerSelectionTarget::Ftp("f".into()),
        ),
        (
            SessionManagerRowActionTarget::Mosh("m".into()),
            SessionManagerSelectionTarget::Mosh("m".into()),
        ),
        (
            SessionManagerRowActionTarget::StandaloneSftp("sf".into()),
            SessionManagerSelectionTarget::StandaloneSftp("sf".into()),
        ),
        (
            SessionManagerRowActionTarget::RemoteDesktop("rd".into()),
            SessionManagerSelectionTarget::RemoteDesktop("rd".into()),
        ),
    ];
    for (row_target, expected_selection) in saved_kinds {
        assert_eq!(
            session_manager_row_menu_selection_target(&row_target),
            Some(expected_selection),
            "row target {row_target:?} must map onto the matching selection target"
        );
    }
    // Groups and transient SSH-config discoveries are not selectable and keep
    // their dedicated single-row menu flows.
    assert_eq!(
        session_manager_row_menu_selection_target(&SessionManagerRowActionTarget::Group(
            "group-a".into()
        )),
        None
    );
    assert_eq!(
        session_manager_row_menu_selection_target(&SessionManagerRowActionTarget::GroupRoot),
        None
    );
    assert_eq!(
        session_manager_row_menu_selection_target(&SessionManagerRowActionTarget::SshConfig(
            "host".into()
        )),
        None
    );
    assert_eq!(
        session_manager_row_menu_selection_target(&SessionManagerRowActionTarget::Discovery((
            "source".into(),
            "host".into()
        ))),
        None
    );
}

#[test]
fn session_grid_groups_preserve_subtrees_order_and_ungrouped_cards() {
    let mut connection = saved_connection_fixture(SavedAuth::Agent);
    let items: Vec<_> = [
        Some("A/sub"),
        None,
        Some("B/deep/sub"),
        Some("A-other"),
        Some("A"),
        Some("B"),
    ]
    .into_iter()
    .map(|group| {
        connection.group = group.map(str::to_owned);
        SessionManagerDisplayItem::Connection(ConnectionInfo::from(&connection))
    })
    .collect();
    let rows = session_manager_grid_rows(
        &items,
        &["B".into(), "A".into(), "Empty".into()],
        "Recent".into(),
        "Hosts".into(),
        1,
        4,
    );
    assert_eq!(
        rows,
        vec![
            SessionManagerGridRow::SectionHeader {
                title: "B".into(),
                item_count: 2
            },
            SessionManagerGridRow::Cards {
                item_indices: vec![2]
            },
            SessionManagerGridRow::Cards {
                item_indices: vec![5]
            },
            SessionManagerGridRow::SectionHeader {
                title: "A".into(),
                item_count: 2
            },
            SessionManagerGridRow::Cards {
                item_indices: vec![0]
            },
            SessionManagerGridRow::Cards {
                item_indices: vec![4]
            },
            SessionManagerGridRow::SectionHeader {
                title: "Hosts".into(),
                item_count: 1
            },
            SessionManagerGridRow::Cards {
                item_indices: vec![1]
            },
        ]
    );
    assert_eq!(
        session_manager_grid_rows(&items, &[], "Recent".into(), "Hosts".into(), 4, 4),
        vec![
            SessionManagerGridRow::SectionHeader {
                title: "Hosts".into(),
                item_count: 6
            },
            SessionManagerGridRow::Cards {
                item_indices: vec![0, 1, 2, 3]
            },
            SessionManagerGridRow::Cards {
                item_indices: vec![4, 5]
            },
        ]
    );
}

#[test]
fn session_display_sort_preserves_each_column_and_direction() {
    let base = saved_connection_fixture(SavedAuth::Agent);
    let items: Vec<_> = [
        ("b", "Alpha", "z", 22, "zoe", Some("b"), Some(2)),
        ("a", "alpha", "A", 2200, "Amy", None, None),
        ("c", "Beta", "m", 220, "zoe", Some("B"), Some(1)),
        ("d", "alpha", "a", 22, "amy", Some(""), Some(2)),
    ]
    .into_iter()
    .map(|(id, name, host, port, username, group, seconds)| {
        let mut connection = ConnectionInfo::from(&base);
        connection.id = id.into();
        connection.name = name.into();
        connection.host = host.into();
        connection.port = port;
        connection.username = username.into();
        connection.group = group.map(str::to_owned);
        connection.last_used_at =
            seconds.map(|seconds| format!("2026-01-01T00:00:0{seconds}+00:00"));
        if id == "b" {
            connection.auth_type = AuthType::Password;
        }
        SessionManagerDisplayItem::Connection(connection)
    })
    .collect();
    for (field, expected) in [
        (SessionSortField::Name, ["a", "b", "d", "c"]),
        (SessionSortField::Host, ["a", "d", "c", "b"]),
        (SessionSortField::Port, ["b", "d", "c", "a"]),
        (SessionSortField::Username, ["a", "d", "b", "c"]),
        (SessionSortField::AuthType, ["a", "d", "c", "b"]),
        (SessionSortField::Group, ["a", "d", "b", "c"]),
        (SessionSortField::LastUsed, ["a", "c", "b", "d"]),
    ] {
        for direction in [SortDirection::Asc, SortDirection::Desc] {
            let mut input = items.clone();
            let mut expected = expected;
            if direction == SortDirection::Desc {
                expected.reverse();
            }
            sort_session_manager_items(&mut input, field, direction);
            assert_eq!(
                input
                    .iter()
                    .map(SessionManagerDisplayItem::id)
                    .collect::<Vec<_>>(),
                expected,
                "{field:?} {direction:?}"
            );
        }
    }
}

#[test]
fn custom_sort_orders_manual_items_first_and_falls_back_to_previous_field_sort() {
    let base_saved = saved_connection_fixture(SavedAuth::Agent);
    let make = |id: &str, name: &str, seconds: Option<u8>| {
        let mut connection = ConnectionInfo::from(&base_saved);
        connection.id = id.into();
        connection.name = name.into();
        connection.last_used_at = seconds.map(|s| format!("2026-01-01T00:00:0{s}+00:00"));
        SessionManagerDisplayItem::Connection(connection)
    };
    let base = vec![
        make("a", "Delta", Some(1)),
        make("b", "Alpha", Some(4)),
        make("c", "Charlie", Some(2)),
        make("d", "Bravo", Some(3)),
    ];
    let manual_order = vec!["connection:c".to_owned(), "connection:a".to_owned()];

    // Ordered entries stay in manual_order; unordered entries follow fallback (Name Asc: Alpha, Bravo).
    let mut by_name = base.clone();
    super::catalog::sort_session_manager_items_with_order(
        &mut by_name,
        SessionSortField::Custom,
        SortDirection::Asc,
        SessionSortField::Name,
        SortDirection::Asc,
        &manual_order,
    );
    assert_eq!(
        by_name
            .iter()
            .map(SessionManagerDisplayItem::id)
            .collect::<Vec<_>>(),
        ["c", "a", "b", "d"]
    );

    // Same manual_order with LastUsed Desc fallback puts b (4s) before d (3s), while Name Desc flips them.
    let mut by_name_desc = base;
    super::catalog::sort_session_manager_items_with_order(
        &mut by_name_desc,
        SessionSortField::Custom,
        SortDirection::Asc,
        SessionSortField::Name,
        SortDirection::Desc,
        &manual_order,
    );
    assert_eq!(
        by_name_desc
            .iter()
            .map(SessionManagerDisplayItem::id)
            .collect::<Vec<_>>(),
        ["c", "a", "d", "b"]
    );

    // Group tree custom order applies independently to roots and subgroups, with alphabetical fallback.
    let paths: HashSet<String> = [
        "DEV",
        "PROD",
        "UAT",
        "中文组",
        "PROD/DB",
        "PROD/API",
        "PROD/Web",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    let mut group_order = vec![
        "UAT".to_owned(),
        "中文组".to_owned(),
        "PROD/Web".to_owned(),
        "PROD/DB".to_owned(),
    ];
    let (roots, children) = super::catalog::group_tree_from_paths_with_order(paths, &group_order);
    assert_eq!(roots, ["UAT", "中文组", "DEV", "PROD"]);
    assert_eq!(children["PROD"], ["PROD/Web", "PROD/DB", "PROD/API"]);

    assert!(rename_group_in_manual_order(
        &mut group_order,
        "PROD",
        "Production"
    ));
    assert_eq!(
        group_order,
        ["UAT", "中文组", "Production/Web", "Production/DB"]
    );
    assert!(remove_group_from_manual_order(
        &mut group_order,
        "Production"
    ));
    assert_eq!(group_order, ["UAT", "中文组"]);
}

#[test]
fn reorder_manual_keys_handles_before_after_multi_select_and_preserves_other_groups() {
    let mut order = Vec::new();
    let group1: Vec<String> = ["a", "b", "c", "d"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    let group2: Vec<String> = ["x", "y", "z"].into_iter().map(str::to_owned).collect();

    assert!(reorder_manual_keys(
        &mut order,
        &group1,
        &["d".to_owned()],
        "b",
        SessionManagerDropPlacement::Before,
    ));
    assert_eq!(order, ["a", "d", "b", "c"]);

    // Reordering group2 must not disturb group1's order.
    assert!(reorder_manual_keys(
        &mut order,
        &group2,
        &["z".to_owned()],
        "x",
        SessionManagerDropPlacement::After,
    ));
    assert_eq!(order, ["a", "d", "b", "c", "x", "z", "y"]);

    // Cross-group multi-select insert preserves dragged slice order and removes moved keys from group1.
    let group2_now: Vec<String> = ["x", "z", "y"].into_iter().map(str::to_owned).collect();
    assert!(reorder_manual_keys(
        &mut order,
        &group2_now,
        &["d".to_owned(), "b".to_owned()],
        "z",
        SessionManagerDropPlacement::After,
    ));
    let group1_remaining: Vec<&str> = order
        .iter()
        .map(String::as_str)
        .filter(|k| matches!(*k, "a" | "c"))
        .collect();
    let group2_reordered: Vec<&str> = order
        .iter()
        .map(String::as_str)
        .filter(|k| matches!(*k, "x" | "y" | "z" | "d" | "b"))
        .collect();
    assert_eq!(group1_remaining, ["a", "c"]);
    assert_eq!(group2_reordered, ["x", "z", "d", "b", "y"]);

    // Dropping a selection onto one of its own members is a no-op.
    let before_noop = order.clone();
    assert!(!reorder_manual_keys(
        &mut order,
        &group2_now,
        &["x".to_owned()],
        "x",
        SessionManagerDropPlacement::After,
    ));
    assert_eq!(order, before_noop);
}

#[test]
fn recent_sessions_grid_preserves_ties_and_excludes_unused_connections() {
    let mut connection = saved_connection_fixture(SavedAuth::Agent);
    connection.group = None;
    let items: Vec<_> = [
        None,
        Some(1),
        Some(3),
        Some(2),
        Some(3),
        Some(2),
        Some(3),
        Some(1),
        Some(3),
        Some(3),
        Some(3),
    ]
    .into_iter()
    .enumerate()
    .map(|(index, seconds)| {
        connection.id = format!("connection-{index}");
        connection.last_used_at = seconds
            .and_then(|seconds| chrono::DateTime::from_timestamp(1_700_000_000 + seconds, 0));
        SessionManagerDisplayItem::Connection(ConnectionInfo::from(&connection))
    })
    .collect();
    for (length, expected) in [
        (1, vec![]),
        (5, vec![2, 4, 3, 1]),
        (11, vec![2, 4, 6, 8, 9, 10, 3, 5]),
    ] {
        let rows =
            session_manager_grid_rows(&items[..length], &[], "Recent".into(), "Hosts".into(), 4, 4);
        let recent: Vec<_> = rows
            .into_iter()
            .filter_map(|row| match row {
                SessionManagerGridRow::RecentItems { item_indices, .. } => Some(item_indices),
                _ => None,
            })
            .flatten()
            .collect();
        assert_eq!(recent, expected);
    }
}

#[test]
fn session_tree_projection_preserves_nested_groups_and_ungrouped_items() {
    let mut connection = saved_connection_fixture(SavedAuth::Agent);
    let items: Vec<_> = [Some("A/nested"), Some("A"), None, Some("A/nested-extra")]
        .into_iter()
        .map(|group| {
            connection.group = group.map(str::to_string);
            SessionManagerDisplayItem::Connection(ConnectionInfo::from(&connection))
        })
        .collect();
    let roots = vec!["A".into(), "Empty".into()];
    let children = HashMap::from([("A".into(), vec!["A/nested".into()])]);
    for nested_expanded in [false, true] {
        let mut expanded = HashSet::from(["A".into()]);
        if nested_expanded {
            expanded.insert("A/nested".into());
        }
        let mut expected = vec![
            SessionManagerTreeRow::Group {
                path: "A".into(),
                depth: 0,
                expanded: true,
                has_children: true,
            },
            SessionManagerTreeRow::Group {
                path: "A/nested".into(),
                depth: 1,
                expanded: nested_expanded,
                has_children: true,
            },
        ];
        if nested_expanded {
            expected.push(SessionManagerTreeRow::Item {
                item_index: 0,
                depth: 2,
            });
        }
        expected.extend([
            SessionManagerTreeRow::Item {
                item_index: 1,
                depth: 1,
            },
            SessionManagerTreeRow::Group {
                path: "Empty".into(),
                depth: 0,
                expanded: false,
                has_children: false,
            },
            SessionManagerTreeRow::Item {
                item_index: 2,
                depth: 0,
            },
        ]);
        let rows = session_manager_tree_rows(&items, &roots, &children, &expanded, false);
        assert_eq!(rows, expected);
        let rails = catalog::tree_rails(&rows);
        assert_eq!(rails[1], (vec![], false));
        if nested_expanded {
            assert_eq!(rails[2], (vec![true], true));
        }
        assert_eq!(rails[rows.len() - 3], (vec![], true));
    }
}

#[test]
fn session_tree_search_expands_matching_groups_and_drops_empty_ones() {
    let mut connection = saved_connection_fixture(SavedAuth::Agent);
    let items: Vec<_> = ["telnet session", "telnet session"]
        .into_iter()
        .map(|group| {
            connection.group = Some(group.to_string());
            SessionManagerDisplayItem::Connection(ConnectionInfo::from(&connection))
        })
        .collect();
    let roots = vec!["telnet session".into(), "ssh".into()];

    let rows = session_manager_tree_rows(&items, &roots, &HashMap::new(), &HashSet::new(), true);

    // A search must surface matches even though no group is expanded, and it
    // must not leave a header for a group whose items were filtered out.
    assert_eq!(
        rows,
        vec![
            SessionManagerTreeRow::Group {
                path: "telnet session".into(),
                depth: 0,
                expanded: true,
                has_children: true,
            },
            SessionManagerTreeRow::Item {
                item_index: 0,
                depth: 1,
            },
            SessionManagerTreeRow::Item {
                item_index: 1,
                depth: 1,
            },
        ]
    );
}

#[gpui::test]
fn session_tree_search_preserves_collapsed_groups_across_group_clicks_and_bulk_toggles(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::AppContext as _;

    let mut telnet = saved_connection_fixture(SavedAuth::Agent);
    telnet.id = "telnet-1".into();
    telnet.name = "Router".into();
    telnet.group = Some("telnet session".into());

    let mut ssh = saved_connection_fixture(SavedAuth::Agent);
    ssh.id = "ssh-1".into();
    ssh.name = "Bastion".into();
    ssh.group = Some("ssh".into());

    let all_items = vec![
        SessionManagerDisplayItem::Connection(ConnectionInfo::from(&telnet)),
        SessionManagerDisplayItem::Connection(ConnectionInfo::from(&ssh)),
    ];
    let matched_items = vec![all_items[0].clone()];
    let roots = vec!["telnet session".to_string(), "ssh".to_string()];
    let children = HashMap::new();

    // Start with "telnet session" collapsed and "ssh" expanded.
    let manager = cx.new(|_| {
        let mut state = SessionManagerState::default();
        state.expanded_groups.insert("ssh".into());
        state
    });

    // Enter search, click the collapsed group header, and trigger bulk expand/collapse.
    manager.update(cx, |state, cx| {
        state.search_query = "router".into();
        state.toggle_session_group_expanded("telnet session", cx);
        state.expand_all_session_groups(roots.iter().cloned().collect(), cx);
        state.collapse_all_session_groups(roots.iter().cloned().collect(), cx);
    });

    let during_search = manager.read_with(cx, |state, _| {
        session_manager_tree_rows(
            &matched_items,
            &roots,
            &children,
            &state.expanded_groups,
            state.search_active(),
        )
    });
    assert_eq!(
        during_search,
        vec![
            SessionManagerTreeRow::Group {
                path: "telnet session".into(),
                depth: 0,
                expanded: true,
                has_children: true,
            },
            SessionManagerTreeRow::Item {
                item_index: 0,
                depth: 1,
            },
        ]
    );

    // Clearing search must restore the exact pre-search disclosure state.
    manager.update(cx, |state, _| {
        state.search_query.clear();
    });
    let after_clear = manager.read_with(cx, |state, _| {
        session_manager_tree_rows(
            &all_items,
            &roots,
            &children,
            &state.expanded_groups,
            state.search_active(),
        )
    });
    assert_eq!(
        after_clear,
        vec![
            SessionManagerTreeRow::Group {
                path: "telnet session".into(),
                depth: 0,
                expanded: false,
                has_children: true,
            },
            SessionManagerTreeRow::Group {
                path: "ssh".into(),
                depth: 0,
                expanded: true,
                has_children: true,
            },
            SessionManagerTreeRow::Item {
                item_index: 1,
                depth: 1,
            },
        ]
    );

    // Once search is cleared, clicking the group header toggles normally again.
    manager.update(cx, |state, cx| {
        state.toggle_session_group_expanded("telnet session", cx);
    });
    assert!(manager.read_with(cx, |state, _| {
        state.expanded_groups.contains("telnet session")
    }));
}

#[test]
fn shift_range_selection_selects_contiguous_visible_rows() {
    let visible: Vec<SessionManagerSelectionTarget> = ["a", "b", "c", "d"]
        .into_iter()
        .map(|name| SessionManagerSelectionTarget::Connection(name.into()))
        .collect();
    let target = |name: &str| SessionManagerSelectionTarget::Connection(name.into());

    // Endpoints are included and the result keeps render order even when the
    // anchor sits below the target (clicking upwards must not reverse ranges).
    assert_eq!(
        session_manager_selection_range(&visible, &target("a"), &target("c")),
        Some(vec![target("a"), target("b"), target("c")]),
    );
    assert_eq!(
        session_manager_selection_range(&visible, &target("c"), &target("a")),
        Some(vec![target("a"), target("b"), target("c")]),
    );
    // An anchor equal to the target selects exactly that row.
    assert_eq!(
        session_manager_selection_range(&visible, &target("b"), &target("b")),
        Some(vec![target("b")]),
    );
    // Endpoints hidden by a collapsed group or search must yield None so the
    // caller degrades to a plain single-row selection instead of a bogus range.
    assert_eq!(
        session_manager_selection_range(&visible, &target("z"), &target("c")),
        None,
    );
    assert_eq!(
        session_manager_selection_range(&visible, &target("a"), &target("z")),
        None,
    );
    assert_eq!(
        session_manager_selection_range(&[], &target("a"), &target("a")),
        None,
    );
}

#[test]
fn session_targets_in_group_returns_nested_members_of_every_openable_type() {
    use SessionManagerOpenTarget as Open;
    let directory = tempfile::tempdir().unwrap();
    let store_path = directory.path().join("connections.json");
    // Saved connections and plugin profiles ride the persisted store format;
    // other profile types go through their upsert requests so fixture fields
    // stay compiler-checked.
    std::fs::write(
        &store_path,
        br#"{"connections":[
            {"id":"ssh-core","name":"Core SSH","host":"core.test","port":22,"username":"ops","auth":{"type":"agent"},"group":"Production","created_at":"2026-01-01T00:00:00Z"},
            {"id":"ssh-nested","name":"Nested SSH","host":"nested.test","port":22,"username":"ops","auth":{"type":"agent"},"group":"Production/Core","created_at":"2026-01-01T00:00:00Z"},
            {"id":"ssh-sibling","name":"Sibling SSH","host":"sibling.test","port":22,"username":"ops","auth":{"type":"agent"},"group":"Production-Backup","created_at":"2026-01-01T00:00:00Z"},
            {"id":"ssh-free","name":"Free SSH","host":"free.test","port":22,"username":"ops","auth":{"type":"agent"},"created_at":"2026-01-01T00:00:00Z"}
        ],
        "plugin_profiles":[
            {"id":"plugin-1","plugin_id":"hosts","type_id":"session","name":"Production Plugin","group":"Production","config":{},"credential_refs":{},"created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}
        ]}"#,
    )
    .unwrap();
    let mut store = ConnectionStore::load(&store_path).unwrap();
    store
        .upsert_serial_profile(SaveSerialProfileRequest {
            id: Some("serial-1".into()),
            name: "Production Console".into(),
            group: Some("Production".into()),
            port_path: "/dev/ttyUSB0".into(),
            ..SaveSerialProfileRequest::default()
        })
        .unwrap();
    store
        .upsert_ble_profile(SaveBleProfileRequest {
            id: Some("ble-1".into()),
            name: "Production Radio".into(),
            group: Some("Production".into()),
            service_uuid: "0000ffe0-0000-1000-8000-00805f9b34fb".into(),
            ..SaveBleProfileRequest::default()
        })
        .unwrap();
    store
        .upsert_local_terminal_profile(SaveLocalTerminalProfileRequest {
            id: Some("local-1".into()),
            name: "Production Shell".into(),
            group: Some("Production".into()),
            ..SaveLocalTerminalProfileRequest::default()
        })
        .unwrap();
    store
        .upsert_telnet_profile(SaveTelnetProfileRequest {
            id: Some("telnet-1".into()),
            name: "Production Router".into(),
            group: Some("Production".into()),
            host: "router.test".into(),
            port: 23,
            ..SaveTelnetProfileRequest::default()
        })
        .unwrap();
    let mut ftp = FtpProfile::new(
        "Production Files".into(),
        "files.test".into(),
        "ops".into(),
        FtpSecurity::Plain,
    );
    ftp.group = Some("Production".into());
    let ftp_id = store
        .upsert_ftp_profile(SaveFtpProfileRequest {
            profile: ftp,
            password: None,
            clear_password: false,
        })
        .unwrap()
        .id;
    store
        .upsert_mosh_profile(mosh_member(
            "mosh-1",
            "Production Mosh",
            "mosh.test",
            "Production",
        ))
        .unwrap();
    store
        .upsert_et_profile(et_member("et-1", "Production Et", "et.test", "Production"))
        .unwrap();
    store
        .upsert_standalone_sftp_profile(sftp_member("sftp-1", "Production Sftp", "Production"))
        .unwrap();
    store
        .upsert_remote_desktop_profile(SaveRemoteDesktopProfileRequest {
            id: Some("rdp-1".into()),
            name: "Production Desktop".into(),
            group: Some("Production".into()),
            protocol: oxideterm_remote_desktop::RemoteDesktopProtocol::Vnc,
            host: "desktop.test".into(),
            port: 5900,
            ..SaveRemoteDesktopProfileRequest::default()
        })
        .unwrap();
    let container_id = store
        .upsert_container_profile(SaveContainerProfileRequest {
            id: Some("container-1".into()),
            name: "Production Box".into(),
            group: Some("Production".into()),
            engine: oxideterm_docker::EngineTarget::DockerSocket {
                socket_path: "/var/run/docker.sock".into(),
            },
            container_name: "buildkit".into(),
            notes: None,
            icon: None,
            color: None,
            icon_background_color: None,
            namespace: None,
            pod_container: None,
            user: None,
            working_dir: None,
            launch: oxideterm_docker::ContainerLaunchMode::Shell { shell: None },
            terminal: ConnectionTerminalOptions::default(),
        })
        .unwrap()
        .id;

    // Direct members, nested-subgroup members and every profile family appear
    // in the store's normalized order (name-sorted per family, families in
    // enumeration order), while a prefix sibling group and ungrouped rows stay
    // out. Tunnels live in the forward store and can never be enumerated here.
    assert_eq!(
        session_targets_in_group(&store, "Production"),
        vec![
            Open::Connection("ssh-core".into()),
            Open::Connection("ssh-nested".into()),
            Open::Serial("serial-1".into()),
            Open::Ble("ble-1".into()),
            Open::LocalTerminal("local-1".into()),
            Open::Telnet("telnet-1".into()),
            Open::Ftp(ftp_id.clone()),
            Open::Mosh("mosh-1".into()),
            Open::Et("et-1".into()),
            Open::StandaloneSftp("sftp-1".into()),
            Open::RemoteDesktop("rdp-1".into()),
            Open::Plugin("plugin-1".into()),
            Open::Container(container_id.clone()),
        ]
    );
    assert_eq!(
        session_targets_in_group(&store, "Production/Core"),
        vec![Open::Connection("ssh-nested".into())]
    );
    assert_eq!(
        session_targets_in_group(&store, "Production-Backup"),
        vec![Open::Connection("ssh-sibling".into())]
    );
    assert_eq!(session_targets_in_group(&store, "Missing"), Vec::new());
}

#[test]
fn openable_group_paths_covers_ancestors_and_skips_declared_empty_groups() {
    let directory = tempfile::tempdir().unwrap();
    let store_path = directory.path().join("connections.json");
    std::fs::write(
        &store_path,
        br#"{"connections":[
            {"id":"ssh-1","name":"Web SSH","host":"web.test","port":22,"username":"ops","auth":{"type":"agent"},"group":"Fleet/Web","created_at":"2026-01-01T00:00:00Z"}
        ]}"#,
    )
    .unwrap();
    let mut store = ConnectionStore::load(&store_path).unwrap();
    store
        .upsert_serial_profile(SaveSerialProfileRequest {
            id: Some("serial-1".into()),
            name: "Edge Console".into(),
            group: Some("Edge".into()),
            port_path: "/dev/ttyUSB0".into(),
            ..SaveSerialProfileRequest::default()
        })
        .unwrap();
    store.ensure_group("Fleet/Tunnels".into()).unwrap();
    store.ensure_group("Empty".into()).unwrap();

    // A tunnels-only or fully empty folder must not enable Connect Group, and
    // "Fleet" qualifies only through its nested Web subgroup.
    let (_, dialog_groups) = groups::group_membership(&store, &[], false);
    assert_eq!(
        dialog_groups,
        HashSet::from([
            "Fleet".to_owned(),
            "Fleet/Web".to_owned(),
            "Edge".to_owned()
        ])
    );
    let (counts, openable) = groups::group_membership(&store, &[], true);
    assert_eq!(counts["Fleet"], 1);
    assert_eq!(counts["Fleet/Web"], 1);
    assert_eq!(openable, dialog_groups);
}

#[test]
fn connectable_group_paths_skips_tunnel_rows_and_covers_ancestors() {
    use SessionManagerOpenTarget as Open;
    let rows = [
        (Open::Connection("ssh-1".into()), "Fleet/Web"),
        (Open::Ble("ble-1".into()), "Fleet"),
        (Open::Tunnel("tunnel-1".into()), "Fleet/Tunnels"),
    ]
    .into_iter()
    .map(|(target, group)| {
        let mut row = CatalogRow::new(target, "profile");
        row.group = Some(group.into());
        row
    })
    .collect::<Vec<_>>();

    // The tunnel row must not qualify "Fleet/Tunnels" for a Connect Group.
    assert_eq!(
        catalog::connectable_group_paths(&rows),
        HashSet::from(["Fleet".to_owned(), "Fleet/Web".to_owned()])
    );
}

fn mosh_member(id: &str, name: &str, host: &str, group: &str) -> SaveMoshProfileRequest {
    SaveMoshProfileRequest {
        pre_connect_command: None,
        default_project_directory: None,
        id: Some(id.to_owned()),
        name: name.to_owned(),
        group: Some(group.to_owned()),
        notes: None,
        icon: None,
        color: None,
        icon_background_color: None,
        host: host.to_owned(),
        ssh_port: 22,
        username: "ops".to_owned(),
        auth: SavedAuth::Agent,
        proxy_chain: Vec::new(),
        server_executable: "mosh-server".to_owned(),
        udp_host_override: None,
        udp_port: MoshUdpPortSelection::Automatic,
        ip_family: MoshIpFamily::Auto,
        prediction: MoshPredictionMode::Adaptive,
        locale: None,
        terminal: ConnectionTerminalOptions::default(),
        identity_agent: None,
        legacy_ssh_compatibility: false,
        ssh_algorithms: SshAlgorithmPreferences::default(),
    }
}

fn et_member(id: &str, name: &str, host: &str, group: &str) -> SaveEtProfileRequest {
    SaveEtProfileRequest {
        default_project_directory: None,
        id: Some(id.to_owned()),
        name: name.to_owned(),
        group: Some(group.to_owned()),
        notes: None,
        icon: None,
        color: None,
        icon_background_color: None,
        host: host.to_owned(),
        ssh_port: 22,
        username: "ops".to_owned(),
        // A passphrase-less key resolves without any secret lookup; agent auth
        // would make `prepare_saved_et_open` demand credentials even for a
        // manual click, so the fixture mirrors the connectable case.
        auth: SavedAuth::Key {
            key_path: "/tmp/fixture-et.key".to_owned(),
            has_passphrase: false,
            passphrase_keychain_id: None,
            plaintext_passphrase: None,
        },
        proxy_chain: Vec::new(),
        et_port: 2022,
        et_host_override: None,
        server_executable: "etterminal".to_owned(),
        server_fifo: None,
        ip_family: EtIpFamily::Ipv4,
        disconnect_timeout_secs: None,
        jumphost: None,
        tunnels: Vec::new(),
        reverse_tunnels: Vec::new(),
        identity_agent: None,
        legacy_ssh_compatibility: false,
        ssh_algorithms: SshAlgorithmPreferences::default(),
        terminal: ConnectionTerminalOptions::default(),
        pre_connect_command: None,
        post_connect_command: None,
    }
}

fn sftp_member(id: &str, name: &str, group: &str) -> SaveStandaloneSftpProfileRequest {
    SaveStandaloneSftpProfileRequest {
        pre_connect_command: None,
        id: Some(id.to_owned()),
        name: name.to_owned(),
        group: Some(group.to_owned()),
        notes: None,
        icon: None,
        color: None,
        icon_background_color: None,
        host: "sftp.example.test".to_owned(),
        port: 22,
        username: "archive".to_owned(),
        auth: SavedAuth::Agent,
        connect_timeout_seconds: 30,
        proxy_chain: Vec::new(),
        upstream_proxy: SavedUpstreamProxyPolicy::Direct,
        proxy_command: None,
        identity_agent: None,
        legacy_ssh_compatibility: false,
        ssh_algorithms: SshAlgorithmPreferences::default(),
        initial_remote_path: None,
        transfer_mode: StandaloneSftpTransferMode::LocalRemote,
        secondary_endpoint: None,
    }
}

#[test]
fn plan_group_connect_skips_single_slot_and_interactive_members() {
    let directory = tempfile::tempdir().unwrap();
    let store_path = directory.path().join("connections.json");
    std::fs::write(
        &store_path,
        br#"{"ssh_login_credentials":[
            {"id":"shared-kbi","name":"Shared interactive","revision":"r1","auth":{"type":"keyboard_interactive"}}
        ],
        "connections":[
            {"id":"ssh-fresh","name":"Agent Fresh Host","host":"fresh.test","port":22,"username":"ops","auth":{"type":"agent"},"group":"Batch","created_at":"2026-01-01T00:00:00Z"},
            {"id":"ssh-agent","name":"Agent Known Host","host":"known.test","port":22,"username":"ops","auth":{"type":"agent"},"group":"Batch","created_at":"2026-01-01T00:00:00Z"},
            {"id":"ssh-empty","name":"Empty Password Host","host":"known.test","port":22,"username":"ops","auth":{"type":"password","empty_password":true},"group":"Batch","created_at":"2026-01-01T00:00:00Z"},
            {"id":"ssh-kbi","name":"Interactive Host","host":"known.test","port":22,"username":"ops","auth":{"type":"keyboard_interactive"},"group":"Batch","created_at":"2026-01-01T00:00:00Z"},
            {"id":"ssh-missing","name":"Missing Password Host","host":"known.test","port":22,"username":"ops","auth":{"type":"password"},"group":"Batch","created_at":"2026-01-01T00:00:00Z"},
            {"id":"ssh-routed","name":"Routed Host","host":"known.test","port":22,"username":"ops","auth":{"type":"agent"},"options":{"jump_host":"ssh-agent"},"group":"Batch","created_at":"2026-01-01T00:00:00Z"},
            {"id":"ssh-routed-no-sftp","name":"Routed No Sftp Host","host":"known.test","port":22,"username":"ops","auth":{"type":"agent"},"options":{"jump_host":"ssh-agent","ssh_tools":{"sftp":false}},"group":"Batch","created_at":"2026-01-01T00:00:00Z"},
            {"id":"ssh-revoked","name":"Revoked Host","host":"revoked.test","port":22,"username":"ops","auth":{"type":"agent"},"group":"Batch","created_at":"2026-01-01T00:00:00Z"},
            {"id":"ssh-shared","name":"Shared Interactive Host","host":"known.test","port":22,"username":"ops","auth":{"type":"shared","credential_id":"shared-kbi"},"group":"Batch","created_at":"2026-01-01T00:00:00Z"}
        ],
        "plugin_profiles":[
            {"id":"plugin-1","plugin_id":"hosts","type_id":"session","name":"Plugin Row","group":"Batch","config":{},"credential_refs":{},"created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}
        ]}"#,
    )
    .unwrap();
    let mut store = ConnectionStore::load(&store_path).unwrap();
    store
        .upsert_serial_profile(SaveSerialProfileRequest {
            id: Some("serial-1".into()),
            name: "Serial Row".into(),
            group: Some("Batch".into()),
            port_path: "/dev/ttyUSB0".into(),
            ..SaveSerialProfileRequest::default()
        })
        .unwrap();
    store
        .upsert_local_terminal_profile(SaveLocalTerminalProfileRequest {
            id: Some("local-1".into()),
            name: "Local Row".into(),
            group: Some("Batch".into()),
            ..SaveLocalTerminalProfileRequest::default()
        })
        .unwrap();
    store
        .upsert_telnet_profile(SaveTelnetProfileRequest {
            id: Some("telnet-1".into()),
            name: "Telnet Row".into(),
            group: Some("Batch".into()),
            host: "router.test".into(),
            port: 23,
            ..SaveTelnetProfileRequest::default()
        })
        .unwrap();
    let mut ftp = FtpProfile::new(
        "Files Row".into(),
        "files.test".into(),
        "ops".into(),
        FtpSecurity::Plain,
    );
    ftp.group = Some("Batch".into());
    store
        .upsert_ftp_profile(SaveFtpProfileRequest {
            profile: ftp,
            password: None,
            clear_password: false,
        })
        .unwrap();
    store
        .upsert_mosh_profile(mosh_member("mosh-1", "Mosh Row", "known.test", "Batch"))
        .unwrap();
    store
        .upsert_et_profile(et_member("et-1", "Et Row", "known.test", "Batch"))
        .unwrap();
    store
        .upsert_standalone_sftp_profile(sftp_member("sftp-cold", "Cold Sftp Row", "Batch"))
        .unwrap();
    store
        .upsert_standalone_sftp_profile(sftp_member("sftp-live", "Live Sftp Row", "Batch"))
        .unwrap();
    store
        .upsert_remote_desktop_profile(SaveRemoteDesktopProfileRequest {
            id: Some("rdp-gateway".into()),
            name: "Gateway Desktop".into(),
            group: Some("Batch".into()),
            protocol: oxideterm_remote_desktop::RemoteDesktopProtocol::Vnc,
            host: "gateway-desktop.test".into(),
            port: 5900,
            ssh_gateway_connection_id: Some("ssh-agent".into()),
            ..SaveRemoteDesktopProfileRequest::default()
        })
        .unwrap();
    store
        .upsert_remote_desktop_profile(SaveRemoteDesktopProfileRequest {
            id: Some("rdp-plain".into()),
            name: "Plain Desktop".into(),
            group: Some("Batch".into()),
            protocol: oxideterm_remote_desktop::RemoteDesktopProtocol::Vnc,
            host: "plain-desktop.test".into(),
            port: 5900,
            ..SaveRemoteDesktopProfileRequest::default()
        })
        .unwrap();
    store
        .upsert_container_profile(SaveContainerProfileRequest {
            id: Some("container-1".into()),
            name: "Container Row".into(),
            group: Some("Batch".into()),
            engine: oxideterm_docker::EngineTarget::DockerSocket {
                socket_path: "/var/run/docker.sock".into(),
            },
            container_name: "buildkit".into(),
            notes: None,
            icon: None,
            color: None,
            icon_background_color: None,
            namespace: None,
            pod_container: None,
            user: None,
            working_dir: None,
            launch: oxideterm_docker::ContainerLaunchMode::Shell { shell: None },
            terminal: ConnectionTerminalOptions::default(),
        })
        .unwrap();

    // known.test is pre-trusted; fresh.test is absent and revoked.test is a
    // marked @revoked entry (can_remove = false), so neither may cold-start.
    let known_hosts = KnownHostsIndex::from_snapshot(Some(KnownHostsSnapshot {
        path: PathBuf::new(),
        exists: true,
        entries: vec![
            KnownHostEntry {
                host: "known.test".to_owned(),
                port: Some(22),
                key_type: "ssh-ed25519".to_owned(),
                fingerprint: "fixture-fingerprint".to_owned(),
                can_remove: true,
            },
            KnownHostEntry {
                host: "revoked.test".to_owned(),
                port: Some(22),
                key_type: "ssh-ed25519".to_owned(),
                fingerprint: "revoked-fingerprint".to_owned(),
                can_remove: false,
            },
        ],
    }));
    let mut settings = PersistedSettings::default();
    settings.sftp.auto_open_on_connect = true;
    let decisions = plan_group_connect(
        &store,
        &settings,
        &I18n::new(Locale::En),
        "Batch",
        &known_hosts,
        &|id| id == "sftp-live",
    );
    let summary: Vec<String> = decisions
        .into_iter()
        .map(|decision| match decision {
            GroupConnectDecision::Open(GroupConnectLaunch::Ssh { id, config, .. }) => {
                format!("ssh-open:{id}:{}", config.host)
            }
            GroupConnectDecision::Open(GroupConnectLaunch::Mosh { config, .. }) => {
                format!("mosh-open:{}", config.host)
            }
            GroupConnectDecision::Open(GroupConnectLaunch::Et { config, .. }) => {
                format!("et-open:{}", config.host)
            }
            GroupConnectDecision::Open(GroupConnectLaunch::Desktop { profile, .. }) => {
                format!("desktop-open:{}", profile.id)
            }
            GroupConnectDecision::Open(GroupConnectLaunch::SftpExisting { id, .. }) => {
                format!("sftp-open:{id}")
            }
            GroupConnectDecision::Open(GroupConnectLaunch::Plain(target)) => {
                format!("plain:{target:?}")
            }
            GroupConnectDecision::ReuseOrSkip {
                id,
                name,
                open_sftp_on_connect,
                ..
            } => format!("reuse:{id}:{name}:sftp={open_sftp_on_connect}"),
            GroupConnectDecision::Skip { name } => format!("skip:{name}"),
        })
        .collect();

    // The batch-conflict contract: FTP never opens (shared form), routed,
    // password-gated, and untrusted/revoked SSH members only reuse (honoring
    // global SFTP auto-open and per-host ssh_tools.sftp), interactive auth
    // families are skipped by name, and prompt-free families open.
    assert_eq!(
        summary,
        vec![
            "reuse:ssh-fresh:Agent Fresh Host:sftp=true",
            "ssh-open:ssh-agent:known.test",
            "ssh-open:ssh-empty:known.test",
            "skip:Interactive Host",
            "reuse:ssh-missing:Missing Password Host:sftp=true",
            "reuse:ssh-revoked:Revoked Host:sftp=true",
            "reuse:ssh-routed:Routed Host:sftp=true",
            "reuse:ssh-routed-no-sftp:Routed No Sftp Host:sftp=false",
            "skip:Shared Interactive Host",
            "plain:Serial(\"serial-1\")",
            "plain:LocalTerminal(\"local-1\")",
            "plain:Telnet(\"telnet-1\")",
            "skip:Files Row",
            "mosh-open:known.test",
            "et-open:known.test",
            "skip:Cold Sftp Row",
            "sftp-open:sftp-live",
            "skip:Gateway Desktop",
            "desktop-open:rdp-plain",
            "plain:Plugin(\"plugin-1\")",
            "plain:Container(\"container-1\")",
        ]
    );
}

#[gpui::test]
fn expand_groups_by_default_preserves_manual_overrides_and_expands_new_groups(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::AppContext as _;

    let entity = cx.new(|_| SessionManagerState::default());
    let mut prod_item = CatalogRow::new(SessionManagerOpenTarget::Connection("c1".into()), "Prod");
    prod_item.group = Some("prod".into());
    let mut imported_item = CatalogRow::new(
        SessionManagerOpenTarget::Connection("c2".into()),
        "Imported",
    );
    imported_item.group = Some("imported".into());
    let items = vec![prod_item, imported_item];
    let roots = vec!["imported".to_string(), "prod".to_string()];
    let children = HashMap::new();

    let project_expanded = |state: &SessionManagerState| -> Vec<(String, bool)> {
        session_manager_tree_with_sources(
            &items,
            &roots,
            &children,
            state.expand_groups_by_default,
            &state.expanded_groups,
            &state.collapsed_groups,
            &[],
            &HashSet::new(),
            false,
        )
        .into_iter()
        .filter_map(|row| match row {
            SessionManagerTreeRow::Group { path, expanded, .. } => Some((path, expanded)),
            _ => None,
        })
        .collect()
    };

    entity.update(cx, |state, cx| {
        // Default off: both collapsed; manually expand "prod".
        assert_eq!(
            project_expanded(state),
            vec![("imported".into(), false), ("prod".into(), false)]
        );
        state.toggle_session_group_expanded("prod", cx);
        assert_eq!(
            project_expanded(state),
            vec![("imported".into(), false), ("prod".into(), true)]
        );

        // Enabling default expands newly introduced groups (like "imported") immediately.
        state.set_expand_groups_by_default(true, cx);
        assert_eq!(
            project_expanded(state),
            vec![("imported".into(), true), ("prod".into(), true)]
        );

        // Disabling default returns un-overridden groups to collapsed while keeping manual "prod".
        state.set_expand_groups_by_default(false, cx);
        assert_eq!(
            project_expanded(state),
            vec![("imported".into(), false), ("prod".into(), true)]
        );

        // Enabling default again and manually collapsing "imported" keeps "imported" collapsed.
        state.set_expand_groups_by_default(true, cx);
        state.toggle_session_group_expanded("imported", cx);
        assert_eq!(
            project_expanded(state),
            vec![("imported".into(), false), ("prod".into(), true)]
        );

        // Collapse All collapses every group even when expand_groups_by_default is enabled.
        let all = HashSet::from(["imported".to_string(), "prod".to_string()]);
        state.collapse_all_session_groups(all, cx);
        assert_eq!(
            project_expanded(state),
            vec![("imported".into(), false), ("prod".into(), false)]
        );
    });
}

#[test]
fn group_subtree_selection_and_tri_state_checkbox_cover_nested_groups() {
    use oxideterm_gpui_ui::CheckboxState;

    let mut prod_root = CatalogRow::new(
        SessionManagerOpenTarget::Connection("c-prod".into()),
        "Prod Root",
    );
    prod_root.group = Some("prod".into());

    let mut prod_nested = CatalogRow::new(
        SessionManagerOpenTarget::Connection("c-east".into()),
        "Prod East",
    );
    prod_nested.group = Some("prod/us-east".into());

    let mut sibling_prefix = CatalogRow::new(
        SessionManagerOpenTarget::Connection("c-sibling".into()),
        "Production Sibling",
    );
    sibling_prefix.group = Some("production".into());

    let mut read_only = CatalogRow::new(
        SessionManagerOpenTarget::SshConfig("ssh-cfg".into()),
        "SSH Config Host",
    );
    read_only.group = Some("prod".into());

    let items = vec![prod_root, prod_nested, sibling_prefix, read_only];
    let targets = group_selection_targets(&items)["prod"].to_vec();
    assert_eq!(
        targets,
        vec![
            SessionManagerSelectionTarget::Connection("c-prod".into()),
            SessionManagerSelectionTarget::Connection("c-east".into()),
        ]
    );

    let mut selected = HashSet::new();
    assert_eq!(
        selection_checkbox_state(&targets, &selected),
        CheckboxState::Unchecked
    );
    selected.insert(SessionManagerSelectionTarget::Connection("c-prod".into()));
    assert_eq!(
        selection_checkbox_state(&targets, &selected),
        CheckboxState::Indeterminate
    );
    selected.insert(SessionManagerSelectionTarget::Connection("c-east".into()));
    assert_eq!(
        selection_checkbox_state(&targets, &selected),
        CheckboxState::Checked
    );
}

#[gpui::test]
fn multi_select_mode_select_all_and_group_toggle_ignore_collapsed_visibility(
    cx: &mut gpui::TestAppContext,
) {
    use gpui::AppContext as _;
    let i18n = I18n::new(Locale::En);
    let c1 = SessionManagerSelectionTarget::Connection("c1".into());
    let c2 = SessionManagerSelectionTarget::Connection("c2".into());
    let c3 = SessionManagerSelectionTarget::Connection("c3".into());
    let entity = cx.new(|_| SessionManagerState::default());

    entity.update(cx, |state, cx| {
        // Simulate a collapsed folder: only c1 is visible, while c2 and c3 remain in the filtered catalog.
        state.set_session_manager_visible_selection_targets(vec![c1.clone()]);
        state.set_session_manager_all_selection_targets(vec![c1.clone(), c2.clone(), c3.clone()]);

        state.select_all_sessions(cx);
        assert!(state.multi_select_mode);
        assert_eq!(state.selected_items.len(), 3);

        // Background click in explicit multi-select mode must not wipe selected items.
        state.clear_session_manager_selection(cx);
        assert_eq!(state.selected_items.len(), 3);

        // Toggling select-all clears items while staying in explicit multi-select mode.
        state.toggle_select_all_sessions(cx);
        assert!(state.selected_items.is_empty());
        assert!(state.multi_select_mode);

        // Group toggle selects collapsed group targets and then unselects them on second click.
        state.toggle_group_selection(vec![c2.clone(), c3.clone()], cx);
        assert_eq!(
            state.selected_items,
            HashSet::from([c2.clone(), c3.clone()])
        );

        state.finish_batch_delete(2, &i18n, cx);
        assert!(state.selected_items.is_empty());
        assert!(!state.multi_select_mode);
    });
}

#[test]
fn catalog_protocol_badges_mark_ssh_and_other_connection_types() {
    use oxideterm_gpui_ui::StatusTone;

    let directory = tempfile::tempdir().unwrap();
    let store_path = directory.path().join("connections.json");
    std::fs::write(
        &store_path,
        br#"{"connections":[
            {"id":"ssh-1","name":"SSH Host","host":"ssh.test","port":22,"username":"ops","auth":{"type":"agent"},"group":"Prod","created_at":"2026-01-01T00:00:00Z"}
        ],
        "plugin_profiles":[
            {"id":"plugin-1","plugin_id":"hosts","type_id":"ssm","name":"SSM Host","group":"Prod","config":{},"credential_refs":{},"created_at":"2026-01-01T00:00:00Z","updated_at":"2026-01-01T00:00:00Z"}
        ]}"#,
    )
    .unwrap();
    let mut store = ConnectionStore::load(&store_path).unwrap();
    store
        .upsert_mosh_profile(mosh_member("mosh-1", "Mosh Host", "mosh.test", "Prod"))
        .unwrap();
    store
        .upsert_et_profile(et_member("et-1", "ET Host", "et.test", "Prod"))
        .unwrap();
    store
        .upsert_standalone_sftp_profile(sftp_member("sftp-1", "SFTP Host", "Prod"))
        .unwrap();
    let ftp_plain = FtpProfile::new(
        "FTP Plain".into(),
        "ftp.test".into(),
        "ops".into(),
        FtpSecurity::Plain,
    );
    store
        .upsert_ftp_profile(SaveFtpProfileRequest {
            profile: ftp_plain,
            password: None,
            clear_password: false,
        })
        .unwrap();
    let ftp_tls = FtpProfile::new(
        "FTPS TLS".into(),
        "ftps.test".into(),
        "ops".into(),
        FtpSecurity::ExplicitTls,
    );
    store
        .upsert_ftp_profile(SaveFtpProfileRequest {
            profile: ftp_tls,
            password: None,
            clear_password: false,
        })
        .unwrap();
    store
        .upsert_remote_desktop_profile(SaveRemoteDesktopProfileRequest {
            id: Some("rdp-1".into()),
            name: "RDP Host".into(),
            protocol: oxideterm_remote_desktop::RemoteDesktopProtocol::Rdp,
            host: "rdp.test".into(),
            port: 3389,
            ..SaveRemoteDesktopProfileRequest::default()
        })
        .unwrap();
    store
        .upsert_container_profile(SaveContainerProfileRequest {
            id: Some("kube-1".into()),
            name: "Kube Pod".into(),
            group: None,
            engine: oxideterm_docker::EngineTarget::Kube {
                context: Some("prod".into()),
                namespace: "default".into(),
            },
            container_name: "api-0".into(),
            notes: None,
            icon: None,
            color: None,
            icon_background_color: None,
            namespace: Some("default".into()),
            pod_container: None,
            user: None,
            working_dir: None,
            launch: oxideterm_docker::ContainerLaunchMode::Shell { shell: None },
            terminal: ConnectionTerminalOptions::default(),
        })
        .unwrap();

    let mut state = SessionManagerState::default();
    let frame = CatalogEnvironment::desktop_frame(&state, &store, None, true, None, false, true);
    let rows: HashMap<_, _> = frame
        .items
        .iter()
        .map(|row| (row.name.clone(), row))
        .collect();

    let expected: [(&str, Option<&str>, StatusTone); 9] = [
        ("SSH Host", Some("SSH"), StatusTone::Neutral),
        ("SSM Host", Some("SSM"), StatusTone::Neutral),
        ("Mosh Host", Some("MOSH"), StatusTone::Neutral),
        ("ET Host", Some("ET"), StatusTone::Neutral),
        ("SFTP Host", Some("SFTP"), StatusTone::Warning),
        ("FTP Plain", Some("FTP"), StatusTone::Warning),
        ("FTPS TLS", Some("FTPS"), StatusTone::Warning),
        ("RDP Host", Some("RDP"), StatusTone::Info),
        ("Kube Pod", Some("KUBE"), StatusTone::Success),
    ];

    for (name, badge, tone) in expected {
        let row = rows
            .get(name)
            .unwrap_or_else(|| panic!("missing catalog row for {name}"));
        assert_eq!(row.protocol_badge.as_deref(), badge, "badge for {name}");
        assert_eq!(row.protocol_badge_tone(), tone, "tone for {name}");
    }

    state.search_query = "SSH.TEST".into();
    let masked = CatalogEnvironment::desktop_frame(&state, &store, None, true, None, true, false);
    assert_eq!(
        masked.items.iter().map(|row| row.id()).collect::<Vec<_>>(),
        ["ssh-1"]
    );
    assert!(!masked.items[0].subtitle.contains("ssh.test"));
    assert_eq!(masked.items[0].protocol_badge, None);
    let shown = CatalogEnvironment::desktop_frame(&state, &store, None, true, None, false, true);
    assert_eq!(shown.items[0].subtitle, "ops@ssh.test:22");
    state.search_query = "beijing".into();
    assert!(
        CatalogEnvironment::desktop_frame(&state, &store, None, true, None, false, true)
            .items
            .is_empty()
    );
    store.rename_connection("ssh-1", "北京".into()).unwrap();
    let renamed = CatalogEnvironment::desktop_frame(&state, &store, None, true, None, false, true);
    assert_eq!(
        renamed
            .items
            .iter()
            .map(|row| row.name.as_str())
            .collect::<Vec<_>>(),
        ["北京"]
    );
    store.rename_connection("ssh-1", "Tokyo".into()).unwrap();
    assert!(
        CatalogEnvironment::desktop_frame(&state, &store, None, true, None, false, true)
            .items
            .is_empty()
    );
}
