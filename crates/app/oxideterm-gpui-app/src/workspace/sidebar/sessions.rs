use super::*;
use gpui::Div;
#[cfg(test)]
use oxideterm_gpui_connections::active_sessions::TerminalGroup;
use oxideterm_gpui_connections::active_sessions::{
    ActiveSessionSelectionMode, ActiveSessionSelectionTarget, ActiveSessionSidebarRow,
    ActiveSessions, Disclosure, LocalSession, OpenNodePage, OpenNodePageKind,
    SessionContextMenuTarget, SessionFocus, SessionFrame, SessionMetadata, SessionNodeRowAction,
    SessionPanelHost, SessionRequest, SessionTree, append_local_rows,
    standalone_terminal_readiness, total_active_connections,
};
use oxideterm_gpui_ssh_runtime::sessions::{
    resolve_ssh_node_post_connect_command, session_rows, session_subtree_is_inactive,
};
use oxideterm_settings::SessionSortOrder;

impl WorkspaceApp {
    pub(in crate::workspace) fn render_session_search_input(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        session_view::search_row(
            &self.tokens,
            self.rail_surface_background(RailSide::Left, self.tokens.ui.shell_bg()),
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
                    this.persist_sidebar_settings_store(cx);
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
    pub(in crate::workspace) fn can_remove_inactive_session_subtree(
        &self,
        node_id: &NodeId,
        cx: &App,
    ) -> bool {
        let runtime = self.workspace_runtime.read(cx);
        let dedicated_sftp = self.dedicated_sftp_connections.lock();
        session_subtree_is_inactive(&self.node_router, node_id, |id| {
            runtime.has_session_connection_work(id)
                || self.ssh_tunnels.has_pending_start(id)
                || self.connections.flow.read(cx).proxy_chain_needs_node(id)
                || self
                    .forwarding_service
                    .manager_for_node(id)
                    .is_some_and(|manager| manager.active_forward_count() > 0)
                || self
                    .sftp_transfer_manager
                    .has_unfinished_transfer_for_node(&id.0)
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
        let mut standalone = HashSet::new();
        self.session_retention.removing_batch = true;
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
                    self.remove_session_tree_for_replacement(&node_id, window, cx);
                    removed += 1;
                }
                ActiveSessionSelectionTarget::Standalone(connection_id) => {
                    if self.standalone_connections.record(&connection_id).is_none() {
                        continue;
                    }
                    self.close_removed_standalone_surface(&connection_id, window, cx);
                    standalone.insert(connection_id);
                    removed += 1;
                }
                ActiveSessionSelectionTarget::Plugin(instance_id) => {
                    if !self
                        .plugin_entity
                        .read(cx)
                        .connections
                        .sessions
                        .contains_key(&instance_id)
                    {
                        continue;
                    }
                    self.remove_plugin_connection(&instance_id, window, cx);
                    removed += 1;
                }
            }
        }

        self.session_retention.removing_batch = false;
        let nodes = std::mem::take(&mut self.session_retention.removed_nodes);
        if !standalone.is_empty() {
            self.standalone_connections
                .remove_closed_records(&standalone);
        }
        self.active_sessions
            .selection
            .finish_removal(selected, removed, &covered);
        self.finish_removed_session_records(&nodes, &standalone, cx);
        if !self.sync_session_retention(cx) && !nodes.is_empty() {
            self.persist_session_tree_snapshot();
        }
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
        if self.rails.left.collapsed()
            || self.effective_sidebar_panel_section() != SidebarSection::Sessions
        {
            return None;
        }
        self.active_sessions.selection_menu(
            self,
            &self.tokens,
            &self.i18n,
            self.privacy_mode,
            Self::toggle_privacy_mode,
            |app, _| app.active_sessions.context_menu = None,
            window,
            cx,
        )
    }

    /// Opens the active sessions context menu at the pointer position.
    pub(super) fn open_active_session_context_menu(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.open_active_session_context_menu_for_target(
            position,
            SessionContextMenuTarget::Empty,
            cx,
        );
    }

    fn open_active_session_context_menu_for_target(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
        target: SessionContextMenuTarget,
        cx: &mut Context<Self>,
    ) {
        self.session_sort_menu_open = false;
        self.active_sessions.context_menu =
            Some((f32::from(position.x), f32::from(position.y), target));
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
            .runtime_store()
            .default_project_directory(node_id)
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
        if !self.node_router.contains_node(&node_id) {
            anyhow::bail!("SSH node {} has no runtime config", node_id.0);
        }
        let open_sftp_on_connect = self.resolve_open_sftp_on_connect(
            saved_connection_id.as_deref(),
            open_sftp_on_connect_override,
        );
        self.queue_ssh_terminal_tab_for_node_with_mark_used(
            self.manual_sidebar_origin(),
            node_id,
            crate::workspace::tabs::SshOpenPreflight::SessionTree,
            post_connect_command,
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
    pub(in crate::workspace) fn unfiltered_active_session_sidebar_rows(
        &self,
        cx: &App,
    ) -> Vec<ActiveSessionSidebarRow> {
        let mut rows = session_rows(&self.node_router, &self.ssh_nodes);

        // Standalone records remain visible after their current surface is closed.
        rows.extend(
            self.standalone_connections
                .records()
                .iter()
                .map(|record| self.standalone_active_session_sidebar_row(record, cx)),
        );
        self.append_plugin_active_session_rows(&mut rows, cx);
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
    fn render_active_sessions_footer(
        &self,
        rows: &[ActiveSessionSidebarRow],
    ) -> Option<AnyElement> {
        let theme = self.tokens.ui;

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
        let count = total_active_connections(
            rows,
            &self.node_router,
            self.standalone_sftp_sessions
                .values()
                .map(|runtime| (&runtime.connection_id, runtime.handle.state())),
            ftp_count,
            container_files_count,
        );
        let selected = self.active_sessions.selection.selected.len();
        let summary = self
            .active_sessions
            .selection
            .summary
            .map(|outcome| (outcome.removed, outcome.skipped));
        if rows.is_empty() && count == 0 && selected == 0 && summary.is_none() {
            return None;
        }
        // Deletion outcome takes over the footer label until the next
        // selection action resets it; otherwise both live counts are shown.
        Some(session_view::footer(
            &self.tokens,
            &self.i18n,
            count,
            selected,
            summary,
            self.rail_surface_background(RailSide::Left, theme.shell_bg()),
            self.workspace_chrome_divider(),
        ))
    }

    fn standalone_active_session_sidebar_row(
        &self,
        record: &standalone_connections::StandaloneConnectionRecord,
        cx: &App,
    ) -> ActiveSessionSidebarRow {
        ActiveSessionSidebarRow::from_surface(
            record,
            |tab_id| {
                Some(
                    self.remote_desktop
                        .read(cx)
                        .session(tab_id)?
                        .read(cx)
                        .active_session_status(),
                )
            },
            |tab_id| {
                self.sqlite
                    .entity
                    .read(cx)
                    .session(tab_id)
                    .map(|_| ActiveSessionReadiness::Ready)
            },
            |session_id| {
                let host = self.tab_host.read(cx);
                let location = host.terminal_location(session_id)?;
                let shared = host
                    .panes()
                    .get(&location.pane_id)?
                    .read(cx)
                    .shared_session();
                let terminal = shared.lock();
                Some(standalone_terminal_readiness(record.kind, &terminal))
            },
        )
    }

    fn append_plugin_active_session_rows(&self, rows: &mut Vec<ActiveSessionSidebarRow>, cx: &App) {
        let plugins = self.plugin_entity.read(cx);
        if plugins.connections.sessions.is_empty() {
            return;
        }
        let host = self.tab_host.read(cx);
        let mut by_terminal: std::collections::HashMap<_, _> = plugins
            .connections
            .sessions
            .values()
            .filter_map(|session| {
                session
                    .terminal
                    .as_ref()
                    .map(|term| (Arc::as_ptr(term), None))
            })
            .collect();
        let mut remaining = by_terminal.len();
        for (pane_id, pane) in host.panes() {
            if remaining == 0 {
                break;
            }
            if let Some(slot) = by_terminal.get_mut(&Arc::as_ptr(&pane.read(cx).shared_session()))
                && slot.is_none()
                && let Some(session) = host.terminal_session_id_for_pane(*pane_id)
            {
                *slot = Some(session);
                remaining -= 1;
            }
        }
        let mut entries: Vec<_> = plugins
            .connections
            .sessions
            .iter()
            .map(|(instance_id, session)| {
                let terminal = session
                    .terminal
                    .as_ref()
                    .and_then(|shared| by_terminal.get(&Arc::as_ptr(shared)).copied().flatten());
                let title = if session.title.is_empty() {
                    session
                        .definition
                        .as_ref()
                        .map(|def| def.title.clone())
                        .unwrap_or_else(|| session.plugin_id.clone())
                } else {
                    session.title.clone()
                };
                let plugin_session =
                    oxideterm_gpui_connections::active_sessions::PluginActiveSession {
                        instance_id: instance_id.clone(),
                        plugin_id: session.plugin_id.clone(),
                        profile_id: session.profile_id.clone(),
                        icon: session.icon_name().to_string(),
                        badge: session.badge().map(str::to_string),
                        summary: session.summary.clone(),
                        error_message: session.error_message.clone(),
                        status: session.status.to_string(),
                        busy: session.busy,
                        has_unsaved_changes: session.has_unsaved_changes,
                        supports_reconnect: session.supports_reconnect(),
                        tab: session.tab,
                        terminal,
                    };
                (title, session.parent_node_id.clone(), plugin_session)
            })
            .collect();
        entries.sort_by_cached_key(|(title, _, session)| {
            (title.to_lowercase(), session.instance_id.clone())
        });
        let known = rows
            .iter()
            .map(|r| r.node_id.clone())
            .collect::<std::collections::HashSet<_>>();
        let mut nested = std::collections::HashMap::<_, Vec<_>>::new();
        let mut roots = Vec::new();
        for (title, parent, session) in entries {
            if let Some(id) = parent.filter(|id| known.contains(id)) {
                nested.entry(id).or_default().push((title, session));
            } else {
                roots.push(ActiveSessionSidebarRow::plugin(title, None, 0, session));
            }
        }
        // Descendants precede their parent's plugin children, even for jump chains.
        if !nested.is_empty() {
            let original = std::mem::take(rows);
            rows.reserve(original.len() + plugins.connections.sessions.len());
            let mut ends = Vec::<(usize, NodeId)>::new();
            let parents = nested
                .keys()
                .cloned()
                .collect::<std::collections::HashSet<_>>();
            let mut flush = |depth: usize,
                             rows: &mut Vec<ActiveSessionSidebarRow>,
                             ends: &mut Vec<(usize, NodeId)>| {
                while ends.last().is_some_and(|(level, _)| *level >= depth) {
                    let (level, id) = ends.pop().unwrap();
                    let children = nested.remove(&id).unwrap();
                    let count = children.len();
                    for (i, (title, session)) in children.into_iter().enumerate() {
                        let mut child = ActiveSessionSidebarRow::plugin(
                            title,
                            Some(id.clone()),
                            level + 1,
                            session,
                        );
                        child.is_last = i + 1 == count;
                        rows.push(child);
                    }
                }
            };
            for mut row in original {
                flush(row.depth, rows, &mut ends);
                if row.parent_id.as_ref().is_some_and(|p| parents.contains(p)) {
                    row.is_last = false;
                }
                if parents.contains(&row.node_id) {
                    row.has_children = true;
                    ends.push((row.depth, row.node_id.clone()));
                }
                rows.push(row);
            }
            flush(0, rows, &mut ends);
        }
        rows.extend(roots);
    }

    pub(in crate::workspace) fn toggle_active_session_sidebar_view(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.active_sessions.toggle_mode();
        cx.notify();
    }

    fn expand_session(&mut self, change: Disclosure, cx: &mut Context<Self>) {
        let (key, expanded) = self.active_sessions.disclose(
            change,
            &mut self.expanded_ssh_nodes,
            &mut self.expanded_standalone_connections,
        );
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

    fn terminal_activity(
        &self,
        session_id: TerminalSessionId,
        cx: &App,
    ) -> Option<oxideterm_gpui_shell::sessions::tree::TerminalRowBadge> {
        if self.privacy_mode || self.app_lock.locked {
            return None;
        }
        let host = self.tab_host.read(cx);
        let location = host.terminal_location(session_id)?;
        let pane = host.panes().get(&location.pane_id)?;
        let indicator = oxideterm_gpui_terminal::activity::indicator(
            &pane.read(cx).program_activity,
            &self.tokens,
        )?;
        Some(oxideterm_gpui_shell::sessions::tree::TerminalRowBadge {
            icon: indicator.icon,
            color: indicator.color,
            progress: indicator.progress,
            attention: indicator.attention,
        })
    }
    fn open_node_pages(&self, id: &NodeId, cx: &App) -> Vec<OpenNodePage> {
        let active_tab_id = self.active_content_tab_id(cx);
        let ide_workspace = self.ide_workspace.read(cx);
        let forwarding = self.forwarding.read(cx);
        let mut sftp_count = 0usize;
        let mut ide_count = 0usize;
        let mut forwards_count = 0usize;
        let mut pages = Vec::new();
        for tab in self.tabs(cx) {
            let kind = match tab.kind {
                oxideterm_workspace::TabKind::Sftp
                    if self.sftp_tab_nodes.get(&tab.id) == Some(id) =>
                {
                    sftp_count += 1;
                    Some((
                        OpenNodePageKind::Sftp,
                        sftp_count,
                        self.i18n.t("sessions.tree.actions.sftp"),
                    ))
                }
                oxideterm_workspace::TabKind::Ide
                    if ide_workspace.node_for_tab(tab.id) == Some(id) =>
                {
                    ide_count += 1;
                    Some((
                        OpenNodePageKind::Ide,
                        ide_count,
                        self.i18n.t("connections.monitor.ide"),
                    ))
                }
                oxideterm_workspace::TabKind::Forwards
                    if forwarding.node_for_tab(tab.id).as_ref() == Some(id) =>
                {
                    forwards_count += 1;
                    Some((
                        OpenNodePageKind::Forwards,
                        forwards_count,
                        self.i18n.t("sessions.tree.actions.port_forwarding"),
                    ))
                }
                _ => None,
            };
            if let Some((kind, ordinal, base_label)) = kind {
                let title = if ordinal > 1 {
                    format!("{base_label} #{ordinal}")
                } else {
                    base_label
                };
                pages.push(OpenNodePage {
                    tab_id: tab.id,
                    kind,
                    title,
                    active: active_tab_id == Some(tab.id),
                });
            }
        }
        pages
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
        footer: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_sidebar_panel(Some(content), footer, window, cx)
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
            DeployKey(id) => self.open_deploy_public_key_dialog(id, cx),
            RemoveSelected => self.remove_selected_active_sessions(window, cx),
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
                    self.persist_sidebar_settings_store(cx);
                    cx.notify();
                }
            }
            Menu(position, target) => {
                self.open_active_session_context_menu_for_target(position, target, cx)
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
                if self.focus_terminal_session(id, window, cx) {
                    self.dismiss_sidebar_overlay(cx);
                }
            }
            Close(id) => {
                if let Some(location) = self.tab_host.read(cx).terminal_location(id) {
                    self.request_close_terminal_pane(location.tab_id, location.pane_id, window, cx);
                }
            }
            FocusTab(id) | OpenDesktop(id) => {
                self.set_active_tab(id, window, cx);
                self.dismiss_sidebar_overlay(cx);
            }
            CloseTab(id) => {
                self.request_close_tab_by_id(id, window, cx);
            }
            Standalone(id, action) => match action {
                SessionNodeRowAction::Disconnect => {
                    self.disconnect_standalone_connection(&id, window, cx)
                }
                SessionNodeRowAction::DisconnectAndRemove => {
                    self.disconnect_and_remove_standalone_connection(&id, window, cx)
                }
                SessionNodeRowAction::Remove => self.remove_standalone_connection(&id, window, cx),
                _ => self.reconnect_standalone_connection(&id, window, cx),
            },
            Plugin(instance_id, action) => match action {
                SessionNodeRowAction::Disconnect => {
                    self.disconnect_plugin_connection(&instance_id, cx)
                }
                SessionNodeRowAction::DisconnectAndRemove | SessionNodeRowAction::Remove => {
                    self.remove_plugin_connection(&instance_id, window, cx)
                }
                _ => self.reconnect_plugin_connection(&instance_id, cx),
            },
            OpenPluginTab(instance_id) => {
                self.focus_or_reopen_plugin_connection_tab(&instance_id, window, cx);
                self.dismiss_sidebar_overlay(cx);
            }
            Lifecycle(id, SessionNodeRowAction::Remove) => {
                self.remove_inactive_session_tree_node(&id, window, cx)
            }
            Lifecycle(id, SessionNodeRowAction::CancelReconnect) => {
                self.cancel_reconnect_for_node(&id, cx)
            }
            Lifecycle(id, SessionNodeRowAction::Disconnect) => {
                self.request_disconnect_ssh_node(&id, window, cx)
            }
            Lifecycle(id, SessionNodeRowAction::DisconnectAndRemove) => {
                self.request_disconnect_and_remove_ssh_node(&id, window, cx)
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
