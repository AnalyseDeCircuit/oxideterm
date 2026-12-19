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

enum Root<'a> {
    Host(SessionHostGroup<&'a ActiveNodeGroup>),
    Node(&'a ActiveNodeGroup),
}
impl Root<'_> {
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

    fn group_header(&self, header: GroupHeader<'_>, cx: &Context<Self>) -> AnyElement {
        let id = header.id.to_owned();
        let expanded = header.expanded;
        let toggle = move |h: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
            if !h.session_group_expanded.remove(&id) {
                h.session_group_expanded.insert(id.clone());
            }
            h.begin_disclosure(format!("session-group:{id}:children"), !expanded, cx);
            cx.stop_propagation();
            cx.notify();
        };
        header
            .render(&self.tokens, &self.i18n, cx.listener(toggle.clone()))
            .on_click(cx.listener(toggle))
            .into_any_element()
    }

    pub(super) fn host_groups(
        &self,
        mut list: Stateful<Div>,
        groups: &[ActiveNodeGroup],
        active: Option<TerminalSessionId>,
        focused: impl Fn(&ActiveNodeGroup) -> bool,
        cx: &Context<Self>,
    ) -> AnyElement {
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
        let compare = |a: &str, b: &str, ready_a: bool, ready_b: bool| {
            let names = || a.to_lowercase().cmp(&b.to_lowercase());
            match self.session_sort_order {
                SessionSortOrder::NameAscending => names(),
                SessionSortOrder::NameDescending => names().reverse(),
                SessionSortOrder::ConnectedFirst => ready_b.cmp(&ready_a).then_with(names),
                SessionSortOrder::Default => std::cmp::Ordering::Equal,
            }
        };
        if self.session_sort_order != SessionSortOrder::Default {
            roots.sort_by(|a, b| compare(a.label(), b.label(), a.connected(), b.connected()));
        }
        for root in roots {
            let mut host = match root {
                Root::Node(node) => {
                    list = list.child(self.session_node(node, focused(node), active, cx));
                    continue;
                }
                Root::Host(host) => host,
            };
            let id = host_id(&host.key);
            let expanded = !self.session_group_expanded.contains(&id);
            let header = self.group_header(
                GroupHeader {
                    id: &id,
                    user_level: false,
                    label: &host.label,
                    connection_name: None,
                    expanded,
                    focused: expanded
                        && host
                            .users
                            .iter()
                            .flat_map(|u| &u.members)
                            .any(|m| focused(m)),
                    selected: false,
                    privacy_mode: false,
                },
                cx,
            );
            list = list.child(session_view::list_item(header));
            if !expanded {
                continue;
            }
            if self.session_sort_order != SessionSortOrder::Default {
                host.users.sort_by(|a, b| {
                    compare(
                        &a.label,
                        &b.label,
                        a.members.iter().any(|n| n.connected),
                        b.members.iter().any(|n| n.connected),
                    )
                });
            }
            for (index, user) in host.users.iter().enumerate() {
                let id = user_id(&host.key, &user.key);
                let expanded = self.session_group_expanded.contains(&id);
                let name = group::connection_names(user.members.iter().map(|n| n.title.as_str()));
                let header = self.group_header(
                    GroupHeader {
                        id: &id,
                        user_level: true,
                        label: &user.label,
                        connection_name: name.as_deref(),
                        expanded,
                        focused: user.members.iter().any(|n| focused(n)),
                        selected: false,
                        privacy_mode: false,
                    },
                    cx,
                );
                let row = group::rows::user_row(
                    &self.tokens,
                    &self.disclosure_motions,
                    &id,
                    expanded,
                    1,
                    index + 1 == host.users.len(),
                    header,
                    &user.members,
                    |node, depth, rails| {
                        let label=(user.members.len()>1).then(||{
let t=self.tokens;
let tooltip=format!("{}\n{}",node.title,node.subtitle);
MemberLabel{id:&node.node_id,member_title:node.title.clone(),member_port_text:format!(":{}",node.port),route:None,
mono_font_family:oxideterm_gpui_settings_view::components::settings_mono_font_family(self.settings.read(cx).settings(cx)),in_selection:false,owns_active_tab:focused(node),
dot_color:if node.connected{t.ui.success}else{t.ui.text_muted}}.render(&t)
.tooltip(move |_,cx|oxideterm_gpui_ui::tooltip::tooltip_view(t,tooltip.clone(),None,cx)).into_any_element()
});
                        (
                            label,
                            self.render_session_node_children(node, active, depth, rails, cx),
                        )
                    },
                );
                list = list.child(session_view::list_item(row));
            }
        }
        list.into_any_element()
    }
}
