use super::*;
use gpui::Div;
#[cfg(test)]
use oxideterm_gpui_connections::active_sessions::TerminalGroup;
use oxideterm_gpui_connections::active_sessions::{
    ActiveSessionSelectionMode, ActiveSessionSelectionTarget, ActiveSessionSidebarRow,
    ActiveSessions, Disclosure, LocalSession, SessionFocus, SessionFrame, SessionMetadata,
    SessionNodeRowAction, SessionPanelHost, SessionRequest, SessionTree, active_connection_count,
    append_local_rows, remote_desktop_readiness, standalone_terminal_readiness,
};
use oxideterm_settings::SessionSortOrder;
fn resolve_ssh_node_post_connect_command(
    saved_connection: Option<&oxideterm_connections::SavedConnection>,
    node_router: &NodeRouter,
    node_id: &NodeId,
) -> Option<String> {
    if let Some(connection) = saved_connection {
        // An explicitly cleared saved command must not fall back to an older runtime value.
        return connection.post_connect_command().map(ToOwned::to_owned);
    }
    // Temporary nodes have no saved profile. Read their zeroizing config only
    // for an explicit terminal open or reconnect and move the command into the request.
    node_router
        .node_runtime_snapshot(node_id)
        .and_then(|mut snapshot| snapshot.config.post_connect_command.take())
}

/// Whether the whole subtree under `node_id` is safe to drop: every node must
/// be disconnected with no live connection, terminal, SFTP session, reconnect
/// job or connecting lock. Search and grouping can hide descendants that a
/// removal would still affect, so this walks the router instead of the
/// visible rows.
fn session_subtree_is_inactive(
    router: &NodeRouter,
    node_id: &NodeId,
    has_workspace_owner: impl Fn(&NodeId) -> bool,
) -> bool {
    router.subtree_postorder(node_id).into_iter().all(|id| {
        router.node_metadata(&id).is_some_and(|node| {
            matches!(
                node.readiness,
                NodeReadiness::Disconnected | NodeReadiness::Error
            ) && node.connection_id.is_none()
                && node.terminal_session_id.is_none()
                && node.sftp_session_id.is_none()
                && !has_workspace_owner(&id)
        })
    })
}

impl WorkspaceApp {
    pub(in crate::workspace) fn render_session_search_input(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        session_view::search_row(
            &self.tokens,
            self.workspace_sidebar_background(self.tokens.ui.shell_bg()),
            self.workspace_chrome_divider(),
        )
        .child(self.render_overlay_query_input(
            ime::WorkspaceImeTarget::ActiveSessionSearch,
            self.session_search_query.clone(),
            self.i18n.t("sidebar.search.placeholder"),
            self.tokens.metrics.sidebar_title_font_size,
            20.0,
            cx,
        ))
        .into_any_element()
    }

    pub(in crate::workspace) fn render_session_sort_menu(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.session_sort_menu_open
            || self.rails.left.collapsed()
            || self.effective_sidebar_panel_section() != SidebarSection::Sessions
        {
            return None;
        }
        let anchor = self
            .select_anchors
            .get(&SelectAnchorId::ActiveSessionSort)?;
        let selected = self.settings_store.settings().sidebar_ui.session_sort_order;
        Some(oxideterm_gpui_connections::session_sort::menu(
            &self.tokens,
            &self.i18n,
            anchor.bounds.bottom_right(),
            selected,
            "session-sort-menu-motion",
            |this, order, cx| {
                this.session_sort_menu_open = false;
                if let Some(order) = order {
                    this.settings_store
                        .settings_mut()
                        .sidebar_ui
                        .session_sort_order = order;
                    this.persist_sidebar_settings(cx);
                }
            },
            cx,
        ))
    }

    /// Selectable rows in the current render order. Host view folds SSH nodes
    /// into synthetic user rows, so their member nodes are expanded in render
    /// order to keep Shift-range selection aligned with the visible labels.
    fn apply_active_session_selection(
        &mut self,
        target: ActiveSessionSelectionTarget,
        mode: ActiveSessionSelectionMode,
        cx: &mut Context<Self>,
    ) {
        let visible = if mode == ActiveSessionSelectionMode::Range {
            let rows = self.unfiltered_active_session_sidebar_rows(cx);
            self.active_sessions
                .visible_targets(&self.active_session_sidebar_display_rows(rows))
        } else {
            Vec::new()
        };
        self.active_sessions.selection.apply(target, mode, &visible);
        self.notify_session_selection(cx);
    }
    /// Node ownership of the currently visible content tab (SFTP/IDE/forwards),
    /// mirroring the lookups in `sync_active_tab_surface`.
    fn active_content_tab_ssh_node_id(&self, cx: &App) -> Option<NodeId> {
        let Some(active_tab_id) = self.active_content_tab_id(cx) else {
            return None;
        };
        let Some(tab) = self.active_content_tab(cx) else {
            return None;
        };
        match &tab.kind {
            oxideterm_workspace::TabKind::Sftp => self.sftp_tab_nodes.get(&active_tab_id).cloned(),
            oxideterm_workspace::TabKind::Ide => self
                .ide_workspace
                .read(cx)
                .node_for_tab(active_tab_id)
                .cloned(),
            oxideterm_workspace::TabKind::Forwards => {
                self.forwarding.read(cx).node_for_tab(active_tab_id)
            }
            _ => None,
        }
    }

