// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{
    CatalogAction, SessionManagerDropPlacement, SessionManagerOpenTarget,
    SessionManagerRowActionTarget, SessionManagerSelectionTarget, SessionSortField, SortDirection,
    session_group_path_is_within, session_manager_row_menu_selection_target,
};
use crate::icons::SessionIcon;
use oxideterm_gpui_ui::icons::LucideIcon;
use oxideterm_plugin_protocol::discovery::DiscoveryGroupSegment;
use std::{
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
};

/// Display metadata only. Hosts keep credentials, launch commands and protocol configuration
/// behind the stable target; none is needed by a virtual row or its context menu.
#[derive(Clone)]
pub struct CatalogRow {
    pub target: SessionManagerOpenTarget,
    /// Target IDs are scoped to a source, so discovered rows use a composite display ID.
    pub discovery_row_id: String,
    pub group_paths: Vec<Vec<DiscoveryGroupSegment>>,
    pub name: String,
    pub group: Option<String>,
    pub subtitle: String,
    pub host: String,
    pub port: u32,
    pub username: String,
    pub auth_label: String,
    pub last_used: Option<String>,
    /// Additional non-secret terms, such as a service name or device identifier.
    pub search_text: String,
    #[cfg(not(target_family = "wasm"))]
    pub pinyin: oxideterm_connections::PinyinSearchIndex,
    pub tags: Vec<String>,
    pub protocol_badge: Option<String>,
    pub active: bool,
    pub icon: SessionIcon,
    pub color: Option<String>,
    pub icon_background_color: Option<String>,
}

impl CatalogRow {
    pub fn new(target: SessionManagerOpenTarget, name: impl Into<String>) -> Self {
        use SessionManagerOpenTarget::*;
        let icon = match &target {
            Tunnel(_) => LucideIcon::Network,
            Plugin(_) => LucideIcon::Puzzle,
            Connection(_) | Discovery(_) => LucideIcon::Server,
            SshConfig(_) => LucideIcon::FileTerminal,
            Serial(_) => LucideIcon::Radio,
            Container(_) => LucideIcon::Docker,
            Ble(_) => LucideIcon::Bluetooth,
            LocalTerminal(_) | Telnet(_) => LucideIcon::Terminal,
            Ftp(_) | StandaloneSftp(_) => LucideIcon::FolderSync,
            Mosh(_) => LucideIcon::Wifi,
            Et(_) => LucideIcon::Terminal,
            RemoteDesktop(_) => LucideIcon::Monitor,
            Sqlite(_) => LucideIcon::Database,
        }
        .into();
        let name = name.into();
        Self {
            discovery_row_id: match &target {
                Discovery((source, target)) => {
                    format!("discovery:{}:{source}{target}", source.len())
                }
                _ => String::new(),
            },
            group_paths: Vec::new(),
            tags: Vec::new(),
            protocol_badge: None,
            active: false,
            target,
            #[cfg(not(target_family = "wasm"))]
            pinyin: oxideterm_connections::PinyinSearchIndex::from_fields([name.as_str()]),
            name,
            icon,
            group: None,
            subtitle: String::new(),
            host: String::new(),
            port: 0,
            username: String::new(),
            auth_label: String::new(),
            last_used: None,
            search_text: String::new(),
            color: None,
            icon_background_color: None,
        }
    }
    pub fn id(&self) -> &str {
        use SessionManagerOpenTarget::*;
        match &self.target {
            Tunnel(id) | Plugin(id) | Connection(id) | SshConfig(id) | Serial(id)
            | Container(id) | Ble(id) | LocalTerminal(id) | Telnet(id) | Ftp(id) | Mosh(id)
            | Et(id) | StandaloneSftp(id) | RemoteDesktop(id) | Sqlite(id) => id,
            Discovery(_) => &self.discovery_row_id,
        }
    }

    /// Maps each connection family to a subtle semantic tone for its micro-badge.
    pub fn protocol_badge_tone(&self) -> oxideterm_gpui_ui::StatusTone {
        use SessionManagerOpenTarget as Open;
        use oxideterm_gpui_ui::StatusTone;
        match &self.target {
            Open::RemoteDesktop(_) | Open::Sqlite(_) => StatusTone::Info,
            Open::StandaloneSftp(_) | Open::Ftp(_) => StatusTone::Warning,
            Open::Serial(_) | Open::Ble(_) | Open::Container(_) => StatusTone::Success,
            _ => StatusTone::Neutral,
        }
    }

    /// The row lives in `group` itself or a nested subgroup; `None` matches
    /// every row, mirroring an unfiltered catalog view.
    pub(super) fn in_group(&self, group: Option<&str>) -> bool {
        group.is_none_or(|g| {
            self.group
                .as_ref()
                .is_some_and(|p| session_group_path_is_within(p, g))
        })
    }

    /// Tunnels stay out of a Connect Group batch: they are driven by their own
    /// StartTunnels action.
    fn is_connect_batch_openable(&self) -> bool {
        !matches!(self.target, SessionManagerOpenTarget::Tunnel(_))
    }

