use super::WorkspaceApp;
pub(super) use oxideterm_gpui_connections::icons::{SessionIcon, session_icon_from_id};

impl WorkspaceApp {
    pub(in crate::workspace) fn node_session_icon(
        &self,
        node_id: &oxideterm_ssh::NodeId,
    ) -> SessionIcon {
        let saved = self
            .ssh_nodes
            .get(node_id)
            .and_then(|node| node.saved_connection_id.as_deref())
            .and_then(|id| self.connection_store.get(id));
        let environment = self
            .node_router
            .connection_id_for_node(node_id)
            .and_then(|id| self.ssh_registry.get(&id))
            .and_then(|handle| handle.remote_env());
        self.connections.session_icons.resolve(
            saved,
            environment
                .as_ref()
                .and_then(|env| env.os_version.as_deref()),
        )
    }
    pub(in crate::workspace) fn remember_node_icon(
        &self,
        node_id: &oxideterm_ssh::NodeId,
        cx: &mut gpui::App,
    ) {
        let Some(node) = self.ssh_nodes.get(node_id) else {
            return;
        };
        let Some(saved) = node
            .saved_connection_id
            .as_deref()
            .and_then(|id| self.connection_store.get(id))
        else {
            return;
        };
        // A late probe from a still-open tab must not decorate a retargeted profile.
        if node.endpoint.host != saved.host
            || node.endpoint.port != saved.port
            || node.endpoint.username != saved.username
        {
            return;
        }
        let Some(env) = self
            .node_router
            .connection_id_for_node(node_id)
            .and_then(|id| self.ssh_registry.get(&id))
            .and_then(|handle| handle.remote_env())
        else {
            return;
        };
        if let Some(system) = env.os_version.as_deref() {
            self.connections.session_icons.remember(saved, system, cx);
        }
    }

    pub(in crate::workspace) fn remote_environment_ready(
        &self,
        connection_id: &str,
        cx: &mut gpui::App,
    ) {
        // Several saved profiles may share a transport. Recheck each binding,
        // since the node might already have reconnected on a newer transport.
        for id in self.ssh_nodes.keys() {
            if self.node_router.connection_id_for_node(id).as_deref() == Some(connection_id) {
                self.remember_node_icon(id, cx);
            }
        }
        cx.notify(self.active_sessions.panel.entity_id());
    }
}