    /// Tool-row highlight of the currently visible content tab: the action-row
    /// debug_key plus its owning node, so the matching tool row inside the
    /// node's tree shows the accent state. Terminal child rows keep their own
    /// highlight via the active terminal session.
    fn active_content_tab_action_key(&self, cx: &App) -> (&'static str, Option<NodeId>) {
        let Some(tab) = self.active_content_tab(cx) else {
            return ("", None);
        };
        let key = match &tab.kind {
            oxideterm_workspace::TabKind::Sftp => "sftp",
            oxideterm_workspace::TabKind::Ide => "ide",
            oxideterm_workspace::TabKind::Forwards => "port-forwarding",
            _ => return ("", None),
        };
        (key, self.active_content_tab_ssh_node_id(cx))
    }

    fn clear_active_session_selection(&mut self, cx: &mut Context<Self>) {
        if self.active_sessions.selection.clear() {
            self.notify_session_selection(cx);
        }
    }
    fn notify_session_selection(&self, cx: &mut Context<Self>) {
        // The context menu is mounted on the window; the rows and footer are local.
        if self.active_sessions.context_menu.is_some() {
            cx.notify();
        } else {
            App::notify(cx, self.active_sessions.panel.entity_id());
        }
    }
    pub(in crate::workspace) fn prune_active_session_selection(&mut self, cx: &mut Context<Self>) {
        if self.active_sessions.selection.selected.is_empty()
            && self.active_sessions.selection.anchor.is_none()
        {
            return;
        }
        let rows = self.unfiltered_active_session_sidebar_rows(cx);
        if self.active_sessions.selection.prune(&rows) {
            cx.notify();
        }
    }

    /// A batch removal must confirm the entire subtree is quiet before
    /// dropping it: an idle-looking parent may still own descendants that
    /// hold SFTP sessions, terminals or reconnect jobs, and the removal
    /// would tear those down with the subtree.
    fn can_remove_inactive_session_subtree(&self, node_id: &NodeId, cx: &App) -> bool {
        let runtime = self.workspace_runtime.read(cx);
        let dedicated_sftp = self.dedicated_sftp_connections.lock();
        session_subtree_is_inactive(&self.node_router, node_id, |id| {
            runtime.connecting_node_locks().contains(id)
                || runtime.has_active_reconnect_job(id)
                || self
                    .ssh_nodes
                    .get(id)
                    .is_some_and(|node| !node.terminal_ids.is_empty())
                || dedicated_sftp.get(id).is_some_and(|route| {
                    // A live dedicated route (or one currently locked by an
                    // in-flight acquisition) marks the node as workspace-owned;
                    // treat an unreadable slot conservatively as owned.
                    route
                        .slot
                        .upgrade()
                        .is_some_and(|slot| slot.try_lock().map_or(true, |lease| lease.is_some()))
                })
        })
    }

    fn remove_selected_active_sessions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rows = self.filtered_session_rows(self.unfiltered_active_session_sidebar_rows(cx));
        let planned = self.active_sessions.selection.plan_removals(&rows);
        let selected = self.active_sessions.selection.selected.len();
        let mut removed = 0usize;
        // Nodes deleted together with an earlier selected ancestor are already
        // gone from the user's view, so they must not count as skipped.
        let mut covered = HashSet::new();
        for target in planned {
            match target {
                ActiveSessionSelectionTarget::Node(node_id) => {
                    // A subtree removal already cleared descendant rows, so a
                    // stale selected child must not re-enter cleanup.
                    if !self.ssh_nodes.contains_key(&node_id) {
                        continue;
                    }
                    // An inactive-looking root must not drop descendants that
                    // still own live consumers; the target reports as skipped.
                    if !self.can_remove_inactive_session_subtree(&node_id, cx) {
                        continue;
                    }
                    for descendant in self.node_router.subtree_postorder(&node_id) {
                        // Postorder ends with the root itself; it is counted as
                        // removed and must not double as covered.
                        if descendant != node_id {
                            covered.insert(ActiveSessionSelectionTarget::Node(descendant));
                        }
                    }
                    self.remove_inactive_session_tree_node(&node_id, window, cx);
                    removed += 1;
                }
                ActiveSessionSelectionTarget::Standalone(connection_id) => {
                    if self.standalone_connections.record(&connection_id).is_none() {
                        continue;
                    }
                    self.remove_standalone_connection(&connection_id, window, cx);
                    removed += 1;
                }
            }
        }