    /// Connect Group membership: an openable row inside `group` or one of its
    /// nested subgroups.
    pub(super) fn is_group_connect_member(&self, group: &str) -> bool {
        self.is_connect_batch_openable() && self.in_group(Some(group))
    }
    pub(super) fn row_action_target(&self) -> SessionManagerRowActionTarget {
        use SessionManagerOpenTarget as Open;
        use SessionManagerRowActionTarget as Row;
        match &self.target {
            Open::Tunnel(id) => Row::Tunnel(id.clone()),
            Open::Plugin(id) => Row::Plugin(id.clone()),
            Open::Connection(id) => Row::Connection(id.clone()),
            Open::SshConfig(id) => Row::SshConfig(id.clone()),
            Open::Discovery(key) => Row::Discovery(key.clone()),
            Open::Serial(id) => Row::Serial(id.clone()),
            Open::Container(id) => Row::Container(id.clone()),
            Open::Ble(id) => Row::Ble(id.clone()),
            Open::LocalTerminal(id) => Row::LocalTerminal(id.clone()),
            Open::Telnet(id) => Row::Telnet(id.clone()),
            Open::Ftp(id) => Row::Ftp(id.clone()),
            Open::Mosh(id) => Row::Mosh(id.clone()),
            Open::Et(id) => Row::Et(id.clone()),
            Open::StandaloneSftp(id) => Row::StandaloneSftp(id.clone()),
            Open::RemoteDesktop(id) => Row::RemoteDesktop(id.clone()),
            Open::Sqlite(id) => Row::Sqlite(id.clone()),
        }
    }
}

/// Group paths with at least one openable (non-tunnel) member, including each
/// path's ancestors. The row-backed counterpart of the store-derived set in
/// `groups::group_membership`; menus read it after the content render has
/// taken the item list.
pub(super) fn connectable_group_paths(rows: &[CatalogRow]) -> HashSet<String> {
    let mut paths = HashSet::new();
    for group in rows
        .iter()
        .filter(|row| row.is_connect_batch_openable())
        .filter_map(|row| row.group.as_deref())
    {
        let mut path = group;
        loop {
            paths.insert(path.to_owned());
            let Some((parent, _)) = path.rsplit_once('/') else {
                break;
            };
            path = parent;
        }
    }
    paths
}

pub(super) trait CatalogEntry {
    fn id(&self) -> &str;
    fn name(&self) -> &str;
    fn group(&self) -> Option<&str>;
    fn discovery_source(&self) -> Option<&str>;
    fn group_paths(&self) -> &[Vec<DiscoveryGroupSegment>];
    fn last_used(&self) -> Option<String>;
    fn host(&self) -> &str;
    fn port_sort_key(&self) -> u32;
    fn username(&self) -> &str;
    fn auth_sort_key(&self) -> String;
    fn hash_details(&self, hasher: &mut DefaultHasher);
    fn icon_color(&self) -> Option<&str>;
    fn icon_background_color(&self) -> Option<&str>;
    fn selection_target(&self) -> Option<SessionManagerSelectionTarget>;
    fn hash_appearance(&self, hasher: &mut DefaultHasher);
}

impl CatalogRow {
    pub(super) fn matches_query(&self, query: &str) -> bool {
        #[cfg(not(target_family = "wasm"))]
        if self.pinyin.matches_query(query) {
            return true;
        }
        [
            &self.name,
            &self.subtitle,
            &self.host,
            &self.username,
            &self.auth_label,
            &self.search_text,
        ]
        .into_iter()
        .chain(self.group.iter())
        .chain(self.protocol_badge.iter())
        .chain(&self.tags)
        .any(|field| field.to_lowercase().contains(query))
            || (self.port != 0 && self.port.to_string().contains(query))
    }
}

impl CatalogEntry for std::sync::Arc<CatalogRow> {
    fn id(&self) -> &str {
        self.as_ref().id()
    }
    fn name(&self) -> &str {
        self.as_ref().name()
    }
    fn group(&self) -> Option<&str> {
        self.as_ref().group()
    }
    fn discovery_source(&self) -> Option<&str> {
        self.as_ref().discovery_source()
    }
    fn group_paths(&self) -> &[Vec<DiscoveryGroupSegment>] {
        self.as_ref().group_paths()
    }
    fn last_used(&self) -> Option<String> {
        self.as_ref().last_used()
    }
    fn host(&self) -> &str {
        self.as_ref().host()
    }
    fn port_sort_key(&self) -> u32 {
        self.as_ref().port_sort_key()
    }
    fn username(&self) -> &str {
        self.as_ref().username()
    }
    fn auth_sort_key(&self) -> String {
        self.as_ref().auth_sort_key()
    }
    fn hash_details(&self, hasher: &mut DefaultHasher) {
        self.as_ref().hash_details(hasher)
    }
    fn icon_color(&self) -> Option<&str> {
        self.as_ref().icon_color()
    }
    fn icon_background_color(&self) -> Option<&str> {
        self.as_ref().icon_background_color()
    }
    fn selection_target(&self) -> Option<SessionManagerSelectionTarget> {
        self.as_ref().selection_target()
    }
    fn hash_appearance(&self, hasher: &mut DefaultHasher) {
        self.as_ref().hash_appearance(hasher)
    }
}

