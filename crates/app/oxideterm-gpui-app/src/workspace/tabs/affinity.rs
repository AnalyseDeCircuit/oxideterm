use super::*;
use crate::workspace::standalone_connections::StandaloneConnectionSurface;

pub(in crate::workspace) use oxideterm_gpui_palette::{TabAffinity, TabScope};
use oxideterm_gpui_shell::tabs::TabContent;

impl WorkspaceApp {
    pub(in crate::workspace) fn tab_affinities(&self, tab: &Tab, cx: &App) -> Vec<TabAffinity> {
        let mut affinities = Vec::new();
        let mut add = |key| {
            if !affinities.contains(&key) {
                affinities.push(key);
            }
        };
        TabContent::visit(tab, |content| match content {
            TabContent::Page(id) if id == tab.id => self.page_affinities(tab, cx, &mut add),
            TabContent::Page(id) => {
                if let Some(page) = self.tab_by_id(id, cx) {
                    self.page_affinities(page, cx, &mut add);
                }
            }
            TabContent::Terminal(id) => self.terminal_affinities(id, cx, &mut add),
        });
        affinities
    }

    fn page_affinities(&self, tab: &Tab, cx: &App, add: &mut impl FnMut(TabAffinity)) {
        let tab_id = tab.id;
        if let Some(instance) = self
            .plugin_entity
            .read(cx)
            .connections
            .instance_for_page(tab_id)
        {
            add(TabAffinity::Plugin(instance.to_owned()));
        } else if let Some(node) = self.sftp_tab_nodes.get(&tab_id) {
            add(TabAffinity::Ssh(node.clone()));
        } else if let Some(binding) = self.standalone_sftp_tabs.get(&tab_id) {
            add(TabAffinity::FileTransfer(
                binding.primary_endpoint_id.clone(),
            ));
            if let Some(id) = &binding.secondary_endpoint_id {
                add(TabAffinity::FileTransfer(id.clone()));
            }
        } else if let Some(node) = self.ide_workspace.read(cx).node_for_tab(tab_id) {
            add(TabAffinity::Ssh(node.clone()));
        } else if let Some(node) = self.forwarding.read(cx).node_for_tab(tab_id) {
            add(TabAffinity::Ssh(node));
        } else if let Some(connection) = self
            .standalone_connections
            .connection_id_for_surface(StandaloneConnectionSurface::RemoteDesktop(tab_id))
            .or_else(|| {
                self.standalone_connections
                    .connection_id_for_surface(StandaloneConnectionSurface::Sqlite(tab_id))
            })
        {
            add(TabAffinity::Standalone(connection));
        } else if !matches!(
            tab.kind,
            TabKind::Sftp
                | TabKind::Forwards
                | TabKind::RemoteDesktop
                | TabKind::Sqlite
                | TabKind::SshTerminal
                | TabKind::MoshTerminal
                | TabKind::EtTerminal
                | TabKind::LocalTerminal
                | TabKind::Workspace
        ) {
            // Unbound connection pages remain in All until the runtime supplies an owner.
            add(TabAffinity::Global);
        }
    }

    fn terminal_affinities(
        &self,
        session_id: TerminalSessionId,
        cx: &App,
        add: &mut impl FnMut(TabAffinity),
    ) {
        if let Some(console) = self.sftp_consoles.get(&session_id) {
            use oxideterm_gpui_sftp::SftpRemoteId;
            match &console.remote_id {
                SftpRemoteId::Node(id) => add(TabAffinity::Ssh(id.clone())),
                SftpRemoteId::Standalone(id) | SftpRemoteId::Ftp(id) => {
                    add(TabAffinity::FileTransfer(id.clone()))
                }
                _ => {}
            }
        }
        let host = self.tab_host.read(cx);
        let terminal = host
            .terminal_location(session_id)
            .and_then(|location| host.panes().get(&location.pane_id))
            .map(|pane| pane.read(cx).shared_session());
        let plugin = terminal.as_ref().and_then(|terminal| {
            self.plugin_entity
                .read(cx)
                .connections
                .instance_for_terminal(terminal)
        });
        if let Some(instance) = plugin {
            add(TabAffinity::Plugin(instance.to_owned()));
        }
        if let Some(node) = self
            .workspace_runtime
            .read(cx)
            .ssh_terminal_node_id(session_id)
        {
            add(TabAffinity::Ssh(node));
        } else if let Some(connection) = self
            .standalone_connections
            .connection_id_for_surface(StandaloneConnectionSurface::Terminal(session_id))
        {
            add(TabAffinity::Standalone(connection));
        } else if plugin.is_none() && host.local_sessions.contains_key(&session_id) {
            // A plugin-owned process uses a local PTY but belongs to its plugin connection.
            add(TabAffinity::LocalTerminal);
        }
    }
}