        self.active_sessions
            .selection
            .finish_removal(selected, removed, &covered);
        self.active_sessions.context_menu = None;
        cx.notify();
    }

    /// Right-click menu over the active sessions sidebar; includes deploy public
    /// key on connected SSH nodes, batch removal when a multi-select selection
    /// exists, and the global privacy mode toggle.
    pub(in crate::workspace) fn render_active_session_selection_menu(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (pointer_x, pointer_y, deploy_node_id) = self.active_sessions.context_menu.clone()?;
        if self.rails.left.collapsed()
            || self.effective_sidebar_panel_section() != SidebarSection::Sessions
        {
            return None;
        }
        let mut actions = Vec::new();
        if let Some(node_id) = deploy_node_id {
            actions.push(oxideterm_gpui_ui::select::select_option_action(
                oxideterm_gpui_ui::select::select_option(
                    &self.tokens,
                    self.i18n.t("modals.deploy_key.title"),
                    false,
                ),
                false,
                false,
                cx.listener(move |this, _, _, cx| {
                    this.active_sessions.context_menu = None;
                    this.open_deploy_public_key_dialog(node_id.clone(), cx);
                }),
            ));
        }
        if !self.active_sessions.selection.selected.is_empty() {
            actions.push(oxideterm_gpui_ui::select::select_option_action(
                oxideterm_gpui_ui::select::select_option(
                    &self.tokens,
                    self.i18n.t("sessions.tree.actions.remove_selected"),
                    false,
                ),
                false,
                false,
                cx.listener(move |this, _, window, cx| {
                    this.remove_selected_active_sessions(window, cx);
                }),
            ));
        }
        Some(session_view::selection_menu(
            &self.tokens,
            &self.i18n,
            gpui::point(px(pointer_x), px(pointer_y)),
            window,
            actions,
            self.privacy_mode,
            Self::toggle_privacy_mode,
            |h, _| h.active_sessions.context_menu = None,
            cx,
        ))
    }

    /// Opens the active sessions context menu at the pointer position.
    pub(super) fn open_active_session_context_menu(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.open_active_session_context_menu_for_node(position, None, cx);
    }

    fn open_active_session_context_menu_for_node(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
        deploy_node_id: Option<NodeId>,
        cx: &mut Context<Self>,
    ) {
        self.session_sort_menu_open = false;
        self.active_sessions.context_menu =
            Some((f32::from(position.x), f32::from(position.y), deploy_node_id));
        cx.stop_propagation();
        cx.notify();
    }

    pub(in crate::workspace) fn queue_ssh_terminal_tab_for_sidebar_node(
        &mut self,
        node_id: NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.queue_ssh_terminal_tab_for_sidebar_node_with_sftp(node_id, false, window, cx)
    }

    pub(in crate::workspace) fn ssh_node_post_connect_command(
        &self,
        node_id: &NodeId,
    ) -> Option<String> {
        let saved_connection = self
            .ssh_nodes
            .get(node_id)
            .and_then(|node| node.saved_connection_id.as_deref())
            .and_then(|id| self.connection_store.get(id));
        resolve_ssh_node_post_connect_command(saved_connection, &self.node_router, node_id)
    }

    pub(in crate::workspace) fn ssh_node_default_project_directory(
        &self,
        node_id: &NodeId,
    ) -> Option<String> {
        if let Some(id) = self.ssh_nodes.get(node_id)?.saved_connection_id.as_deref() {
            return self
                .connection_store
                .get(id)?
                .default_project_directory()
                .map(str::to_owned);
        }
        self.node_router
            .node_runtime_snapshot(node_id)
            .and_then(|mut snapshot| snapshot.config.default_project_directory.take())
    }

    /// Ctrl-clicking "New Terminal" forces the same SFTP-alongside-terminal
    /// behavior as opening a connection with the per-connection option.
    pub(in crate::workspace) fn queue_ssh_terminal_tab_for_sidebar_node_with_sftp(
        &mut self,
        node_id: NodeId,
        open_sftp_on_connect_override: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let title = self
            .ssh_nodes
            .get(&node_id)
            .map(|node| node.title.clone())
            .ok_or_else(|| anyhow::anyhow!("SSH node {} not found", node_id.0))?;
        let saved_connection_id = self
            .ssh_nodes
            .get(&node_id)
            .and_then(|node| node.saved_connection_id.clone());
        let post_connect_command = self.ssh_node_post_connect_command(&node_id);
        if self.node_is_ready_for_terminal(&node_id) {
            if !self.allow_discovery_channel_request(&node_id, window, cx) {
                return Ok(());
            }
            return self.queue_ssh_terminal_tab_for_existing_node(
                node_id,
                post_connect_command,
                title,
                open_sftp_on_connect_override,
                window,
                cx,
            );
        }

        if self
            .node_router
            .runtime_store()
            .discovery_origin(&node_id)
            .is_some()
        {
            self.reconnect_discovered_node(&node_id, window, cx);
            return Ok(());
        }
        let config = self
            .node_router
            .node_runtime_snapshot(&node_id)
            .map(|snapshot| snapshot.config)
            .ok_or_else(|| anyhow::anyhow!("SSH node {} has no runtime config", node_id.0))?;
        // Keep secret-bearing config out of virtual rows and retained listeners.
        // A disconnected node copies it only at the explicit connect action.
        let open_sftp_on_connect = self.resolve_open_sftp_on_connect(
            saved_connection_id.as_deref(),
            open_sftp_on_connect_override,
        );
        self.queue_ssh_terminal_tab_for_node_with_mark_used(
            TerminalLaunchOrigin::Manual,
            node_id,
            crate::workspace::tabs::SshOpenPreflight::SessionTree,
            post_connect_command,
            config,
            title,
            saved_connection_id,
            None,
            None,
            open_sftp_on_connect,
            window,
            cx,
        )
    }

    fn filtered_session_rows(
        &self,
        rows: Vec<ActiveSessionSidebarRow>,
    ) -> Vec<ActiveSessionSidebarRow> {
        let sidebar = &self.settings_store.settings().sidebar_ui;
        ActiveSessions::filtered(
            rows,
            sidebar.session_sort_order,
            &sidebar.session_manual_order,
            &self.session_search_query,
        )
    }
    fn active_session_sidebar_display_rows(
        &self,
        rows: Vec<ActiveSessionSidebarRow>,
    ) -> Vec<ActiveSessionSidebarRow> {
        let sidebar = &self.settings_store.settings().sidebar_ui;
        self.active_sessions.display(
            self.filtered_session_rows(rows),
            sidebar.session_sort_order,
            &sidebar.session_manual_order,
        )
    }
    fn unfiltered_active_session_sidebar_rows(&self, cx: &App) -> Vec<ActiveSessionSidebarRow> {
        let tree_nodes = self.node_router.flatten_tree();
        let flat_node_child_counts = tree_nodes
            .iter()
            .filter_map(|node| node.parent_id.as_ref())
            .fold(HashMap::<String, usize>::new(), |mut counts, parent_id| {
                *counts.entry(parent_id.clone()).or_default() += 1;
                counts
            });

        let mut rows = tree_nodes
            .into_iter()
            .filter_map(|flat_node| {
                let flat_node_id = flat_node.id;
                let node_id = NodeId::new(flat_node_id.clone());
                let node = self.ssh_nodes.get(&node_id)?;
                let node_view = ActiveSessionNode {
                    id: flat_node_id.clone(),
                    title: node.title.clone(),
                    port: flat_node.port,
                    terminal_ids: node.terminal_ids.clone(),
                    readiness: active_session_readiness(&node.readiness),
                };
                Some(ActiveSessionSidebarRow {
                    node_id,
                    parent_id: flat_node.parent_id.map(NodeId::new),
                    saved_connection_id: node.saved_connection_id.clone(),
                    title: node.title.clone(),
                    host: node.endpoint.host.clone(),
                    username: node.endpoint.username.clone(),
                    port: node.endpoint.port,
                    node_view,
                    depth: flat_node.depth as usize,
                    is_last: flat_node.is_last_child,
                    has_children: flat_node_child_counts
                        .get(&flat_node_id)
                        .is_some_and(|count| *count > 0),
                    terminal_group: None,
                    active_local_session_count: 0,
                    standalone_session: None,
                    group: None,
                })
            })
            .collect::<Vec<_>>();

        // Standalone records remain visible after their current surface is closed.
        rows.extend(
            self.standalone_connections
                .records()
                .iter()
                .map(|record| self.standalone_active_session_sidebar_row(record, cx)),
        );
        let host = self.tab_host.read(cx);
        let mut local_instances = host.local_sessions.iter().collect::<Vec<_>>();
        local_instances.sort_by_key(|(id, _)| id.0);

        let locals = local_instances.into_iter().filter_map(|(id, instance)| {
            let location = host.terminal_location(*id)?;
            let pane = host.panes().get(&location.pane_id)?;
            Some(LocalSession {
                id: *id,
                profile_id: instance.profile_id.as_deref(),
                discovery: instance
                    .discovery
                    .as_ref()
                    .map(|source| (source.source_id.as_str(), source.source_name.as_str())),
                title: &instance.title,
                cwd: instance.cwd.as_deref(),
                lifecycle: pane.read(cx).lifecycle(),
            })
        });
        append_local_rows(
            &mut rows,
            locals,
            self.connection_store.local_terminal_profiles(),
            self.settings_store.settings(),
            &self.i18n,
        );
        rows
    }
    fn render_active_sessions_footer(&self, rows: &[ActiveSessionSidebarRow]) -> AnyElement {
        let theme = self.tokens.ui;
        // Search and tree expansion affect presentation, never the workspace total.
        let node_connections: HashSet<_> = rows
            .iter()
            .filter_map(|row| self.node_router.connection_id_for_node(&row.node_id))
            .collect();
        let standalone_sftp_count = self
            .standalone_sftp_sessions
            .values()
            .filter(|runtime| {
                matches!(
                    runtime.handle.state(),
                    oxideterm_ssh::ConnectionState::Active | oxideterm_ssh::ConnectionState::Idle
                ) && !node_connections.contains(&runtime.connection_id)
            })
            .map(|runtime| &runtime.connection_id)
            .collect::<HashSet<_>>()
            .len();
        // FTP/FTPS runtimes are registered after connect and own any transfer
        // sockets. Count the runtime once, not its tabs or temporary sockets.
        let ftp_count = self
            .ftp_sessions
            .values()
            .filter(|runtime| !runtime.cancel.is_cancelled())
            .count();
        let container_files_count = self
            .container_file_sessions
            .values()
            .filter(|runtime| !runtime.cancel.is_cancelled())
            .count();
        let count = active_connection_count(rows)
            + standalone_sftp_count
            + ftp_count
            + container_files_count;
        // Deletion outcome takes over the footer label until the next
        // selection action resets it; otherwise both live counts are shown.
        session_view::footer(
            &self.tokens,
            &self.i18n,
            count,
            self.active_sessions.selection.selected.len(),
            self.active_sessions
                .selection
                .summary
                .map(|outcome| (outcome.removed, outcome.skipped)),
            self.workspace_sidebar_background(theme.shell_bg()),
            self.workspace_chrome_divider(),
        )
    }

    fn standalone_active_session_sidebar_row(
        &self,
        record: &standalone_connections::StandaloneConnectionRecord,
        cx: &App,
    ) -> ActiveSessionSidebarRow {
        let (readiness, terminal_ids) = match record.surface {
            Some(standalone_connections::StandaloneConnectionSurface::RemoteDesktop(tab_id)) => {
                let Some(session) = self.remote_desktop.read(cx).session(tab_id) else {
                    return ActiveSessionSidebarRow::standalone(record, None);
                };
                let session = session.read(cx);
                (
                    remote_desktop_readiness(session.active_session_status()),
                    Vec::new(),
                )
            }
            Some(standalone_connections::StandaloneConnectionSurface::Terminal(session_id)) => {
                let Some(shared_session) = self
                    .tab_host
                    .read(cx)
                    .terminal_location(session_id)
                    .and_then(|location| {
                        self.tab_host
                            .read(cx)
                            .panes()
                            .get(&location.pane_id)
                            .map(|pane| pane.read(cx).shared_session())
                    })
                else {
                    return ActiveSessionSidebarRow::standalone(record, None);
                };
                let terminal = shared_session.lock();
                (
                    standalone_terminal_readiness(record.kind, &terminal),
                    vec![session_id],
                )
            }
            None => return ActiveSessionSidebarRow::standalone(record, None),
        };
        ActiveSessionSidebarRow::standalone(record, Some((readiness, terminal_ids)))
    }
    pub(in crate::workspace) fn toggle_active_session_sidebar_view(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.active_sessions.toggle_mode();
        cx.notify();
    }

    fn expand_session(&mut self, change: Disclosure, cx: &mut Context<Self>) {
        let (key, expanded) = match change {
            Disclosure::Node(id, local) => {
                let expanded = if local {
                    self.active_sessions.local_expanded = !self.active_sessions.local_expanded;
                    self.active_sessions.local_expanded
                } else if !self.expanded_ssh_nodes.insert(id.clone()) {
                    self.expanded_ssh_nodes.remove(&id);
                    false
                } else {
                    true
                };
                (format!("session:{}:children", id.0), expanded)
            }
            Disclosure::Group {
                id,
                expanded,
                default_expanded,
            } => {
                self.active_sessions
                    .set_group_expanded(id.clone(), expanded, default_expanded);
                (format!("session-group:{}:children", id.0), expanded)
            }
            Disclosure::Standalone(id, key) => {
                if !self.expanded_standalone_connections.insert(id.clone()) {
                    self.expanded_standalone_connections.remove(&id);
                }
                (key, self.expanded_standalone_connections.contains(&id))
            }
        };
        self.begin_disclosure_motion(key, expanded, cx);
        cx.notify();
    }
}

