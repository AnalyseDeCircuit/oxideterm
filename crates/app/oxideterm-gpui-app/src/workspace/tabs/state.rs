use super::*;

impl WorkspaceApp {
    pub(in crate::workspace) fn insert_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.insert_tab_in_group(tab, None, cx);
    }

    pub(super) fn insert_tab_in_group(
        &mut self,
        tab: Tab,
        group: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        let tab_id = tab.id;
        tracing::debug!(tab_id = ?tab_id, kind = ?tab.kind, "workspace tab opened");
        if tab.kind == TabKind::Sftp {
            self.ensure_sftp_page(tab_id, cx);
        }
        self.register_tab_surface(&tab, cx);
        let previous_active_tab_id = self.tab_host.update(cx, |tab_host, _| match group {
            Some(right) => tab_host.insert_and_select_group_terminal(tab, right),
            None => tab_host.insert_and_select_main_tab(tab),
        });
        self.apply_main_window_active_tab_change(previous_active_tab_id, Some(tab_id), cx);
    }

    pub(in crate::workspace) fn register_tab_surface(&mut self, tab: &Tab, cx: &mut App) {
        let tab_id = tab.id;
        let surface_kind =
            crate::workspace::root::helpers::tab_background_key(&tab.kind).to_string();
        let surface_label = if tab.title.trim().is_empty() {
            surface_kind.clone()
        } else {
            tab.title.clone()
        };
        let stable_surface_ref = oxideterm_ai::StableResourceRef::new(
            oxideterm_ai::StableResourceKind::AppSurface,
            surface_kind,
            Some(surface_label.clone()),
        )
        .ok();
        // Tab insertion is the mount boundary for exact focus authority. The
        // stable reference is optional because not every internal tab is openable.
        self.ai.authority.update(cx, |runtime, _cx| {
            runtime.register_app_surface(tab_id, surface_label, stable_surface_ref);
        });
    }

    pub(in crate::workspace) fn alloc_tab_id(&mut self, cx: &mut App) -> TabId {
        self.tab_host
            .update(cx, |tab_host, _| tab_host.alloc_tab_id())
    }

    pub(in crate::workspace) fn alloc_pane_id(&mut self, cx: &mut App) -> PaneId {
        self.tab_host
            .update(cx, |tab_host, _| tab_host.alloc_pane_id())
    }

    pub(in crate::workspace) fn alloc_session_id(&mut self, cx: &mut App) -> TerminalSessionId {
        self.tab_host
            .update(cx, |tab_host, _| tab_host.alloc_session_id())
    }

    /// Keeps root window focus state and Entity-owned navigation history in one write path.
    pub(in crate::workspace) fn set_main_window_active_tab(
        &mut self,
        active_tab_id: Option<TabId>,
        cx: &mut App,
    ) {
        if let Some(tab) = active_tab_id {
            self.reveal_tab_scope(tab, cx);
        }
        let previous_active_tab_id = self
            .tab_host
            .update(cx, |tab_host, _| tab_host.select_main_tab(active_tab_id));
        if let Some(id) = active_tab_id.filter(|id| self.sftp_pages.contains_key(id)) {
            self.sftp_focused_surface = sftp::SftpSurfaceId::Tab(id);
        }
        self.apply_main_window_active_tab_change(
            previous_active_tab_id,
            self.active_tab_id(cx),
            cx,
        );
    }

    pub(in crate::workspace) fn apply_main_window_active_tab_change(
        &mut self,
        previous_active_tab_id: Option<TabId>,
        active_tab_id: Option<TabId>,
        cx: &mut App,
    ) {
        self.sync_visible_main_tabs(cx);
        if previous_active_tab_id != active_tab_id {
            self.privilege_prompt_sync_task = None;
            self.terminal
                .update(cx, |state, _| state.sftp_focus_pane = None);
            let mut previous_panes = Vec::new();
            if let Some(root) = previous_active_tab_id
                .and_then(|id| self.tab_by_id(id, cx))
                .and_then(|tab| tab.root_pane.as_ref())
            {
                root.collect_pane_ids(&mut previous_panes);
            }
            for pane_id in previous_panes {
                if let Some(pane) = self.tab_host.read(cx).panes().get(&pane_id).cloned() {
                    pane.update(cx, |pane, cx| pane.clear_terminal_interactions(cx));
                }
            }
            self.sync_active_terminal_metadata_context(cx);
            self.sync_active_terminal_recording_elapsed_tick(cx);
            self.sync_active_privilege_prompt_inline_hint(cx);
        }
    }

    pub(in crate::workspace) fn sync_visible_main_tabs(&mut self, cx: &mut App) {
        let host = self.tab_host.read(cx);
        let visible = [host.group_selection(false), host.group_selection(true)];
        let previous = host.synced_main_tabs;
        if previous == visible {
            return;
        }
        self.tab_host
            .update(cx, |host, _| host.synced_main_tabs = visible);
        self.sync_terminal_render_caches(cx);
        // Moving focus between two mounted surfaces must not pause either one.
        let mut resync_forwards = false;
        let mut resync_graphics = false;
        let mut resync_knowledge = false;
        for id in previous.into_iter().chain(visible).flatten() {
            if previous.contains(&Some(id)) == visible.contains(&Some(id)) {
                continue;
            }
            self.sync_ide_surface_mount(id, cx);
            self.sync_remote_desktop_frame_visibility(id, cx);
            let mut pages = Vec::new();
            if let Some(root) = self
                .tab_by_id(id, cx)
                .and_then(|tab| tab.root_pane.as_ref())
            {
                root.collect_page_ids(&mut pages);
            }
            for page in std::iter::once(id).chain(pages) {
                if page != id {
                    self.sync_remote_desktop_frame_visibility(page, cx);
                }
                match self.tab_by_id(page, cx).map(|t| &t.kind) {
                    Some(TabKind::Forwards) => resync_forwards = true,
                    Some(TabKind::Graphics) => resync_graphics = true,
                    Some(TabKind::Knowledge) => resync_knowledge = true,
                    // A removed container can no longer describe the pages that it hid.
                    None => {
                        resync_forwards = true;
                        resync_graphics = true;
                        resync_knowledge = true;
                    }
                    _ => {}
                }
            }
        }
        self.sync_host_tools_lifecycle(false, cx);
        if resync_forwards {
            self.sync_forwarding_sampling_visibility(cx);
        }
        if resync_graphics {
            self.sync_graphics_surface_visibility(cx);
        }
        if resync_knowledge {
            self.sync_knowledge_cache_visibility(cx);
        }
    }

    pub(in crate::workspace) fn sync_terminal_render_caches(&self, cx: &mut App) {
        self.tab_host.update(cx, |host, cx| {
            host.sync_terminal_render_caches(!self.app_lock.locked, cx);
        });
    }

    pub(in crate::workspace) fn tabs<'a>(&self, cx: &'a App) -> &'a [Tab] {
        self.tab_host.read(cx).tabs()
    }

    pub(in crate::workspace) fn main_tabs<'a>(
        &self,
        cx: &'a App,
    ) -> impl DoubleEndedIterator<Item = (usize, &'a Tab)> + use<'a> {
        self.tab_host.read(cx).main_tabs()
    }

    pub(in crate::workspace) fn active_tab_id(&self, cx: &App) -> Option<TabId> {
        self.tab_host.read(cx).active_tab_id()
    }

    pub(in crate::workspace) fn active_tab_index(&self, cx: &App) -> Option<usize> {
        self.tab_host.read(cx).active_tab_index()
    }

    pub(in crate::workspace) fn tab_index_by_id(&self, tab_id: TabId, cx: &App) -> Option<usize> {
        self.tab_host.read(cx).tab_index_by_id(tab_id)
    }

    pub(in crate::workspace) fn tab_by_id<'a>(
        &self,
        tab_id: TabId,
        cx: &'a App,
    ) -> Option<&'a Tab> {
        self.tab_host.read(cx).tab_by_id(tab_id)
    }

    pub(in crate::workspace) fn active_tab<'a>(&self, cx: &'a App) -> Option<&'a Tab> {
        self.tab_host.read(cx).active_tab()
    }

    pub(in crate::workspace) fn active_content_tab_id(&self, cx: &App) -> Option<TabId> {
        let host = self.tab_host.read(cx);
        Some(host.focused_page_id(host.active_tab_id()?))
    }

    pub(in crate::workspace) fn active_content_tab<'a>(&self, cx: &'a App) -> Option<&'a Tab> {
        self.tab_host
            .read(cx)
            .tab_by_id(self.active_content_tab_id(cx)?)
    }

    pub(in crate::workspace) fn keyboard_content_tab<'a>(&self, cx: &'a App) -> Option<&'a Tab> {
        // Shared input drafts follow the focused native window, not the main tab bar.
        let host = self.tab_host.read(cx);
        if let Some(window) = cx.active_window()
            && let Some(tab) = host.tabs().iter().find(|tab| {
                host.detached_window_handle(tab.id)
                    .is_some_and(|handle| handle.window_id() == window.window_id())
            })
        {
            return host.tab_by_id(host.focused_page_id(host.container_tab_id(tab.id)));
        }
        self.active_content_tab(cx)
    }

    pub(in crate::workspace) fn active_pane_id(&self, cx: &App) -> Option<PaneId> {
        self.active_tab(cx).and_then(|tab| tab.active_pane_id)
    }

    pub(in crate::workspace) fn active_pane(&self, cx: &App) -> Option<gpui::Entity<TerminalPane>> {
        self.active_pane_id(cx)
            .and_then(|pane_id| self.tab_host.read(cx).panes().get(&pane_id).cloned())
    }

    pub(in crate::workspace) fn terminal_kind_for_pane(
        &self,
        pane_id: PaneId,
        cx: &App,
    ) -> Option<oxideterm_terminal::TerminalSessionKind> {
        self.tab_host
            .read(cx)
            .panes()
            .get(&pane_id)
            .map(|pane| pane.read(cx).session_kind())
    }

    pub(in crate::workspace) fn active_terminal_kind(
        &self,
        cx: &App,
    ) -> Option<oxideterm_terminal::TerminalSessionKind> {
        self.terminal_kind_for_pane(self.active_pane_id(cx)?, cx)
    }

    pub(in crate::workspace) fn ssh_target_label(
        &self,
        session: Option<TerminalSessionId>,
        cx: &App,
    ) -> Option<oxideterm_gpui_terminal_tools::targets::SshLabel<'_>> {
        let id = self
            .workspace_runtime
            .read(cx)
            .ssh_terminal_node_id(session?)?;
        let node = self.ssh_nodes.get(&id)?;
        Some(oxideterm_gpui_terminal_tools::targets::SshLabel {
            host: &node.endpoint.host,
            username: &node.endpoint.username,
            port: node.endpoint.port,
            title: &node.title,
        })
    }
    pub(in crate::workspace) fn terminal_pane_label(&self, pane_id: PaneId, cx: &App) -> String {
        if let Some(node) = self.ssh_target_label(self.session_id_for_pane(pane_id, cx), cx) {
            return node.label();
        }
        self.tab_host
            .read(cx)
            .panes()
            .get(&pane_id)
            .map(|pane| pane.read(cx).title().to_string())
            .unwrap_or_default()
    }

    /// Returns the concise tab-strip title for a terminal pane, matching normal
    /// terminal tab creation rather than the verbose split-pane endpoint label.
    pub(in crate::workspace) fn terminal_tab_title_for_pane(
        &self,
        pane_id: PaneId,
        cx: &App,
    ) -> String {
        if let Some(session_id) = self.session_id_for_pane(pane_id, cx) {
            if let Some(node) = self
                .workspace_runtime
                .read(cx)
                .ssh_terminal_node_id(session_id)
                .and_then(|id| self.ssh_nodes.get(&id))
                && !node.title.trim().is_empty()
            {
                return node.title.clone();
            }
            if let Some(title) = self
                .standalone_connections
                .connection_id_for_surface(
                    standalone_connections::StandaloneConnectionSurface::Terminal(session_id),
                )
                .as_deref()
                .and_then(|id| self.standalone_connections.record(id))
                .map(|record| record.title.as_str())
                .filter(|title| !title.trim().is_empty())
            {
                return title.to_string();
            }
            if let Some(title) = self
                .tab_host
                .read(cx)
                .local_sessions
                .get(&session_id)
                .map(|instance| instance.title.as_str())
                .filter(|title| !title.trim().is_empty())
            {
                return title.to_string();
            }
        }
        self.tab_host
            .read(cx)
            .panes()
            .get(&pane_id)
            .map(|pane| pane.read(cx).title().to_string())
            .unwrap_or_default()
    }

    pub(in crate::workspace) fn terminal_tab_kind_for_pane(
        &self,
        pane_id: PaneId,
        cx: &App,
    ) -> Option<TabKind> {
        use oxideterm_terminal::TerminalSessionKind;
        self.terminal_kind_for_pane(pane_id, cx)
            .map(|kind| match kind {
                TerminalSessionKind::SshPty => TabKind::SshTerminal,
                TerminalSessionKind::Mosh => TabKind::MoshTerminal,
                TerminalSessionKind::Et => TabKind::EtTerminal,
                _ => TabKind::LocalTerminal,
            })
    }

    /// Restores any merged `TabKind::Workspace` tab that has collapsed down to
    /// a single terminal leaf so its tab kind, icon, and title match the
    /// surviving terminal without remounting its stable `AppSurface` owner.
    pub(in crate::workspace) fn sync_collapsed_workspace_tabs(&mut self, cx: &mut App) {
        let collapsed = self
            .tabs(cx)
            .iter()
            .filter_map(|tab| match (&tab.kind, &tab.root_pane) {
                (TabKind::Workspace, Some(PaneNode::Leaf { pane_id, .. })) => {
                    Some((tab.id, *pane_id))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        for (tab_id, pane_id) in collapsed {
            let Some(kind) = self.terminal_tab_kind_for_pane(pane_id, cx) else {
                continue;
            };
            let title = self.terminal_tab_title_for_pane(pane_id, cx);
            self.tab_host.update(cx, |host, _| {
                host.restore_single_terminal_workspace_tab(tab_id, kind, title);
            });
        }
    }

    pub(in crate::workspace) fn terminal_tab_has_kind(
        &self,
        tab_id: TabId,
        kind: oxideterm_terminal::TerminalSessionKind,
        cx: &App,
    ) -> bool {
        let Some(root) = self
            .tab_by_id(tab_id, cx)
            .and_then(|tab| tab.root_pane.as_ref())
        else {
            return false;
        };
        let mut panes = Vec::new();
        root.collect_pane_ids(&mut panes);
        panes
            .into_iter()
            .any(|pane| self.terminal_kind_for_pane(pane, cx) == Some(kind))
    }

    pub(in crate::workspace) fn terminal_pane_for_window(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<PaneId> {
        let host = self.tab_host.read(cx);
        let tab_id = host
            .tabs()
            .iter()
            .find(|tab| {
                host.container_tab_id(tab.id) == tab.id
                    && host.detached_window_handle(tab.id).is_some_and(|handle| {
                        handle.window_id() == window.window_handle().window_id()
                    })
            })
            .map(|tab| tab.id)
            .or_else(|| {
                self.window_registry
                    .handle_for_role(window_registry::WindowRole::Main)
                    .filter(|handle| handle.window_id() == window.window_handle().window_id())
                    .and_then(|_| self.active_tab_id(cx))
            })?;
        host.tab_by_id(tab_id)?.active_pane_id
    }

    pub(in crate::workspace) fn focus_tab_terminal(
        &self,
        tab_id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let host = self.tab_host.read(cx);
        let Some(pane_id) = host.tab_by_id(tab_id).and_then(|tab| tab.active_pane_id) else {
            return;
        };
        let Some(pane) = host.panes().get(&pane_id).cloned() else {
            return;
        };
        let surface = self
            .ide_workspace
            .read(cx)
            .shell_surface_for_pane(pane_id)
            .map(|(_, surface)| surface);
        let Some(handle) = host.detached_window_handle(tab_id).or_else(|| {
            self.window_registry
                .handle_for_role(window_registry::WindowRole::Main)
        }) else {
            return;
        };
        if handle.window_id() == window.window_handle().window_id() {
            if let Some(surface) = surface {
                window.focus(&surface.read(cx).focus_handle(cx), cx);
            } else {
                pane.update(cx, |pane, cx| pane.focus(window, cx));
            }
        } else {
            let _ = handle.update(cx, |_, window, cx| {
                if let Some(surface) = surface {
                    window.focus(&surface.read(cx).focus_handle(cx), cx);
                } else {
                    pane.update(cx, |pane, cx| pane.focus(window, cx));
                }
            });
        }
    }

    pub(in crate::workspace) fn active_terminal_session_id(
        &self,
        cx: &App,
    ) -> Option<TerminalSessionId> {
        let tab = self.active_tab(cx)?;
        let pane_id = tab.active_pane_id?;
        tab.root_pane
            .as_ref()
            .and_then(|root| root.session_id_for_pane(pane_id))
    }
}
