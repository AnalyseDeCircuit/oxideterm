use std::fmt;

mod command_palette;
#[cfg(feature = "delivery")]
pub mod delivery;
pub mod forwarding;
pub mod layout_persistence;
pub mod session_retention;
#[cfg(not(target_family = "wasm"))]
pub mod shutdown;

pub use command_palette::{
    CommandPaletteMatch, CommandPaletteMode, PaletteSearchQuery, PaletteSearchText,
    command_palette_match, parse_command_palette_query,
};

pub const MAX_PANES_PER_TAB: usize = 16;
pub const MIN_PANE_FRACTION: f32 = 10.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct TerminalSessionId(pub u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct TabId(pub u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct PaneId(pub u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SplitDirection {
    Horizontal,
    Vertical,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TabKind {
    Workspace,
    LocalTerminal,
    SshTerminal,
    MoshTerminal,
    EtTerminal,
    FileManager,
    Graphics,
    Runtime,
    ConnectionPool,
    Topology,
    NotificationCenter,
    Sftp,
    Ide,
    Forwards,
    SessionManager,
    PluginManager,
    Plugin { plugin_id: String, tab_id: String },
    CloudSync,
    Knowledge,
    Sqlite,
    RemoteDesktop,
    Settings,
    Onboarding,
}

pub fn tab_background_key(kind: &TabKind) -> &'static str {
    match kind {
        TabKind::Workspace => "terminal",
        TabKind::LocalTerminal => "local_terminal",
        TabKind::SshTerminal => "terminal",
        TabKind::MoshTerminal => "terminal",
        TabKind::EtTerminal => "terminal",
        TabKind::FileManager => "file_manager",
        TabKind::Graphics => "graphics",
        TabKind::Runtime => "runtime",
        TabKind::ConnectionPool => "runtime",
        TabKind::Topology => "topology",
        TabKind::NotificationCenter => "notification_center",
        TabKind::Sftp => "sftp",
        TabKind::Ide => "ide",
        TabKind::Forwards => "forwards",
        TabKind::SessionManager => "session_manager",
        TabKind::PluginManager => "plugin_manager",
        TabKind::Plugin { .. } => "plugin",
        TabKind::CloudSync => "cloud_sync",
        TabKind::Knowledge => "knowledge",
        TabKind::Sqlite => "sqlite",
        TabKind::RemoteDesktop => "remote_desktop",
        TabKind::Settings => "settings",
        TabKind::Onboarding => "onboarding",
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TabTitleSource {
    Static,
    I18nKey(&'static str),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ActiveSessionReadiness {
    Ready,
    Connecting,
    Error,
    Disconnected,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActiveSessionNode {
    pub id: String,
    pub title: String,
    pub port: u16,
    pub terminal_ids: Vec<TerminalSessionId>,
    pub readiness: ActiveSessionReadiness,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActiveSessionStatus {
    Idle,
    Connecting,
    Connected,
    Active,
    Error,
}

impl ActiveSessionNode {
    pub fn has_terminals(&self) -> bool {
        !self.terminal_ids.is_empty()
    }

    pub fn status(&self) -> ActiveSessionStatus {
        match self.readiness {
            ActiveSessionReadiness::Connecting => ActiveSessionStatus::Connecting,
            ActiveSessionReadiness::Ready if self.has_terminals() => ActiveSessionStatus::Active,
            ActiveSessionReadiness::Ready => ActiveSessionStatus::Connected,
            ActiveSessionReadiness::Error => ActiveSessionStatus::Error,
            ActiveSessionReadiness::Disconnected => ActiveSessionStatus::Idle,
        }
    }
}

pub fn sort_active_session_nodes(nodes: &mut [ActiveSessionNode]) {
    nodes.sort_by(|left, right| {
        left.title
            .cmp(&right.title)
            .then_with(|| left.id.cmp(&right.id))
    });
}

#[derive(Clone, Debug)]
pub struct Tab {
    pub id: TabId,
    pub kind: TabKind,
    pub title: String,
    pub title_source: TabTitleSource,
    pub root_pane: Option<PaneNode>,
    pub active_pane_id: Option<PaneId>,
}

/// A split child keeps its layout share beside the node it sizes.
///
/// Keeping these values together makes it impossible for tree edits to leave
/// parallel child and size vectors with different lengths.
#[derive(Clone, Debug, PartialEq)]
pub struct PaneSplitChild {
    pub node: PaneNode,
    pub size: f32,
}

impl PaneSplitChild {
    pub fn new(node: PaneNode, size: f32) -> Self {
        Self { node, size }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum PaneNode {
    Page {
        pane_id: PaneId,
        tab_id: TabId,
    },
    Leaf {
        pane_id: PaneId,
        session_id: TerminalSessionId,
    },
    Group {
        id: PaneId,
        direction: SplitDirection,
        children: Vec<PaneSplitChild>,
    },
}

impl PaneNode {
    /// Arranges existing leaves without changing their pane or session identities.
    pub fn tiled(
        nodes: Vec<Self>,
        landscape: bool,
        mut next_group_id: impl FnMut() -> PaneId,
    ) -> Option<Self> {
        let count = nodes.len();
        if count == 0 {
            return None;
        }
        let across = (count as f32).sqrt().ceil() as usize;
        let bands = count.div_ceil(across);
        let (outer, inner) = if landscape {
            (SplitDirection::Vertical, SplitDirection::Horizontal)
        } else {
            (SplitDirection::Horizontal, SplitDirection::Vertical)
        };
        let mut remaining = nodes.into_iter();
        let mut rows = Vec::with_capacity(bands);
        for band in 0..bands {
            let row_count = remaining.len().div_ceil(bands - band);
            let mut row = remaining.by_ref().take(row_count).collect::<Vec<_>>();
            let node = if row.len() == 1 {
                row.pop().unwrap()
            } else {
                Self::Group {
                    id: next_group_id(),
                    direction: inner,
                    children: row
                        .into_iter()
                        .map(|node| PaneSplitChild::new(node, 100.0 / row_count as f32))
                        .collect(),
                }
            };
            rows.push(PaneSplitChild::new(node, 100.0 / bands as f32));
        }
        Some(if rows.len() == 1 {
            rows.pop().unwrap().node
        } else {
            Self::Group {
                id: next_group_id(),
                direction: outer,
                children: rows,
            }
        })
    }

    pub fn leaf(pane_id: PaneId, session_id: TerminalSessionId) -> Self {
        Self::Leaf {
            pane_id,
            session_id,
        }
    }

    pub fn page_id_for_pane(&self, target: PaneId) -> Option<TabId> {
        match self {
            Self::Page { pane_id, tab_id } if *pane_id == target => Some(*tab_id),
            Self::Group { children, .. } => children
                .iter()
                .find_map(|child| child.node.page_id_for_pane(target)),
            _ => None,
        }
    }

    pub fn page_pane(&self, target: TabId) -> Option<PaneId> {
        match self {
            Self::Page { pane_id, tab_id } if *tab_id == target => Some(*pane_id),
            Self::Group { children, .. } => children
                .iter()
                .find_map(|child| child.node.page_pane(target)),
            _ => None,
        }
    }

    pub fn collect_page_ids(&self, pages: &mut Vec<TabId>) {
        match self {
            Self::Page { tab_id, .. } => pages.push(*tab_id),
            Self::Group { children, .. } => {
                for child in children {
                    child.node.collect_page_ids(pages);
                }
            }
            _ => {}
        }
    }

    pub fn pane_count(&self) -> usize {
        match self {
            Self::Leaf { .. } | Self::Page { .. } => 1,
            Self::Group { children, .. } => {
                children.iter().map(|child| child.node.pane_count()).sum()
            }
        }
    }

    pub fn first_pane_id(&self) -> PaneId {
        match self {
            Self::Leaf { pane_id, .. } | Self::Page { pane_id, .. } => *pane_id,
            Self::Group { children, .. } => children[0].node.first_pane_id(),
        }
    }

    pub fn contains_pane(&self, target: PaneId) -> bool {
        match self {
            Self::Leaf { pane_id, .. } | Self::Page { pane_id, .. } => *pane_id == target,
            Self::Group { children, .. } => children
                .iter()
                .any(|child| child.node.contains_pane(target)),
        }
    }

    pub fn pane_id_for_session(&self, target: TerminalSessionId) -> Option<PaneId> {
        match self {
            Self::Leaf {
                pane_id,
                session_id,
            } if *session_id == target => Some(*pane_id),
            Self::Leaf { .. } | Self::Page { .. } => None,
            Self::Group { children, .. } => children
                .iter()
                .find_map(|child| child.node.pane_id_for_session(target)),
        }
    }

    pub fn session_id_for_pane(&self, target: PaneId) -> Option<TerminalSessionId> {
        match self {
            Self::Leaf {
                pane_id,
                session_id,
            } if *pane_id == target => Some(*session_id),
            Self::Leaf { .. } | Self::Page { .. } => None,
            Self::Group { children, .. } => children
                .iter()
                .find_map(|child| child.node.session_id_for_pane(target)),
        }
    }

    pub fn replace_session(
        &mut self,
        old_session_id: TerminalSessionId,
        new_pane_id: PaneId,
        new_session_id: TerminalSessionId,
    ) -> Option<PaneId> {
        match self {
            Self::Leaf {
                pane_id,
                session_id,
            } if *session_id == old_session_id => {
                let old_pane_id = *pane_id;
                *pane_id = new_pane_id;
                *session_id = new_session_id;
                Some(old_pane_id)
            }
            Self::Leaf { .. } | Self::Page { .. } => None,
            Self::Group { children, .. } => children.iter_mut().find_map(|child| {
                child
                    .node
                    .replace_session(old_session_id, new_pane_id, new_session_id)
            }),
        }
    }

    /// Visit each leaf in display order without a second lookup from pane to session.
    /// A page is a real focus target, but cannot be used as a terminal.
    pub fn visit_leaves(&self, visit: &mut impl FnMut(PaneId, Option<TerminalSessionId>)) {
        match self {
            Self::Leaf {
                pane_id,
                session_id,
            } => visit(*pane_id, Some(*session_id)),
            Self::Page { pane_id, .. } => visit(*pane_id, None),
            Self::Group { children, .. } => {
                for child in children {
                    child.node.visit_leaves(visit);
                }
            }
        }
    }
    pub fn collect_pane_ids(&self, panes: &mut Vec<PaneId>) {
        self.visit_leaves(&mut |id, _| panes.push(id));
    }
    pub fn collect_session_ids(&self, sessions: &mut Vec<TerminalSessionId>) {
        self.visit_leaves(&mut |_, session| {
            if let Some(id) = session {
                sessions.push(id)
            }
        });
    }

    pub fn split_active(
        &mut self,
        active_pane_id: PaneId,
        group_id: PaneId,
        direction: SplitDirection,
        new_pane_id: PaneId,
        new_session_id: TerminalSessionId,
    ) -> bool {
        self.split_active_with_node(
            active_pane_id,
            group_id,
            direction,
            Self::leaf(new_pane_id, new_session_id),
        )
    }

    /// Inserts an already-owned pane subtree without recreating its terminal sessions.
    pub fn split_active_with_node(
        &mut self,
        active_pane_id: PaneId,
        group_id: PaneId,
        direction: SplitDirection,
        new_node: PaneNode,
    ) -> bool {
        self.insert_beside(active_pane_id, group_id, direction, new_node, false)
    }

    /// The destination leaf and side are explicit so a drop never depends on current focus.
    pub fn insert_beside(
        &mut self,
        active_pane_id: PaneId,
        group_id: PaneId,
        direction: SplitDirection,
        new_node: PaneNode,
        before: bool,
    ) -> bool {
        match self {
            Self::Leaf { pane_id, .. } | Self::Page { pane_id, .. }
                if *pane_id == active_pane_id =>
            {
                let old = self.clone();
                let nodes = if before {
                    [new_node, old]
                } else {
                    [old, new_node]
                };
                *self = Self::Group {
                    id: group_id,
                    direction,
                    children: nodes
                        .into_iter()
                        .map(|node| PaneSplitChild::new(node, 50.0))
                        .collect(),
                };
                true
            }
            Self::Leaf { .. } | Self::Page { .. } => false,
            Self::Group { children, .. } => {
                let Some(child) = children
                    .iter_mut()
                    .find(|child| child.node.contains_pane(active_pane_id))
                else {
                    return false;
                };
                child
                    .node
                    .insert_beside(active_pane_id, group_id, direction, new_node, before)
            }
        }
    }

    pub fn close_pane(&mut self, target: PaneId) -> Option<PaneId> {
        match self {
            Self::Leaf { .. } | Self::Page { .. } => None,
            Self::Group { children, .. } => {
                let mut removed = false;
                let mut index = 0;
                while index < children.len() {
                    if matches!(&children[index].node, Self::Leaf { pane_id, .. } | Self::Page { pane_id, .. } if *pane_id == target)
                    {
                        children.remove(index);
                        removed = true;
                        break;
                    }
                    if children[index].node.contains_pane(target) {
                        let fallback = children[index].node.close_pane(target);
                        if let Some(replacement) = children[index].node.single_child_replacement() {
                            children[index].node = replacement;
                        }
                        removed = fallback.is_some();
                        break;
                    }
                    index += 1;
                }

                if !removed {
                    return None;
                }

                normalize_children(children);
                children.first().map(|child| child.node.first_pane_id())
            }
        }
    }

    pub fn single_child_replacement(&mut self) -> Option<PaneNode> {
        match self {
            Self::Group { children, .. } if children.len() == 1 => Some(children.remove(0).node),
            _ => None,
        }
    }

    pub fn update_group_sizes(&mut self, group_id: PaneId, next_sizes: &[f32]) -> bool {
        match self {
            Self::Leaf { .. } | Self::Page { .. } => false,
            Self::Group { id, children, .. }
                if *id == group_id && next_sizes.len() == children.len() =>
            {
                let sizes = balanced_sizes(next_sizes, children.len());
                for (child, size) in children.iter_mut().zip(sizes) {
                    child.size = size;
                }
                true
            }
            Self::Group { children, .. } => children
                .iter_mut()
                .any(|child| child.node.update_group_sizes(group_id, next_sizes)),
        }
    }

    pub fn reset_group_sizes(&mut self, group_id: PaneId) -> bool {
        match self {
            Self::Leaf { .. } | Self::Page { .. } => false,
            Self::Group { id, children, .. } if *id == group_id => {
                // Reset only the addressed split group so nested pane ratios
                // remain untouched when a sibling divider is double-clicked.
                let sizes = equal_sizes(children.len());
                for (child, size) in children.iter_mut().zip(sizes) {
                    child.size = size;
                }
                true
            }
            Self::Group { children, .. } => children
                .iter_mut()
                .any(|child| child.node.reset_group_sizes(group_id)),
        }
    }

    pub fn split_sizes(&self) -> Vec<f32> {
        match self {
            Self::Group { children, .. } => balanced_sizes(
                &children.iter().map(|child| child.size).collect::<Vec<_>>(),
                children.len(),
            ),
            Self::Leaf { .. } | Self::Page { .. } => Vec::new(),
        }
    }
}

pub fn adjusted_split_sizes(
    start_sizes: &[f32],
    handle_index: usize,
    delta_fraction: f32,
) -> Vec<f32> {
    if handle_index + 1 >= start_sizes.len() {
        return start_sizes.to_vec();
    }

    let mut sizes = start_sizes.to_vec();
    let left = start_sizes[handle_index] + delta_fraction;
    let total = start_sizes[handle_index] + start_sizes[handle_index + 1];
    let left = left.clamp(MIN_PANE_FRACTION, total - MIN_PANE_FRACTION);
    sizes[handle_index] = left;
    sizes[handle_index + 1] = total - left;
    sizes
}

pub fn balanced_sizes(sizes: &[f32], count: usize) -> Vec<f32> {
    if count == 0 {
        return Vec::new();
    }
    if sizes.len() != count {
        return equal_sizes(count);
    }
    let total: f32 = sizes.iter().copied().sum();
    if total <= f32::EPSILON {
        return equal_sizes(count);
    }
    sizes.iter().map(|size| (size / total) * 100.0).collect()
}

pub fn equal_sizes(count: usize) -> Vec<f32> {
    vec![100.0 / count as f32; count]
}

fn normalize_children(children: &mut [PaneSplitChild]) {
    let sizes = balanced_sizes(
        &children.iter().map(|child| child.size).collect::<Vec<_>>(),
        children.len(),
    );
    for (child, size) in children.iter_mut().zip(sizes) {
        child.size = size;
    }
}

impl fmt::Display for TabId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "tab-{}", self.0)
    }
}

impl fmt::Display for PaneId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "pane-{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids() -> (PaneId, PaneId, PaneId, TerminalSessionId, TerminalSessionId) {
        (
            PaneId(1),
            PaneId(2),
            PaneId(3),
            TerminalSessionId(1),
            TerminalSessionId(2),
        )
    }

    fn split_children(
        pane_a: PaneId,
        pane_b: PaneId,
        session_a: TerminalSessionId,
        session_b: TerminalSessionId,
        sizes: [f32; 2],
    ) -> Vec<PaneSplitChild> {
        vec![
            PaneSplitChild::new(PaneNode::leaf(pane_a, session_a), sizes[0]),
            PaneSplitChild::new(PaneNode::leaf(pane_b, session_b), sizes[1]),
        ]
    }

    #[test]
    fn tiled_terminals_keep_order_and_balanced_rows() {
        for (count, expected_rows) in [
            (4, vec![2, 2]),
            (6, vec![3, 3]),
            (10, vec![4, 3, 3]),
            (16, vec![4, 4, 4, 4]),
        ] {
            for landscape in [true, false] {
                let nodes = (1..=count)
                    .map(|n| PaneNode::leaf(PaneId(n), TerminalSessionId(n)))
                    .collect();
                let mut group_id = 100;
                let root = PaneNode::tiled(nodes, landscape, || {
                    group_id += 1;
                    PaneId(group_id)
                })
                .unwrap();
                let mut sessions = Vec::new();
                root.collect_session_ids(&mut sessions);
                assert_eq!(
                    sessions,
                    (1..=count).map(TerminalSessionId).collect::<Vec<_>>()
                );
                let PaneNode::Group {
                    direction,
                    children,
                    ..
                } = root
                else {
                    panic!("grid root")
                };
                assert_eq!(
                    direction,
                    if landscape {
                        SplitDirection::Vertical
                    } else {
                        SplitDirection::Horizontal
                    }
                );
                assert_eq!(
                    children
                        .iter()
                        .map(|row| row.node.pane_count())
                        .collect::<Vec<_>>(),
                    expected_rows
                );
                for row in children {
                    assert!((row.size - 100.0 / expected_rows.len() as f32).abs() < 0.001);
                    let PaneNode::Group {
                        direction,
                        children,
                        ..
                    } = row.node
                    else {
                        panic!("grid row")
                    };
                    assert_eq!(
                        direction,
                        if landscape {
                            SplitDirection::Horizontal
                        } else {
                            SplitDirection::Vertical
                        }
                    );
                    for cell in &children {
                        assert!((cell.size - 100.0 / children.len() as f32).abs() < 0.001);
                    }
                }
            }
        }
    }

    #[test]
    fn split_active_preserves_subtree_sessions_and_allows_replacement() {
        let (pane_a, pane_b, group, session_a, session_b) = ids();
        let pane_c = PaneId(4);
        let session_c = TerminalSessionId(3);
        let source_group = PaneNode::Group {
            id: PaneId(5),
            direction: SplitDirection::Vertical,
            children: split_children(pane_b, pane_c, session_b, session_c, [50.0, 50.0]),
        };
        let mut node = PaneNode::leaf(pane_a, session_a);

        assert!(node.split_active_with_node(
            pane_a,
            group,
            SplitDirection::Horizontal,
            source_group,
        ));
        assert_eq!(node.pane_count(), 3);
        assert_eq!(node.pane_id_for_session(session_b), Some(pane_b));
        assert_eq!(node.pane_id_for_session(session_c), Some(pane_c));
        assert_eq!(node.pane_id_for_session(TerminalSessionId(99)), None);
        assert_eq!(node.session_id_for_pane(pane_a), Some(session_a));
        assert_eq!(node.session_id_for_pane(pane_c), Some(session_c));
        assert_eq!(node.session_id_for_pane(PaneId(99)), None);
        let mut sessions = Vec::new();
        node.collect_session_ids(&mut sessions);
        assert_eq!(sessions, [session_a, session_b, session_c]);

        let new_pane = PaneId(42);
        let new_session = TerminalSessionId(77);
        assert_eq!(
            node.replace_session(session_b, new_pane, new_session),
            Some(pane_b)
        );
        assert_eq!(node.pane_id_for_session(new_session), Some(new_pane));
        assert_eq!(node.pane_id_for_session(session_b), None);
        sessions.clear();
        node.collect_session_ids(&mut sessions);
        assert_eq!(sessions, [session_a, new_session, session_c]);
    }

    #[test]
    fn edge_insertion_preserves_the_destination_sibling_and_subtree_order() {
        for direction in [SplitDirection::Horizontal, SplitDirection::Vertical] {
            for before in [true, false] {
                let left = PaneNode::leaf(PaneId(1), TerminalSessionId(11));
                let right = PaneNode::leaf(PaneId(2), TerminalSessionId(22));
                let page = PaneNode::Page {
                    pane_id: PaneId(4),
                    tab_id: TabId(44),
                };
                let mut tree = PaneNode::Group {
                    id: PaneId(3),
                    direction: SplitDirection::Horizontal,
                    children: vec![
                        PaneSplitChild::new(left.clone(), 30.0),
                        PaneSplitChild::new(right.clone(), 70.0),
                    ],
                };
                assert!(tree.insert_beside(PaneId(2), PaneId(5), direction, page.clone(), before));
                let inserted = if before {
                    vec![page.clone(), right.clone()]
                } else {
                    vec![right.clone(), page.clone()]
                };
                let expected = PaneNode::Group {
                    id: PaneId(3),
                    direction: SplitDirection::Horizontal,
                    children: vec![
                        PaneSplitChild::new(left, 30.0),
                        PaneSplitChild::new(
                            PaneNode::Group {
                                id: PaneId(5),
                                direction,
                                children: inserted
                                    .into_iter()
                                    .map(|node| PaneSplitChild::new(node, 50.0))
                                    .collect(),
                            },
                            70.0,
                        ),
                    ],
                };
                assert_eq!(tree, expected);
                assert!(!tree.insert_beside(PaneId(99), PaneId(6), direction, page, before));
                assert_eq!(tree, expected);
            }
        }
    }

    #[test]
    fn page_leaves_preserve_layout_without_becoming_terminal_sessions() {
        let page = PaneNode::Page {
            pane_id: PaneId(2),
            tab_id: TabId(42),
        };
        let mut root = page.clone();
        assert!(root.split_active(
            PaneId(2),
            PaneId(3),
            SplitDirection::Vertical,
            PaneId(1),
            TerminalSessionId(7)
        ));
        let mut sessions = Vec::new();
        root.collect_session_ids(&mut sessions);
        assert_eq!(sessions, vec![TerminalSessionId(7)]);
        assert_eq!(root.session_id_for_pane(PaneId(2)), None);
        assert_eq!(root.page_id_for_pane(PaneId(1)), None);
        assert_eq!(root.page_pane(TabId(42)), Some(PaneId(2)));
        assert!(root.update_group_sizes(PaneId(3), &[30.0, 70.0]));
        for (actual, expected) in root.split_sizes().into_iter().zip([30.0, 70.0]) {
            assert!((actual - expected).abs() < 0.0001);
        }
        assert_eq!(root.close_pane(PaneId(1)), Some(PaneId(2)));
        assert_eq!(root.single_child_replacement(), Some(page));
    }

    #[test]
    fn adjusted_split_sizes_clamps_adjacent_panes() {
        assert_eq!(
            adjusted_split_sizes(&[50.0, 50.0], 0, 80.0),
            vec![90.0, 10.0]
        );
        assert_eq!(
            adjusted_split_sizes(&[20.0, 80.0], 0, -50.0),
            vec![10.0, 90.0]
        );
    }

    #[test]
    fn reset_group_sizes_restores_equal_split_for_target_group() {
        let (pane_a, pane_b, group, session_a, session_b) = ids();
        let mut node = PaneNode::Group {
            id: group,
            direction: SplitDirection::Horizontal,
            children: split_children(pane_a, pane_b, session_a, session_b, [70.0, 30.0]),
        };

        assert!(node.reset_group_sizes(group));

        match node {
            PaneNode::Group { children, .. } => {
                assert_eq!(
                    children.iter().map(|child| child.size).collect::<Vec<_>>(),
                    vec![50.0, 50.0]
                );
            }
            PaneNode::Leaf { .. } | PaneNode::Page { .. } => panic!("expected split group"),
        }
    }
}