impl SessionMetadata for WorkspaceApp {
    fn reconnecting(&self, id: &NodeId, cx: &App) -> bool {
        self.has_active_reconnect_job(id, cx)
    }
    fn icon(&self, id: &NodeId) -> oxideterm_gpui_connections::icons::SessionIcon {
        self.node_session_icon(id)
    }

    fn terminal_label(
        &self,
        session_id: TerminalSessionId,
        index: usize,
        cx: &App,
    ) -> (String, super::super::session_icons::SessionIcon) {
        let local_instance =
            self.tab_host
                .read(cx)
                .local_sessions
                .get(&session_id)
                .map(|instance| {
                    let label = instance
                        .discovery
                        .as_ref()
                        .map(|source| &source.target_label)
                        .unwrap_or(&instance.title);
                    (label.clone(), instance.profile_id.clone())
                });
        let text = local_instance
            .as_ref()
            .map(|(title, _)| format!("{title} #{}", session_id.0))
            .unwrap_or_else(|| {
                self.i18n
                    .t("sessions.tree.terminal")
                    .replace("{{number}}", &index.to_string())
            });
        let icon = local_instance
            .as_ref()
            .and_then(|(_, profile_id)| profile_id.as_deref())
            .and_then(|id| {
                self.connection_store
                    .local_terminal_profiles()
                    .iter()
                    .find(|profile| profile.id == id)
            })
            .and_then(|profile| {
                super::super::session_icons::session_icon_from_id(profile.icon.as_deref())
            })
            .unwrap_or(LucideIcon::Terminal.into());
        (text, icon)
    }
}
impl SessionPanelHost for WorkspaceApp {
    fn session_frame(&mut self, cx: &mut Context<Self>) -> SessionFrame {
        self.active_sessions.prune_groups(
            self.ssh_nodes
                .values()
                .map(|node| (node.endpoint.host.as_str(), node.endpoint.username.as_str())),
        );
        let rows = self.unfiltered_active_session_sidebar_rows(cx);
        self.active_sessions.selection.prune(&rows);
        let footer = self.render_active_sessions_footer(&rows);
        let rows = self.active_session_sidebar_display_rows(rows);

        let terminal = self.active_terminal_session_id(cx);
        let owner =
            terminal.and_then(|id| self.workspace_runtime.read(cx).ssh_terminal_node_id(id));
        let focus = SessionFocus::new(
            terminal,
            self.active_tab_id(cx),
            owner,
            self.active_content_tab_action_key(cx),
            &rows,
        );
        SessionFrame {
            rows,
            footer,
            focus,
        }
    }
    fn session_empty(&self, cx: &mut Context<Self>) -> Div {
        let empty = self
            .session_search_query
            .trim()
            .is_empty()
            .then(|| self.render_empty_sessions_sidebar_content(cx));
        session_view::empty_body(&self.tokens, &self.i18n, empty)
    }
    fn session_panel(
        &mut self,
        content: AnyElement,
        footer: AnyElement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_sidebar_panel(Some(content), Some(footer), window, cx)
    }
    fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.clear_active_session_selection(cx);
    }
    fn open_menu(&mut self, position: gpui::Point<gpui::Pixels>, cx: &mut Context<Self>) {
        self.open_active_session_context_menu(position, cx);
    }

    fn session_tree<'a>(&'a self, cx: &'a App, focus: &'a SessionFocus) -> SessionTree<'a> {
        SessionTree {
            metadata: self,
            focus,
            tokens: &self.tokens,
            i18n: &self.i18n,
            settings: self.settings_store.settings(),
            active_sessions: &self.active_sessions,
            node_router: &self.node_router,
            connection_store: &self.connection_store,
            standalone_connections: &self.standalone_connections,
            expanded_ssh_nodes: &self.expanded_ssh_nodes,
            expanded_standalone_connections: &self.expanded_standalone_connections,
            disclosure_motions: &self.disclosure_motions,
            privacy_mode: self.privacy_mode,
            auth_prompt: self
                .connections
                .flow
                .read(cx)
                .has_keyboard_interactive_challenge(),
        }
    }

    fn session_request(
        &mut self,
        request: SessionRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use SessionRequest::*;
        match request {
            Select(target, mode, expand) => {
                if let Some(target) = target {
                    self.apply_active_session_selection(target, mode, cx);
                } else {
                    self.clear_active_session_selection(cx);
                }
                if let Some(change) = expand {
                    self.expand_session(change, cx);
                }
            }
            Expand(change) => self.expand_session(change, cx),
            Reorder(from, to) => {
                // A drop can outlive the rendered tree. Recheck both owners against the unfiltered order.
                let rows = self.unfiltered_active_session_sidebar_rows(cx);
                let sidebar = &mut self.settings_store.settings_mut().sidebar_ui;
                if let Some(order) = self.active_sessions.reorder(
                    rows,
                    sidebar.session_sort_order,
                    &sidebar.session_manual_order,
                    &from,
                    &to,
                ) {
                    sidebar.session_manual_order = order;
                    sidebar.session_sort_order = SessionSortOrder::Default;
                    self.persist_sidebar_settings(cx);
                    cx.notify();
                }
            }
            Menu(position, node) => {
                self.open_active_session_context_menu_for_node(position, node, cx)
            }
            Tooltip(id, label, position) => self.queue_workspace_tooltip(
                id,
                label,
                f32::from(position.x) + 12.0,
                f32::from(position.y) + 16.0,
                cx,
            ),
            Leave(id) => self.clear_workspace_tooltip(&id, cx),
            OpenLocal(profile) => {
                if let Some(profile) = profile {
                    self.open_saved_local_terminal_profile(&profile, window, cx);
                } else {
                    self.open_local_shell_launcher(cx);
                }
            }
            RemoveLocal(id) => {
                self.remove_local_profile_session(&id, window, cx);
            }
            Focus(id) => {
                self.focus_terminal_session(id, window, cx);
            }
            Close(id) => {
                self.close_terminal_session(id, window, cx);
            }
            OpenDesktop(id) => {
                self.set_active_tab(id, window, cx);
            }
            Standalone(id, action) => match action {
                SessionNodeRowAction::Disconnect => {
                    self.disconnect_standalone_connection(&id, window, cx)
                }
                SessionNodeRowAction::Remove => self.remove_standalone_connection(&id, window, cx),
                _ => self.reconnect_standalone_connection(&id, window, cx),
            },
            Lifecycle(id, SessionNodeRowAction::Remove) => {
                self.remove_inactive_session_tree_node(&id, window, cx)
            }
            Lifecycle(id, SessionNodeRowAction::CancelReconnect) => {
                self.cancel_reconnect_for_node(&id, cx)
            }
            Lifecycle(id, SessionNodeRowAction::Disconnect) => {
                self.request_disconnect_ssh_node(&id, window, cx)
            }
            Lifecycle(id, SessionNodeRowAction::Connect | SessionNodeRowAction::Reconnect)
            | Terminal(id) => {
                let _ = self.queue_ssh_terminal_tab_for_sidebar_node(id, window, cx);
            }
            Sftp(id) => {
                self.open_sftp_tab(id, window, cx);
            }
            Console(id) => {
                self.open_sftp_console_for_node(id, None, window, cx);
            }
            Ide(id) => {
                self.open_ide_folder_picker_tab(id, window, cx);
            }
            Forwards(id) => {
                self.open_forwards_tab(id, window, cx);
            }
            Save(id) => {
                self.open_save_runtime_node_form(id, window, cx);
            }
            DrillDown(id) => {
                self.open_drill_down_form(id, window, cx);
            }
            Edit(id, saved) => {
                if let Some(saved) = saved {
                    self.open_saved_connection_reconnect_editor(id, &saved, window, cx);
                } else {
                    self.open_runtime_node_reconnect_editor(id, window, cx);
                }
            }
        }
    }
}
#[cfg(test)]
mod terminal_open_tests {
    use super::*;

