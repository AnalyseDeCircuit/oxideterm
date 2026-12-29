// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::rows::*;
use oxideterm_gpui_shell::sessions::group;
use oxideterm_settings::SessionSortOrder;
use oxideterm_ssh::NodeId;
use oxideterm_workspace::{ActiveSessionNode, ActiveSessionReadiness};
use std::collections::{HashMap, HashSet};
pub(super) fn sort_active_session_rows(
    rows: Vec<ActiveSessionSidebarRow>,
    order: SessionSortOrder,
    manual_order: &[String],
) -> Vec<ActiveSessionSidebarRow> {
    if order == SessionSortOrder::Default && manual_order.is_empty() {
        return rows;
    }
    let known: HashSet<_> = rows.iter().map(|row| row.node_id.clone()).collect();
    let names: Vec<_> = rows.iter().map(|row| row.title.to_lowercase()).collect();
    let mut siblings: HashMap<Option<NodeId>, Vec<usize>> = HashMap::new();
    for (index, row) in rows.iter().enumerate() {
        let parent = row
            .parent_id
            .as_ref()
            .filter(|id| known.contains(id))
            .cloned();
        siblings.entry(parent).or_default().push(index);
    }
    let readiness = |row: &ActiveSessionSidebarRow| match row.node_view.readiness {
        ActiveSessionReadiness::Ready => 0,
        ActiveSessionReadiness::Connecting => 1,
        ActiveSessionReadiness::Error => 2,
        ActiveSessionReadiness::Disconnected => 3,
    };
    let ranks: HashMap<_, _> = manual_order
        .iter()
        .enumerate()
        .map(|(i, id)| (id.as_str(), i))
        .collect();
    for group in siblings.values_mut() {
        group.sort_by(|a, b| match order {
            SessionSortOrder::NameAscending => names[*a].cmp(&names[*b]),
            SessionSortOrder::NameDescending => names[*b].cmp(&names[*a]),
            SessionSortOrder::ConnectedFirst => readiness(&rows[*a])
                .cmp(&readiness(&rows[*b]))
                .then_with(|| names[*a].cmp(&names[*b])),
            SessionSortOrder::Default => ranks
                .get(rows[*a].node_id.0.as_str())
                .copied()
                .unwrap_or(usize::MAX)
                .cmp(
                    &ranks
                        .get(rows[*b].node_id.0.as_str())
                        .copied()
                        .unwrap_or(usize::MAX),
                ),
        });
    }
    let roots = siblings.remove(&None).unwrap_or_default();
    let mut pending: Vec<_> = roots
        .iter()
        .enumerate()
        .rev()
        .map(|(position, index)| (*index, 0, position + 1 == roots.len()))
        .collect();
    let mut output = Vec::with_capacity(rows.len());
    let mut rows: Vec<_> = rows.into_iter().map(Some).collect();
    // Walk sorted sibling groups in preorder so descendants always follow their parent.
    while let Some((index, depth, is_last)) = pending.pop() {
        let mut row = rows[index].take().unwrap();
        row.depth = depth;
        row.is_last = is_last;
        if let Some(children) = siblings.remove(&Some(row.node_id.clone())) {
            pending.extend(
                children
                    .iter()
                    .enumerate()
                    .rev()
                    .map(|(position, index)| (*index, depth + 1, position + 1 == children.len())),
            );
        }
        output.push(row);
    }
    output
}

pub(super) fn filter_active_session_rows(
    mut rows: Vec<ActiveSessionSidebarRow>,
    query: &str,
) -> Vec<ActiveSessionSidebarRow> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return rows;
    }
    let parents: HashMap<_, _> = rows
        .iter()
        .map(|row| (row.node_id.clone(), row.parent_id.clone()))
        .collect();
    let mut retained = HashSet::new();
    for row in &rows {
        let protocol = if matches!(row.terminal_group, Some(TerminalGroup::Discovery(_))) {
            "discovery".to_string()
        } else if row.terminal_group.is_some() {
            "local".to_string()
        } else if let Some(session) = &row.plugin_session {
            format!(
                "plugin {} {}",
                session.plugin_id,
                session.badge.as_deref().unwrap_or("")
            )
        } else {
            row.standalone_session
                .as_ref()
                .map(|session| format!("{:?}", session.kind))
                .unwrap_or_else(|| "ssh".into())
        };
        let text = format!(
            "{} {} {} {} {}",
            row.title, row.host, row.username, row.port, protocol
        )
        .to_lowercase();
        if query.split_whitespace().all(|term| text.contains(term)) {
            let mut next = Some(row.node_id.clone());
            while let Some(id) = next {
                if !retained.insert(id.clone()) {
                    break;
                }
                next = parents.get(&id).cloned().flatten();
            }
        }
    }
    rows.retain(|row| retained.contains(&row.node_id));
    let last_children: HashMap<_, _> = rows
        .iter()
        .map(|row| (row.parent_id.clone(), row.node_id.clone()))
        .collect();
    for row in &mut rows {
        row.is_last = last_children.get(&row.parent_id) == Some(&row.node_id);
        row.has_children = last_children.contains_key(&Some(row.node_id.clone()));
    }
    rows
}

