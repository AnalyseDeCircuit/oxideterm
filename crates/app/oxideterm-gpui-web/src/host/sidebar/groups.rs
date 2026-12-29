//! Host view groups SSH endpoints, never their consumers. The session node
//! remains the target for every terminal, file and close command.
use super::*;
use oxideterm_gpui_shell::sessions::group::{
    self, SessionHostGroup,
    rows::{GroupHeader, MemberLabel},
};

fn host_id(host: &str) -> String {
    format!("h:{host}")
}
fn user_id(host: &str, user: &str) -> String {
    format!("u:{}:{host}{user}", host.len())
}

enum Root {
    Host(SessionHostGroup<ActiveNodeGroup>),
    Node(ActiveNodeGroup),
}
impl Root {
    fn label(&self) -> &str {
        match self {
            Self::Host(host) => &host.label,
            Self::Node(node) => &node.title,
        }
    }
    fn connected(&self) -> bool {
        match self {
            Self::Host(host) => host
                .users
                .iter()
                .flat_map(|u| &u.members)
                .any(|n| n.connected),
            Self::Node(node) => node.connected,
        }
    }
}

impl Workspace {
    pub(crate) fn prune_host_groups(&mut self) {
        if self.session_group_expanded.is_empty() {
            return;
        }
        let mut live = HashSet::new();
        for profile in &self.catalog_data.items {
            if matches!(profile.target, SessionManagerOpenTarget::Connection(_))
                && self.sessions.values().any(|s| s.node == profile.id())
            {
                let host = profile.host.trim().to_lowercase();
                live.insert(host_id(&host));
                live.insert(user_id(&host, &profile.username));
            }
        }
        self.session_group_expanded.retain(|id| live.contains(id));
    }

    pub(super) fn reveal_host_group(&mut self, node: &str) {
        if let Some(profile) = self.catalog_data.items.iter().find(|row| {
            row.id() == node && matches!(row.target, SessionManagerOpenTarget::Connection(_))
        }) {
            let host = profile.host.trim().to_lowercase();
            self.session_group_expanded.remove(&host_id(&host));
            self.session_group_expanded
                .insert(user_id(&host, &profile.username));
        }
    }

    fn group_header(
        &self,
        header: GroupHeader<'_>,
        nodes: Vec<String>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let right = self.selection_listener(nodes.clone(), cx);
        let id = header.id.to_owned();
        let expanded = header.expanded;
        let toggle =
            move |h: &mut Self, event: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                if h.session_list.select_click(event, &nodes) {
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if !h.session_group_expanded.remove(&id) {
                    h.session_group_expanded.insert(id.clone());
                }
                h.begin_disclosure(format!("session-group:{id}:children"), !expanded, cx);
                cx.stop_propagation();
                cx.notify();
            };
        header
            .render(&self.tokens, &self.i18n, cx.listener(toggle.clone()))
            .on_mouse_down(MouseButton::Right, right)
            .on_click(cx.listener(toggle))
            .into_any_element()
    }

    pub(super) fn session_rows(&self, groups: Vec<ActiveNodeGroup>, cx: &App) -> Vec<SessionRow> {
        if !self.session_host_view {
            return groups.into_iter().map(SessionRow::Node).collect();
        }
        let mut rows = Vec::new();
        let (hosts, other) = group::cluster(groups, |node| {
            node.endpoint
                .as_ref()
                .map(|(h, u)| (h.as_str(), u.as_str()))
        });
        let mut roots: Vec<_> = hosts
            .into_iter()
            .map(Root::Host)
            .chain(other.into_iter().map(Root::Node))
            .collect();
        let order = self
            .settings
            .read(cx)
            .settings(cx)
            .sidebar_ui
            .session_sort_order;
        let compare = |a: &str, b: &str, ready_a: bool, ready_b: bool| {
            let names = || a.to_lowercase().cmp(&b.to_lowercase());
            match order {
                SessionSortOrder::NameAscending => names(),
                SessionSortOrder::NameDescending => names().reverse(),
                SessionSortOrder::ConnectedFirst => ready_b.cmp(&ready_a).then_with(names),
                SessionSortOrder::Default => std::cmp::Ordering::Equal,
            }
        };
        if order != SessionSortOrder::Default {
            roots.sort_by(|a, b| compare(a.label(), b.label(), a.connected(), b.connected()));
        }
        for root in roots {
            let mut host = match root {
                Root::Node(node) => {
                    rows.push(SessionRow::Node(node));
                    continue;
                }
                Root::Host(host) => host,
            };
            let id = host_id(&host.key);
            let expanded = !self.session_group_expanded.contains(&id);
            let members = host
                .users
                .iter()
                .flat_map(|u| &u.members)
                .map(|m| m.node_id.clone())
                .collect();
            rows.push(SessionRow::Host {
                id,
                label: host.label,
                expanded,
                members,
            });
            if !expanded {
                continue;
            }
            if order != SessionSortOrder::Default {
                host.users.sort_by(|a, b| {
                    compare(
                        &a.label,
                        &b.label,
                        a.members.iter().any(|n| n.connected),
                        b.members.iter().any(|n| n.connected),
                    )
                });
            }
            let count = host.users.len();
            for (i, user) in host.users.into_iter().enumerate() {
                let id = user_id(&host.key, &user.key);
                rows.push(SessionRow::User {
                    id,
                    label: user.label,
                    members: user.members,
                    last: i + 1 == count,
                });
            }
        }
        rows
    }