    #[test]
    fn sidebar_terminal_uses_current_saved_command_or_temporary_node_command() {
        let node_id = NodeId::new("temporary");
        let router = NodeRouter::new(SshConnectionRegistry::new(ConnectionPoolConfig::default()));
        router.upsert_node(
            node_id.clone(),
            SshConfig {
                post_connect_command: Some("cd /srv/original".into()),
                ..Default::default()
            },
        );
        let mut saved: oxideterm_connections::SavedConnection =
            serde_json::from_value(serde_json::json!({
                "id": "saved", "name": "Saved connection", "host": "example.com",
                "port": 22, "username": "ops", "auth": { "type": "password" },
                "created_at": "2026-01-01T00:00:00Z"
            }))
            .unwrap();
        for command in [Some("cd /srv/updated"), None] {
            saved.post_connect_command = command.map(str::to_owned);
            assert_eq!(
                resolve_ssh_node_post_connect_command(Some(&saved), &router, &node_id).as_deref(),
                command,
            );
        }
        assert_eq!(
            resolve_ssh_node_post_connect_command(None, &router, &node_id).as_deref(),
            Some("cd /srv/original"),
        );
    }

    #[test]
    fn inactive_cleanup_checks_runtime_descendants() {
        let router = NodeRouter::new(SshConnectionRegistry::new(ConnectionPoolConfig::default()));
        let parent = NodeId::new("parent");
        let child = NodeId::new("child");
        let terminal = NodeId::new("terminal");
        router.upsert_node(parent.clone(), SshConfig::default());
        let store = router.runtime_store();
        store
            .upsert_child_node(parent.clone(), child.clone(), SshConfig::default())
            .unwrap();
        store
            .upsert_child_node(child.clone(), terminal.clone(), SshConfig::default())
            .unwrap();
        let can_remove = |id| session_subtree_is_inactive(&router, id, |_| false);
        assert!(can_remove(&parent));

        router.bind_terminal_session(&terminal, "terminal").unwrap();
        assert!(!can_remove(&parent));
        assert!(!can_remove(&child));
        router.remove_runtime_subtree(&terminal);

        router.bind_sftp_session(&child, "sftp", None).unwrap();
        assert!(
            !can_remove(&parent),
            "an SFTP-only descendant protects its parent"
        );
        router.remove_runtime_subtree(&child);
        assert!(can_remove(&parent));
    }
}