const SESSION_HOST_GROUP_ID_PREFIX: &str = "session-host-group:";
/// Separator between host and user keys inside a synthetic user row id. A
/// control character cannot appear in a DNS name or username, so ids stay
/// collision-free against real node ids.
const SESSION_HOST_GROUP_ID_SEPARATOR: char = '\u{1}';
fn readiness_rank(readiness: &ActiveSessionReadiness) -> u8 {
    match readiness {
        ActiveSessionReadiness::Ready => 0,
        ActiveSessionReadiness::Connecting => 1,
        ActiveSessionReadiness::Error => 2,
        ActiveSessionReadiness::Disconnected => 3,
    }
}

fn readiness_from_rank(rank: u8) -> ActiveSessionReadiness {
    match rank {
        0 => ActiveSessionReadiness::Ready,
        1 => ActiveSessionReadiness::Connecting,
        2 => ActiveSessionReadiness::Error,
        _ => ActiveSessionReadiness::Disconnected,
    }
}

fn aggregate_group_readiness<'a>(
    members: impl Iterator<Item = &'a ActiveSessionSidebarRow>,
) -> ActiveSessionReadiness {
    // Only ConnectedFirst ordering reads this value; the group rows never draw
    // a status dot. Report the healthiest member so a group hides nothing.
    members
        .map(|row| readiness_rank(&row.node_view.readiness))
        .min()
        .map(readiness_from_rank)
        .unwrap_or(ActiveSessionReadiness::Disconnected)
}

pub(super) fn host_group_row_id(host_key: &str) -> NodeId {
    NodeId::new(format!("{SESSION_HOST_GROUP_ID_PREFIX}{host_key}"))
}

pub(super) fn user_group_row_id(host_key: &str, user_key: &str) -> NodeId {
    NodeId::new(format!(
        "{SESSION_HOST_GROUP_ID_PREFIX}{host_key}{SESSION_HOST_GROUP_ID_SEPARATOR}{user_key}"
    ))
}

/// Synthetic ids must never collide with a real node id: restored session-tree
/// snapshots are unvalidated strings, and a duplicate id would let the collapsed
/// host filter hide rows that belong to a real node.
fn unique_session_group_row_id(base: NodeId, taken: &mut HashSet<String>) -> NodeId {
    if taken.insert(base.0.clone()) {
        return base;
    }
    let mut suffix = 2u32;
    loop {
        let candidate = format!("{}#{}", base.0, suffix);
        if taken.insert(candidate.clone()) {
            return NodeId::new(candidate);
        }
        suffix += 1;
    }
}

/// Groups rows and applies the configured ordering to the groups. Manual order
/// only ranks real node ids, so the default mode must not re-sort grouped rows:
/// doing so would rank every synthetic id last and push the draggable
/// local/standalone rows above all host groups.
pub(super) fn arrange_active_session_group_rows(
    rows: Vec<ActiveSessionSidebarRow>,
    sort_order: SessionSortOrder,
    manual_order: &[String],
) -> Vec<ActiveSessionSidebarRow> {
    let grouped = group_active_session_rows_by_host_user(rows);
    if sort_order == SessionSortOrder::Default {
        // `manual_order` is deliberately ignored: it ranks real node ids, and a
        // synthetic group id would rank last, pushing ranked pass-through rows
        // ahead of every group.
        return grouped;
    }
    sort_active_session_rows(grouped, sort_order, manual_order)
}