    pub(super) fn render_session_row(
        &self,
        row: &SessionRow,
        focused_node: Option<&str>,
        active: Option<TerminalSessionId>,
        focused: impl Fn(&ActiveNodeGroup) -> bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let body = match row {
            SessionRow::Node(node) => return self.session_node(node, focused(node), active, cx),
            SessionRow::Host {
                id,
                label,
                expanded,
                members,
            } => {
                let focused =
                    *expanded && members.iter().any(|id| focused_node == Some(id.as_str()));
                self.group_header(
                    GroupHeader {
                        id,
                        user_level: false,
                        label,
                        connection_name: None,
                        expanded: *expanded,
                        focused,
                        selected: self.session_list.selected.len() > 1
                            && members
                                .iter()
                                .all(|m| self.session_list.selected.contains(m)),
                        privacy_mode: self.privacy_mode,
                    },
                    members.clone(),
                    cx,
                )
            }
            SessionRow::User {
                id,
                label,
                members,
                last,
            } => {
                let expanded = self.session_group_expanded.contains(id);
                let name = group::connection_names(members.iter().map(|n| n.title.as_str()));
                let nodes = members
                    .iter()
                    .map(|n| n.node_id.clone())
                    .collect::<Vec<_>>();
                let header = self.group_header(
                    GroupHeader {
                        id,
                        user_level: true,
                        label,
                        connection_name: name.as_deref(),
                        expanded,
                        focused: members.iter().any(&focused),
                        selected: self.session_list.selected.len() > 1
                            && nodes
                                .iter()
                                .all(|id| self.session_list.selected.contains(id)),
                        privacy_mode: self.privacy_mode,
                    },
                    nodes,
                    cx,
                );
                group::rows::user_row(
                    &self.tokens,
                    &self.disclosure_motions,
                    id,
                    expanded,
                    1,
                    *last,
                    header,
                    members,
                    |node, depth, rails| {
                        let label = (members.len() > 1).then(|| {
                            let t = self.tokens;
                            let tooltip = if self.privacy_mode {
                                self.display_title(&node.title)
                            } else {
                                format!("{}\n{}", node.title, node.subtitle)
                            };
                            let font =
                                oxideterm_gpui_settings_view::components::settings_mono_font_family(
                                    self.settings.read(cx).settings(cx),
                                );
                            let row = MemberLabel {
                                id: &node.node_id,
                                member_title: self.display_title(&node.title),
                                member_port_text: if self.privacy_mode {
                                    String::new()
                                } else {
                                    format!(":{}", node.port)
                                },
                                route: None,
                                mono_font_family: font,
                                in_selection: self.session_list.selected.len() > 1
                                    && self.session_list.selected.contains(&node.node_id),
                                owns_active_tab: focused(node),
                                dot_color: if node.connected {
                                    t.ui.success
                                } else {
                                    t.ui.text_muted
                                },
                            };
                            row.render(&t)
                                .on_mouse_down(
                                    MouseButton::Right,
                                    self.selection_listener(vec![node.node_id.clone()], cx),
                                )
                                .tooltip(move |_, cx| {
                                    oxideterm_gpui_ui::tooltip::tooltip_view(
                                        t,
                                        tooltip.clone(),
                                        None,
                                        cx,
                                    )
                                })
                                .into_any_element()
                        });
                        (
                            label,
                            self.render_session_node_children(node, active, depth, rails, cx),
                        )
                    },
                )
            }
        };
        session_view::list_item(body).into_any_element()
    }
}
pub(super) enum SessionRow {
    Node(ActiveNodeGroup),
    Host {
        id: String,
        label: String,
        expanded: bool,
        members: Vec<String>,
    },
    User {
        id: String,
        label: String,
        members: Vec<ActiveNodeGroup>,
        last: bool,
    },
}
impl SessionRow {
    pub(super) fn signature(&self, h: &Workspace) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        match self {
            Self::Node(g) => {
                g.node_id.hash(&mut hash);
                g.terminals.len().hash(&mut hash);
                h.expanded_nodes.contains(&g.node_id).hash(&mut hash);
            }
            Self::Host { id, .. } => id.hash(&mut hash),
            Self::User { id, members, .. } => {
                id.hash(&mut hash);
                h.session_group_expanded.contains(id).hash(&mut hash);
                for g in members {
                    g.terminals.len().hash(&mut hash);
                }
            }
        }
        hash.finish()
    }
}