#[cfg(test)]
mod selection_prune_tests {
    use super::*;
    use crate::workspace::session_manager::tests::isolated_workspace_fixture;
    use gpui::TestAppContext;

    fn ssh_config(host: &str) -> SshConfig {
        SshConfig {
            host: host.into(),
            username: "test".into(),
            auth: oxideterm_ssh::AuthMethod::Agent,
            ..Default::default()
        }
    }

    #[gpui::test]
    fn search_filter_does_not_prune_hidden_rows(cx: &mut TestAppContext) {
        let Some(_dir) = isolated_workspace_fixture(cx, "OXIDETERM_SELECTION_PRUNE_DIR") else {
            return;
        };
        let mut settings = SettingsStore::load_from_path(default_settings_path()).unwrap();
        settings.settings_mut().onboarding_completed = true;
        settings.settings_mut().ssh_config.auto_load_hosts = false;
        settings.save().unwrap();
        cx.executor().allow_parking();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let ws = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(ws, window, cx)
        });
        let ws = shell.read_with(cx, |shell, _| shell.session_entity());
        ws.update(cx, |ws, cx| {
            let alpha =
                ws.materialize_ssh_root_node(ssh_config("alpha.invalid"), "Alpha".into(), None);
            let beta =
                ws.materialize_ssh_root_node(ssh_config("beta.invalid"), "Beta".into(), None);
            let target = |id: &NodeId| ActiveSessionSelectionTarget::Node(id.clone());
            ws.active_sessions.selection.selected = HashSet::from([target(&alpha), target(&beta)]);
            ws.active_sessions.selection.anchor = Some(target(&alpha));
            // The query hides the Alpha row; pruning must still treat it as
            // live because the unfiltered row list is the ownership source.
            ws.session_search_query = "beta".into();
            ws.prune_active_session_selection(cx);
            assert!(
                ws.active_sessions
                    .selection
                    .selected
                    .contains(&target(&alpha)),
                "search must not deselect a hidden row"
            );
            assert!(
                ws.active_sessions
                    .selection
                    .selected
                    .contains(&target(&beta))
            );
            assert_eq!(
                ws.active_sessions.selection.anchor.as_ref(),
                Some(&target(&alpha))
            );
        });
    }
}