pub(super) fn group_active_session_rows_by_host_user(
    rows: Vec<ActiveSessionSidebarRow>,
) -> Vec<ActiveSessionSidebarRow> {
    let mut taken_ids = rows
        .iter()
        .map(|row| row.node_id.0.clone())
        .collect::<HashSet<_>>();
    let (hosts, passthrough) = group::cluster(rows, |row| {
        (row.terminal_group.is_none()
            && row.standalone_session.is_none()
            && row.plugin_session.is_none())
        .then_some((row.host.as_str(), row.username.as_str()))
    });

    let root_count = hosts.len() + passthrough.len();
    let host_count = hosts.len();
    let mut output = Vec::with_capacity(hosts.len() + root_count);
    for (host_position, host) in hosts.into_iter().enumerate() {
        let host_id = unique_session_group_row_id(host_group_row_id(&host.key), &mut taken_ids);
        let host_label = host.label.clone();
        let host_readiness =
            aggregate_group_readiness(host.users.iter().flat_map(|user| user.members.iter()));
        let user_count = host.users.len();
        let mut user_rows = Vec::with_capacity(user_count);
        for (user_position, user) in host.users.into_iter().enumerate() {
            let user_id = unique_session_group_row_id(
                user_group_row_id(&host.key, &user.key),
                &mut taken_ids,
            );
            let user_readiness = aggregate_group_readiness(user.members.iter());
            let user_connection_name = session_group_connection_name(&user.members);
            user_rows.push(ActiveSessionSidebarRow {
                node_id: user_id.clone(),
                parent_id: Some(host_id.clone()),
                saved_connection_id: None,
                title: user.label.clone(),
                host: host_label.clone(),
                username: user.key,
                port: 0,
                node_view: ActiveSessionNode {
                    id: user_id.0,
                    title: user.label.clone(),
                    port: 0,
                    terminal_ids: Vec::new(),
                    readiness: user_readiness,
                },
                depth: 1,
                is_last: user_position + 1 == user_count,
                has_children: false,
                terminal_group: None,
                active_local_session_count: 0,
                standalone_session: None,
                plugin_session: None,
                group: Some(SessionGroupRow {
                    user_level: true,
                    label: user.label,
                    connection_name: user_connection_name,
                    members: user.members,
                }),
            });
        }
        output.push(ActiveSessionSidebarRow {
            node_id: host_id.clone(),
            parent_id: None,
            saved_connection_id: None,
            title: host_label.clone(),
            host: host_label.clone(),
            username: String::new(),
            port: 0,
            node_view: ActiveSessionNode {
                id: host_id.0,
                title: host_label.clone(),
                port: 0,
                terminal_ids: Vec::new(),
                readiness: host_readiness,
            },
            depth: 0,
            // Depth and last-child flags are set here because the default sort
            // order early-returns without recomputing them.
            is_last: host_position + 1 == root_count,
            has_children: user_count > 0,
            terminal_group: None,
            active_local_session_count: 0,
            standalone_session: None,
            plugin_session: None,
            group: Some(SessionGroupRow {
                user_level: false,
                label: host_label,
                connection_name: None,
                members: Vec::new(),
            }),
        });
        output.extend(user_rows);
    }
    for (position, mut row) in passthrough.into_iter().enumerate() {
        row.parent_id = None;
        row.depth = 0;
        row.has_children = false;
        row.is_last = host_count + position + 1 == root_count;
        output.push(row);
    }
    output
}

pub(super) fn reordered_session_ids(
    rows: &[ActiveSessionSidebarRow],
    source: &NodeId,
    target: &NodeId,
) -> Option<Vec<String>> {
    if source == target {
        return None;
    }
    let source_row = rows.iter().find(|row| &row.node_id == source)?;
    let target_row = rows.iter().find(|row| &row.node_id == target)?;
    if source_row.parent_id != target_row.parent_id {
        return None;
    }
    let mut siblings: Vec<_> = rows
        .iter()
        .filter(|row| row.parent_id == source_row.parent_id)
        .map(|row| row.node_id.0.clone())
        .collect();
    let from = siblings.iter().position(|id| id == &source.0)?;
    let to = siblings.iter().position(|id| id == &target.0)?;
    let moved = siblings.remove(from);
    siblings.insert(to, moved);
    let mut reordered = siblings.into_iter();
    Some(
        rows.iter()
            .map(|row| {
                if row.parent_id == source_row.parent_id {
                    reordered.next().unwrap()
                } else {
                    row.node_id.0.clone()
                }
            })
            .collect(),
    )
}