impl CatalogEntry for CatalogRow {
    fn group_paths(&self) -> &[Vec<DiscoveryGroupSegment>] {
        &self.group_paths
    }
    fn discovery_source(&self) -> Option<&str> {
        match &self.target {
            SessionManagerOpenTarget::Discovery((source, _)) => Some(source),
            _ => None,
        }
    }
    fn hash_appearance(&self, hasher: &mut DefaultHasher) {
        std::mem::discriminant(&self.target).hash(hasher);
        match self.icon {
            SessionIcon::Lucide(icon) => icon.path(),
            SessionIcon::Distro(icon) => icon.path,
        }
        .hash(hasher);
        if self.active || self.protocol_badge.is_some() {
            self.active.hash(hasher);
            self.protocol_badge.hash(hasher);
        }
    }
    fn id(&self) -> &str {
        self.id()
    }
    fn name(&self) -> &str {
        &self.name
    }
    fn group(&self) -> Option<&str> {
        self.group.as_deref()
    }
    fn last_used(&self) -> Option<String> {
        self.last_used.clone()
    }
    fn host(&self) -> &str {
        &self.host
    }
    fn port_sort_key(&self) -> u32 {
        self.port
    }
    fn username(&self) -> &str {
        &self.username
    }
    fn auth_sort_key(&self) -> String {
        self.auth_label.clone()
    }
    fn hash_details(&self, hasher: &mut DefaultHasher) {
        self.subtitle.hash(hasher);
        self.last_used.hash(hasher);
    }
    fn icon_color(&self) -> Option<&str> {
        self.color.as_deref()
    }
    fn icon_background_color(&self) -> Option<&str> {
        self.icon_background_color.as_deref()
    }
    fn selection_target(&self) -> Option<SessionManagerSelectionTarget> {
        session_manager_row_menu_selection_target(&self.row_action_target())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TunnelDisplayStatus {
    Starting,
    Active,
    Suspended,
    #[default]
    Stopped,
    Error,
}
impl TunnelDisplayStatus {
    pub fn can_stop(self) -> bool {
        matches!(self, Self::Starting | Self::Active | Self::Suspended)
    }
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SessionManagerGridRow {
    SectionHeader {
        title: String,
        item_count: usize,
    },
    RecentItems {
        item_indices: Vec<usize>,
        is_last_in_section: bool,
    },
    Cards {
        item_indices: Vec<usize>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq, Hash)]
pub struct DiscoveryCatalogGroup {
    pub id: String,
    pub name: String,
    pub failed: bool,
    pub hint: Option<String>,
}

impl DiscoveryCatalogGroup {
    pub(super) fn menu_actions(&self) -> Vec<(&'static str, &'static str, CatalogAction)> {
        vec![
            (
                if self.failed {
                    "settings_view.help.retry"
                } else {
                    "settings_view.known_hosts.refresh"
                },
                "lucide/refresh-cw.svg",
                CatalogAction::RefreshDiscovery(self.id.clone()),
            ),
            (
                "settings_view.discovery.edit_source",
                "lucide/pencil.svg",
                CatalogAction::EditDiscoverySource(self.id.clone()),
            ),
        ]
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SessionManagerTreeRow {
    DiscoveryGroup {
        group: DiscoveryCatalogGroup,
        expanded: bool,
        count: usize,
    },
    DiscoverySubgroup {
        key: Vec<String>,
        label: String,
        count: usize,
        expanded: bool,
    },
    DiscoveryStatus(String),
    Group {
        path: String,
        depth: usize,
        expanded: bool,
        has_children: bool,
    },
    Item {
        item_index: usize,
        depth: usize,
    },
}

impl SessionManagerTreeRow {
    pub fn depth(&self) -> usize {
        match self {
            Self::Group { depth, .. } | Self::Item { depth, .. } => *depth,
            Self::DiscoveryGroup { .. } => 0,
            Self::DiscoveryStatus(_) => 1,
            Self::DiscoverySubgroup { key, .. } => key.len() - 1,
        }
    }
}

pub(super) fn group_tree_from_paths(
    paths: HashSet<String>,
) -> (Vec<String>, HashMap<String, Vec<String>>) {
    group_tree_from_paths_with_order(paths, &[])
}

pub(super) fn group_tree_from_paths_with_order(
    paths: HashSet<String>,
    group_manual_order: &[String],
) -> (Vec<String>, HashMap<String, Vec<String>>) {
    let mut sorted = paths.into_iter().collect::<Vec<_>>();
    sorted.sort();
    let mut roots = Vec::new();
    let mut children: HashMap<String, Vec<String>> = HashMap::new();
    for path in sorted {
        if let Some((parent, _name)) = path.rsplit_once('/') {
            children.entry(parent.to_string()).or_default().push(path);
        } else {
            roots.push(path);
        }
    }
    if !group_manual_order.is_empty() {
        let rank: HashMap<&str, usize> = group_manual_order
            .iter()
            .enumerate()
            .map(|(index, key)| (key.as_str(), index))
            .collect();
        let sort_siblings = |siblings: &mut Vec<String>| {
            siblings.sort_by_key(|path| rank.get(path.as_str()).copied().unwrap_or(usize::MAX));
        };
        sort_siblings(&mut roots);
        for child_list in children.values_mut() {
            sort_siblings(child_list);
        }
    }
    (roots, children)
}

/// Inserts `moved_keys` immediately before or after `target_key` inside the
/// container described by `visible_siblings`, anchoring all visible siblings
/// in `manual_order` without disturbing the relative order of other containers.
pub fn reorder_manual_keys(
    manual_order: &mut Vec<String>,
    visible_siblings: &[String],
    moved_keys: &[String],
    target_key: &str,
    placement: SessionManagerDropPlacement,
) -> bool {
    let mut moved = Vec::new();
    let mut moved_set = HashSet::new();
    for key in moved_keys {
        if key == target_key {
            return false;
        }
        if moved_set.insert(key.as_str()) {
            moved.push(key.as_str());
        }
    }
    if moved.is_empty() {
        return false;
    }

    let mut container_order = Vec::with_capacity(visible_siblings.len() + moved.len());
    let mut seen_container = HashSet::new();
    for key in visible_siblings {
        if !moved_set.contains(key.as_str()) && seen_container.insert(key.as_str()) {
            container_order.push(key.as_str());
        }
    }
    let Some(target_index) = container_order.iter().position(|key| *key == target_key) else {
        return false;
    };
    let insert_at = match placement {
        SessionManagerDropPlacement::Before => target_index,
        SessionManagerDropPlacement::After => target_index + 1,
    };
    container_order.splice(insert_at..insert_at, moved);

    let touched: HashSet<_> = container_order.iter().copied().collect();
    let anchor = manual_order
        .iter()
        .position(|key| touched.contains(key.as_str()))
        .unwrap_or(manual_order.len());
    if manual_order[anchor..]
        .iter()
        .take(container_order.len())
        .map(String::as_str)
        .eq(container_order.iter().copied())
        && !manual_order
            .iter()
            .skip(anchor + container_order.len())
            .any(|key| touched.contains(key.as_str()))
    {
        return false;
    }
    manual_order.retain(|key| !touched.contains(key.as_str()));
    manual_order.splice(
        anchor..anchor,
        container_order.into_iter().map(str::to_owned),
    );
    true
}

pub fn rename_group_in_manual_order(
    group_manual_order: &mut Vec<String>,
    old_path: &str,
    new_path: &str,
) -> bool {
    let mut changed = false;
    for entry in group_manual_order.iter_mut() {
        if entry == old_path {
            *entry = new_path.to_owned();
            changed = true;
        } else if let Some(rest) = entry
            .strip_prefix(old_path)
            .and_then(|rest| rest.strip_prefix('/'))
        {
            *entry = format!("{new_path}/{rest}");
            changed = true;
        }
    }
    changed
}

pub fn remove_group_from_manual_order(
    group_manual_order: &mut Vec<String>,
    deleted_path: &str,
) -> bool {
    let before = group_manual_order.len();
    group_manual_order.retain(|entry| !session_group_path_is_within(entry, deleted_path));
    group_manual_order.len() != before
}

pub(super) fn tree_rails(rows: &[SessionManagerTreeRow]) -> Vec<(Vec<bool>, bool)> {
    // The next row at the same or a shallower depth decides whether a rail ends.
    let mut next = Vec::new();
    let mut rails = vec![(Vec::new(), true); rows.len()];
    for (index, row) in rows.iter().enumerate().rev() {
        let depth = row.depth();
        while next.last().is_some_and(|d| *d > depth) {
            next.pop();
        }
        rails[index].1 = next.last() != Some(&depth);
        next.push(depth);
    }
    let mut ancestors = Vec::new();
    for (row, (outer, last)) in rows.iter().zip(&mut rails) {
        let depth = row.depth();
        ancestors.resize(depth, false);
        if depth > 1 {
            outer.extend_from_slice(&ancestors[1..]);
        }
        ancestors.push(depth > 0 && !*last);
    }
    rails
}

pub fn session_manager_tree_row_rails(
    rows: &[SessionManagerTreeRow],
    target_index: usize,
) -> (Vec<bool>, bool) {
    tree_rails(rows)
        .into_iter()
        .nth(target_index)
        .unwrap_or((Vec::new(), true))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionManagerItemPointerAction {
    None,
    Open,
    SelectReplace,
    SelectToggle,
    SelectRange,
}

/// Index selectable targets once for all ancestor checkboxes.
pub(super) fn group_selection_targets<T: CatalogEntry>(
    items: &[T],
) -> HashMap<String, std::sync::Arc<[SessionManagerSelectionTarget]>> {
    let mut groups = HashMap::<&str, Vec<SessionManagerSelectionTarget>>::new();
    let mut seen = HashSet::new();
    for item in items {
        let Some(target) = item.selection_target() else {
            continue;
        };
        let mut path = item.group();
        while let Some(group) = path {
            if seen.insert((group, target.clone())) {
                groups.entry(group).or_default().push(target.clone());
            }
            path = group.rsplit_once('/').map(|(parent, _)| parent);
        }
    }
    groups
        .into_iter()
        .map(|(path, targets)| (path.to_owned(), targets.into()))
        .collect()
}

/// Computes checkbox state for a group or select-all target slice.
pub(super) fn selection_checkbox_state(
    targets: &[SessionManagerSelectionTarget],
    selected: &HashSet<SessionManagerSelectionTarget>,
) -> oxideterm_gpui_ui::CheckboxState {
    if targets.is_empty() {
        return oxideterm_gpui_ui::CheckboxState::Unchecked;
    }
    let selected_count = targets
        .iter()
        .filter(|target| selected.contains(*target))
        .count();
    if selected_count == 0 {
        oxideterm_gpui_ui::CheckboxState::Unchecked
    } else if selected_count == targets.len() {
        oxideterm_gpui_ui::CheckboxState::Checked
    } else {
        oxideterm_gpui_ui::CheckboxState::Indeterminate
    }
}

/// Keeps card and list-row pointer behavior aligned across Session Manager layouts.
/// Double-click always opens; a single click on a selectable row replaces the
/// selection, Ctrl/Cmd (or active multi-select mode) toggles it, and Shift extends
/// from the anchor to this row.
pub fn session_manager_item_pointer_action(
    click_count: usize,
    selectable: bool,
    toggle: bool,
    shift: bool,
) -> SessionManagerItemPointerAction {
    match click_count {
        2 => SessionManagerItemPointerAction::Open,
        1 if selectable && shift => SessionManagerItemPointerAction::SelectRange,
        1 if selectable && toggle => SessionManagerItemPointerAction::SelectToggle,
        1 if selectable => SessionManagerItemPointerAction::SelectReplace,
        _ => SessionManagerItemPointerAction::None,
    }
}

pub(super) fn filtered_catalog(
    items: impl Iterator<Item = std::sync::Arc<CatalogRow>>,
    state: &super::SessionManagerState,
) -> Vec<std::sync::Arc<CatalogRow>> {
    let query = state.search_query.trim().to_lowercase();
    let mut items = items
        .filter(|item| query.is_empty() || item.matches_query(&query))
        .collect::<Vec<_>>();
    sort_session_manager_items_with_order(
        &mut items,
        state.sort_field,
        state.sort_direction,
        state.fallback_sort_field,
        state.fallback_sort_direction,
        &state.manual_order,
    );
    items
}

pub(super) fn sort_session_manager_items<T: CatalogEntry>(
    items: &mut [T],
    field: SessionSortField,
    direction: SortDirection,
) {
    sort_session_manager_items_with_order(
        items,
        field,
        direction,
        SessionSortField::LastUsed,
        SortDirection::Desc,
        &[],
    );
}

pub(super) fn sort_session_manager_items_with_order<T: CatalogEntry>(
    items: &mut [T],
    field: SessionSortField,
    direction: SortDirection,
    fallback_field: SessionSortField,
    fallback_direction: SortDirection,
    manual_order: &[String],
) {
    fn sort<T: CatalogEntry, K: Ord>(
        items: &mut [T],
        direction: SortDirection,
        primary_key: impl Fn(&T) -> K,
    ) {
        // Cache normalized text for this sort only; display settings and item
        // edits remain visible immediately without persistent invalidation state.
        let key = |item: &T| {
            (
                primary_key(item),
                item.name().to_lowercase(),
                item.id().to_owned(),
            )
        };
        match direction {
            SortDirection::Asc => items.sort_by_cached_key(key),
            SortDirection::Desc => items.sort_by_cached_key(|item| std::cmp::Reverse(key(item))),
        }
    }
    match field {
        SessionSortField::Custom => {
            let fallback = if fallback_field == SessionSortField::Custom {
                SessionSortField::LastUsed
            } else {
                fallback_field
            };
            sort_session_manager_items_with_order(
                items,
                fallback,
                fallback_direction,
                fallback,
                fallback_direction,
                &[],
            );
            if !manual_order.is_empty() {
                let rank: HashMap<&str, usize> = manual_order
                    .iter()
                    .enumerate()
                    .map(|(index, key)| (key.as_str(), index))
                    .collect();
                items.sort_by_cached_key(|item| {
                    item.selection_target()
                        .and_then(|target| rank.get(target.order_key().as_str()).copied())
                        .unwrap_or(usize::MAX)
                });
            }
        }
        SessionSortField::Name => sort(items, direction, |_| ()),
        SessionSortField::Host => sort(items, direction, |item| item.host().to_lowercase()),
        SessionSortField::Port => sort(items, direction, T::port_sort_key),
        SessionSortField::Username => sort(items, direction, |item| item.username().to_lowercase()),
        SessionSortField::AuthType => sort(items, direction, T::auth_sort_key),
        SessionSortField::Group => sort(items, direction, |item| {
            item.group().unwrap_or_default().to_lowercase()
        }),
        SessionSortField::LastUsed => sort(items, direction, T::last_used),
    }
}

pub(super) fn session_manager_grid_rows<T: CatalogEntry>(
    items: &[T],
    roots: &[String],
    recent_title: String,
    hosts_title: String,
    card_columns: usize,
    recent_columns: usize,
) -> Vec<SessionManagerGridRow> {
    let mut rows = Vec::new();
    let recent_indices = recent_session_item_indices(items);
    push_session_manager_grid_section(
        &mut rows,
        recent_title,
        &recent_indices,
        recent_columns,
        true,
    );

    // Route items through their ancestor paths once instead of scanning all
    // connections separately for each root's subtree. Indices retain display order.
    let mut grouped_items: HashMap<&str, Vec<usize>> = roots
        .iter()
        .map(|root| (root.as_str(), Vec::new()))
        .collect();
    let mut host_indices = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let mut group = item.group();
        if roots.is_empty() || group.is_none() {
            host_indices.push(index);
            continue;
        }
        while let Some(path) = group {
            if let Some(indices) = grouped_items.get_mut(path) {
                indices.push(index);
            }
            group = path.rsplit_once('/').map(|(parent, _)| parent);
        }
    }

    // Grid mode keeps each root group as one section containing its subtree.
    for group in roots {
        let group_indices = grouped_items
            .get(group.as_str())
            .map(Vec::as_slice)
            .unwrap_or_default();
        push_session_manager_grid_section(
            &mut rows,
            group_display_name(group),
            group_indices,
            card_columns,
            false,
        );
    }

    push_session_manager_grid_section(&mut rows, hosts_title, &host_indices, card_columns, false);
    rows
}

fn push_session_manager_grid_section(
    rows: &mut Vec<SessionManagerGridRow>,
    title: String,
    item_indices: &[usize],
    columns: usize,
    recent: bool,
) {
    if item_indices.is_empty() {
        return;
    }
    rows.push(SessionManagerGridRow::SectionHeader {
        title,
        item_count: item_indices.len(),
    });
    let chunk_count = item_indices.len().div_ceil(columns.max(1));
    for (row_index, chunk) in item_indices.chunks(columns.max(1)).enumerate() {
        if recent {
            rows.push(SessionManagerGridRow::RecentItems {
                item_indices: chunk.to_vec(),
                is_last_in_section: row_index + 1 == chunk_count,
            });
        } else {
            rows.push(SessionManagerGridRow::Cards {
                item_indices: chunk.to_vec(),
            });
        }
    }
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn session_manager_tree_rows<T: CatalogEntry>(
    items: &[T],
    roots: &[String],
    children: &HashMap<String, Vec<String>>,
    expanded_groups: &HashSet<String>,
    search_active: bool,
) -> Vec<SessionManagerTreeRow> {
    session_manager_tree_with_sources(
        items,
        roots,
        children,
        false,
        expanded_groups,
        &HashSet::new(),
        &[],
        &HashSet::new(),
        search_active,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn session_manager_tree_with_sources<T: CatalogEntry>(
    items: &[T],
    roots: &[String],
    children: &HashMap<String, Vec<String>>,
    expand_groups_by_default: bool,
    expanded_groups: &HashSet<String>,
    collapsed_groups: &HashSet<String>,
    sources: &[DiscoveryCatalogGroup],
    expanded_discovery: &HashSet<Vec<String>>,
    search_active: bool,
) -> Vec<SessionManagerTreeRow> {
    let mut discovery_items: HashMap<&str, Vec<usize>> = HashMap::new();
    // Index direct membership once; scanning every connection for each visible
    // group makes a tree repaint quadratic as saved connections accumulate.
    let mut grouped_items: HashMap<Option<&str>, Vec<usize>> = HashMap::new();
    for (index, item) in items.iter().enumerate() {
        if let Some(source) = item.discovery_source() {
            discovery_items.entry(source).or_default().push(index);
        } else {
            grouped_items.entry(item.group()).or_default().push(index);
        }
    }
    // Items are filtered before the tree is projected, so a collapsed group
    // would silently hide every match. While searching, collect the groups on
    // each matching item's ancestor path: those are the only groups worth
    // rendering, and they must ignore the saved disclosure state.
    let matching_groups = search_active.then(|| {
        let mut groups = HashSet::new();
        for group in items.iter().filter_map(CatalogEntry::group) {
            let mut path = Some(group);
            while let Some(current) = path {
                groups.insert(current);
                path = current.rsplit_once('/').map(|(parent, _)| parent);
            }
        }
        groups
    });
    let mut rows = Vec::new();
    for root in roots {
        push_session_manager_tree_group_rows(
            &mut rows,
            root,
            0,
            &grouped_items,
            children,
            expand_groups_by_default,
            expanded_groups,
            collapsed_groups,
            matching_groups.as_ref(),
        );
    }
    rows.extend(
        grouped_items
            .remove(&None)
            .unwrap_or_default()
            .into_iter()
            .map(|item_index| SessionManagerTreeRow::Item {
                item_index,
                depth: 0,
            }),
    );
    for group in sources {
        let indices = discovery_items
            .remove(group.id.as_str())
            .unwrap_or_default();
        if search_active && indices.is_empty() {
            continue;
        }
        let mut key = vec![group.id.clone()];
        let expanded = search_active || expanded_discovery.contains(&key);
        rows.push(SessionManagerTreeRow::DiscoveryGroup {
            group: group.clone(),
            expanded,
            count: indices.len(),
        });
        if expanded && let Some(hint) = &group.hint {
            rows.push(SessionManagerTreeRow::DiscoveryStatus(hint.clone()));
        }
        if expanded {
            let mut root = DiscoveryBranch::default();
            for index in indices {
                let paths = items[index].group_paths();
                if paths.is_empty() {
                    root.items.push(index);
                }
                for path in paths {
                    let mut branch = &mut root;
                    for segment in path {
                        branch =
                            branch
                                .children
                                .entry(&segment.id)
                                .or_insert_with(|| DiscoveryBranch {
                                    label: &segment.label,
                                    ..Default::default()
                                });
                        // All paths of a target are visited together, including shared ancestors.
                        if branch.last_member != Some(index) {
                            branch.count += 1;
                            branch.last_member = Some(index);
                        }
                    }
                    if branch.items.last() != Some(&index) {
                        branch.items.push(index);
                    }
                }
            }
            root.append_rows(&mut rows, &mut key, expanded_discovery, search_active);
        }
    }
    rows
}

#[derive(Default)]
struct DiscoveryBranch<'a> {
    label: &'a str,
    count: usize,
    last_member: Option<usize>,
    children: HashMap<&'a str, DiscoveryBranch<'a>>,
    items: Vec<usize>,
}

impl DiscoveryBranch<'_> {
    fn append_rows(
        self,
        rows: &mut Vec<SessionManagerTreeRow>,
        key: &mut Vec<String>,
        open: &HashSet<Vec<String>>,
        searching: bool,
    ) {
        let mut children: Vec<_> = self.children.into_iter().collect();
        children.sort_unstable_by_key(|(id, child)| (child.label, *id));
        for (id, child) in children {
            key.push(id.to_owned());
            let expanded = searching || open.contains(key);
            rows.push(SessionManagerTreeRow::DiscoverySubgroup {
                key: key.clone(),
                label: child.label.to_owned(),
                count: child.count,
                expanded,
            });
            if expanded {
                child.append_rows(rows, key, open, searching);
            }
            key.pop();
        }
        rows.extend(
            self.items
                .into_iter()
                .map(|item_index| SessionManagerTreeRow::Item {
                    item_index,
                    depth: key.len(),
                }),
        );
    }
}

/// Selectable tree rows in render order, used by Shift+click range selection.
pub(super) fn session_manager_tree_visible_targets<T: CatalogEntry>(
    rows: &[SessionManagerTreeRow],
    items: &[T],
) -> Vec<SessionManagerSelectionTarget> {
    rows.iter()
        .filter_map(|row| match row {
            SessionManagerTreeRow::Item { item_index, .. } => items
                .get(*item_index)
                .and_then(|item| item.selection_target()),
            SessionManagerTreeRow::Group { .. }
            | SessionManagerTreeRow::DiscoveryGroup { .. }
            | SessionManagerTreeRow::DiscoverySubgroup { .. }
            | SessionManagerTreeRow::DiscoveryStatus(_) => None,
        })
        .collect()
}

/// Selectable grid cards (and recent-strip items) in render order.
pub(super) fn session_manager_grid_visible_targets<T: CatalogEntry>(
    rows: &[SessionManagerGridRow],
    items: &[T],
) -> Vec<SessionManagerSelectionTarget> {
    rows.iter()
        .flat_map(|row| match row {
            SessionManagerGridRow::SectionHeader { .. } => Vec::new(),
            SessionManagerGridRow::RecentItems { item_indices, .. }
            | SessionManagerGridRow::Cards { item_indices } => item_indices
                .iter()
                .filter_map(|index| items.get(*index).and_then(|item| item.selection_target()))
                .collect::<Vec<_>>(),
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn push_session_manager_tree_group_rows(
    rows: &mut Vec<SessionManagerTreeRow>,
    group: &str,
    depth: usize,
    grouped_items: &HashMap<Option<&str>, Vec<usize>>,
    children: &HashMap<String, Vec<String>>,
    expand_groups_by_default: bool,
    expanded_groups: &HashSet<String>,
    collapsed_groups: &HashSet<String>,
    matching_groups: Option<&HashSet<&str>>,
) {
    // A search must not leave an empty group header behind: it would suggest
    // the group still has results while every row inside it is filtered out.
    if matching_groups
        .as_ref()
        .is_some_and(|groups| !groups.contains(group))
    {
        return;
    }
    let group_item_indices = grouped_items
        .get(&Some(group))
        .map(Vec::as_slice)
        .unwrap_or_default();
    let child_groups = children.get(group).map(Vec::as_slice).unwrap_or_default();
    // Matches stay reachable even when the user collapsed their group; the
    // saved disclosure state only applies while no search is active.
    let expanded = matching_groups.is_some()
        || if expand_groups_by_default {
            !collapsed_groups.contains(group)
        } else {
            expanded_groups.contains(group)
        };
    let has_visible_child = child_groups.iter().any(|child| {
        matching_groups
            .as_ref()
            .is_none_or(|groups| groups.contains(child.as_str()))
    });
    rows.push(SessionManagerTreeRow::Group {
        path: group.to_string(),
        depth,
        expanded,
        has_children: !group_item_indices.is_empty() || has_visible_child,
    });
    if !expanded {
        return;
    }

    for child_group in child_groups {
        push_session_manager_tree_group_rows(
            rows,
            child_group,
            depth + 1,
            grouped_items,
            children,
            expand_groups_by_default,
            expanded_groups,
            collapsed_groups,
            matching_groups,
        );
    }
    rows.extend(
        group_item_indices
            .iter()
            .copied()
            .map(|item_index| SessionManagerTreeRow::Item {
                item_index,
                depth: depth + 1,
            }),
    );
}

fn recent_session_item_indices<T: CatalogEntry>(items: &[T]) -> Vec<usize> {
    const RECENT_SESSION_LIMIT: usize = 8;
    let mut candidates: Vec<_> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            item.last_used()
                .map(|time| (std::cmp::Reverse(time), index))
        })
        .collect();
    // Only the recent strip needs ordering. The original index breaks ties so
    // partial selection preserves the display order for equal timestamps.
    if candidates.len() > RECENT_SESSION_LIMIT {
        candidates.select_nth_unstable(RECENT_SESSION_LIMIT);
        candidates.truncate(RECENT_SESSION_LIMIT);
    }
    candidates.sort_unstable();
    candidates.into_iter().map(|(_, index)| index).collect()
}

pub(super) fn session_manager_display_item_signature<T: CatalogEntry>(item: &T) -> u64 {
    let mut hasher = DefaultHasher::new();
    item.hash_appearance(&mut hasher);
    item.id().hash(&mut hasher);
    item.name().hash(&mut hasher);
    item.group().hash(&mut hasher);
    item.hash_details(&mut hasher);
    item.icon_color().hash(&mut hasher);
    item.icon_background_color().hash(&mut hasher);
    hasher.finish()
}

pub(super) fn session_manager_grid_row_signature<T: CatalogEntry>(
    row: &SessionManagerGridRow,
    items: &[T],
) -> u64 {
    let mut hasher = DefaultHasher::new();
    match row {
        SessionManagerGridRow::SectionHeader { title, item_count } => {
            0_u8.hash(&mut hasher);
            title.hash(&mut hasher);
            item_count.hash(&mut hasher);
        }
        SessionManagerGridRow::RecentItems {
            item_indices,
            is_last_in_section,
        } => {
            1_u8.hash(&mut hasher);
            is_last_in_section.hash(&mut hasher);
            hash_session_manager_row_items(item_indices, items, &mut hasher);
        }
        SessionManagerGridRow::Cards { item_indices } => {
            2_u8.hash(&mut hasher);
            hash_session_manager_row_items(item_indices, items, &mut hasher);
        }
    }
    hasher.finish()
}

pub(super) fn session_manager_tree_row_signature<T: CatalogEntry>(
    row: &SessionManagerTreeRow,
    items: &[T],
) -> u64 {
    let mut hasher = DefaultHasher::new();
    match row {
        SessionManagerTreeRow::DiscoverySubgroup {
            key,
            label,
            expanded,
            count,
        } => {
            4_u8.hash(&mut hasher);
            (key, label, expanded, count).hash(&mut hasher);
        }
        SessionManagerTreeRow::DiscoveryStatus(message) => {
            3_u8.hash(&mut hasher);
            message.hash(&mut hasher);
        }
        SessionManagerTreeRow::DiscoveryGroup {
            group,
            expanded,
            count,
        } => {
            2_u8.hash(&mut hasher);
            (group, expanded, count).hash(&mut hasher);
        }
        SessionManagerTreeRow::Group {
            path,
            depth,
            expanded,
            has_children,
        } => {
            0_u8.hash(&mut hasher);
            path.hash(&mut hasher);
            depth.hash(&mut hasher);
            expanded.hash(&mut hasher);
            has_children.hash(&mut hasher);
        }
        SessionManagerTreeRow::Item { item_index, depth } => {
            1_u8.hash(&mut hasher);
            depth.hash(&mut hasher);
            if let Some(item) = items.get(*item_index) {
                session_manager_display_item_signature(item).hash(&mut hasher);
            }
        }
    }
    hasher.finish()
}

fn hash_session_manager_row_items<T: CatalogEntry>(
    item_indices: &[usize],
    items: &[T],
    hasher: &mut DefaultHasher,
) {
    for item_index in item_indices {
        if let Some(item) = items.get(*item_index) {
            session_manager_display_item_signature(item).hash(hasher);
        }
    }
}

pub fn group_display_name(group: &str) -> String {
    group.rsplit('/').next().unwrap_or(group).to_string()
}

pub fn collect_session_group_paths(
    roots: &[String],
    children: &HashMap<String, Vec<String>>,
    output: &mut HashSet<String>,
) {
    for root in roots {
        output.insert(root.clone());
        if let Some(child_groups) = children.get(root) {
            collect_session_group_paths(child_groups, children, output);
        }
    }
}