#[cfg(test)]
mod host_view_render_tests {
    use super::*;
    use gpui::TestAppContext;

    fn isolated_fixture(cx: &mut TestAppContext, fixture_key: &str) -> Option<std::path::PathBuf> {
        isolated_fixture_named(cx.test_function_name().unwrap(), fixture_key)
    }

    fn isolated_fixture_named(test_name: &str, fixture_key: &str) -> Option<std::path::PathBuf> {
        let executable = std::env::current_exe().unwrap();
        if let Some(fixture_dir) = std::env::var_os(fixture_key) {
            let fixture_dir = std::path::PathBuf::from(fixture_dir);
            assert!(default_settings_path().starts_with(&fixture_dir));
            return Some(fixture_dir);
        }
        let directory = tempfile::tempdir_in(executable.parent().unwrap()).unwrap();
        let child = directory.path().join(executable.file_name().unwrap());
        std::fs::hard_link(&executable, &child).unwrap();
        std::fs::write(directory.path().join("portable"), []).unwrap();
        let output = std::process::Command::new(child)
            .arg(test_name)
            .arg("--nocapture")
            .env(fixture_key, directory.path())
            .env_remove("APPIMAGE")
            .current_dir(directory.path())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        None
    }

    #[gpui::test]
    fn discovery_pty_sidebar_groups_by_source_in_both_views(cx: &mut TestAppContext) {
        let Some(_dir) = isolated_fixture(cx, "OXIDETERM_DISCOVERY_SIDEBAR_TEST_DIR") else {
            return;
        };
        cx.executor().allow_parking();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let ws = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(ws, window, cx)
        });
        let ws = shell.read_with(cx, |shell, _| shell.session_entity());
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                let config = || {
                    #[cfg(unix)]
                    let shell = oxideterm_terminal::ShellInfo::new("fixture", "Fixture", "/bin/sh");
                    #[cfg(windows)]
                    let shell = oxideterm_terminal::ShellInfo::new("fixture", "Fixture", "cmd.exe");
                    LocalPtyConfig {
                        shell: Some(shell),
                        load_profile: false,
                        ..Default::default()
                    }
                };
                let (local, _) = ws
                    .create_local_terminal_tab_with_owned_session(
                        config(),
                        "Shell".into(),
                        window,
                        cx,
                    )
                    .unwrap();
                assert!(ws.active_terminal_cwd_scope_and_pane(cx).is_some());
                let mut open = |id: &str| {
                    let source = oxideterm_discovery::DiscoverySource {
                        id: id.into(),
                        name: "Machines".into(),
                        ..Default::default()
                    };
                    ws.create_discovery_terminal_tab(
                        config(),
                        &source,
                        "web".into(),
                        "Machines · web".into(),
                        window,
                        cx,
                    )
                    .unwrap()
                    .0
                };
                let first = open("one");
                let sibling = open("one");
                let other = open("two");
                assert!(ws.active_terminal_cwd_scope_and_pane(cx).is_none());
                let context = ws.terminal_command_context(cx);
                assert!(context.is_remote_terminal());
                assert_eq!(context.target_label, "Machines · web");
                for view in [
                    ActiveSessionSidebarViewMode::Host,
                    ActiveSessionSidebarViewMode::Tree,
                ] {
                    ws.active_sessions.mode = view;
                    let rows = ws.active_session_sidebar_display_rows(
                        ws.unfiltered_active_session_sidebar_rows(cx),
                    );
                    let row = |group: TerminalGroup| {
                        rows.iter()
                            .find(|r| r.terminal_group.as_ref() == Some(&group))
                            .unwrap()
                    };
                    assert!(
                        row(TerminalGroup::Local)
                            .node_view
                            .terminal_ids
                            .contains(&local)
                    );
                    assert!(
                        !row(TerminalGroup::Local)
                            .node_view
                            .terminal_ids
                            .contains(&first)
                    );
                    let production = row(TerminalGroup::Discovery("one".into()));
                    assert_eq!(production.title, "Machines");
                    assert_eq!(production.node_view.terminal_ids, [first, sibling]);
                    assert_eq!(
                        row(TerminalGroup::Discovery("two".into()))
                            .node_view
                            .terminal_ids,
                        [other]
                    );
                }
            })
        });
    }
}
