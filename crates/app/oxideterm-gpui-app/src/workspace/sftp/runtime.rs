use super::*;
use oxideterm_environment::CurrentDirectoryScope;
use oxideterm_gpui_terminal::DirectorySyncStatus;

use oxideterm_gpui_sftp::{EmbeddedSftpSidebar, sftp_open_presentation};

use oxideterm_gpui_sftp::native::{BrowserEffect, BrowserPolicy, BrowserRoutes, SurfaceBinding};
impl BrowserPolicy for WorkspaceApp {
    fn channel_strategy(&self, id: &NodeId) -> oxideterm_connections::SshChannelStrategy {
        self.ssh_nodes
            .get(id)
            .map(|node| node.ssh_channel_strategy)
            .unwrap_or_default()
    }
    fn allows_sftp(&self, id: &NodeId) -> bool {
        self.node_allows_sftp(id)
    }
}
impl WorkspaceApp {
    pub(super) fn browser_routes(&self) -> BrowserRoutes<'_> {
        BrowserRoutes {
            ftp_sessions: &self.ftp_sessions,
            container_file_sessions: &self.container_file_sessions,
            standalone_sftp_sessions: &self.standalone_sftp_sessions,
            ssh_registry: &self.ssh_registry,
            node_router: &self.node_router,
            dedicated_sftp_connections: &self.dedicated_sftp_connections,
            ssh_consumer_prompt_handler: &self.ssh_consumer_prompt_handler,
            ssh_consumer_managed_key_resolver: &self.ssh_consumer_managed_key_resolver,
            policy: self,
        }
    }
    fn bind_sftp_surface_lease(&mut self, surface: SftpSurfaceId, node_id: &NodeId) {
        match self
            .browser_routes()
            .surface_binding(self.sftp_surface_leases.get(&surface), node_id)
        {
            SurfaceBinding::Keep => {}
            SurfaceBinding::Replace(lease) => {
                self.sftp_surface_leases.insert(surface, lease);
            }
            SurfaceBinding::Clear => {
                self.sftp_surface_leases.remove(&surface);
            }
        }
    }

    pub(in crate::workspace) fn rebind_sftp_surfaces_for_node(
        &mut self,
        node_id: &NodeId,
        cx: &mut Context<Self>,
    ) {
        if !self.node_allows_sftp(node_id) {
            return;
        }
        // Background pages continue owning the route while another tab is focused.
        let tabs: Vec<_> = self
            .sftp_tab_nodes
            .iter()
            .filter_map(|(tab, bound)| (bound == node_id).then_some(*tab))
            .collect();
        for tab in tabs {
            self.bind_sftp_surface_lease(SftpSurfaceId::Tab(tab), node_id);
        }
        let sidebar = self.sftp_view.read(cx);
        if sidebar.bound_to_sidebar(node_id) {
            self.bind_sftp_surface_lease(SftpSurfaceId::Sidebar, node_id);
        }
        // Reconnecting creates a fresh SSH transport; drop stale elevated sudo SFTP handles
        // without silently re-elevating.
        let remote_id = SftpRemoteId::Node(node_id.clone());
        let active_connection_id = self.node_router.connection_id_for_node(node_id);
        self.sftp_external_edits
            .invalidate_elevated_for_remote(&remote_id, active_connection_id.as_deref());
        let surfaces = std::iter::once(SftpSurfaceId::Sidebar)
            .chain(self.sftp_pages.keys().copied().map(SftpSurfaceId::Tab))
            .collect::<Vec<_>>();
        let mut dropped_users = Vec::new();
        for surface in surfaces {
            let _scope = self.enter_sftp_surface(surface);
            let users = self.sftp_view().update(cx, |sftp, cx| {
                sftp.invalidate_elevation_for_remote(
                    &remote_id,
                    active_connection_id.as_deref(),
                    cx,
                )
            });
            dropped_users.extend(users);
        }
        if let Some(user) = dropped_users.into_iter().next() {
            self.push_sftp_toast(
                self.i18n
                    .t("sftp.elevation.toast_disconnected")
                    .replace("{{user}}", &user),
                None,
                TerminalNoticeVariant::Warning,
                cx,
            );
        }
    }

    pub(in crate::workspace) fn park_sftp_for_node(
        &mut self,
        node_id: &NodeId,
        cx: &mut Context<Self>,
    ) {
        self.close_embedded_sftp_for_node(node_id, cx);
        self.sftp_surface_leases
            .retain(|_, lease| &lease.node_id != node_id);
        let tabs: Vec<_> = self
            .sftp_tab_nodes
            .iter()
            .filter_map(|(tab, bound)| (bound == node_id).then_some(*tab))
            .collect();
        // Keep tab identity and transfer leases; retire only browsing state and pending loads.
        let remote = SftpRemoteId::Node(node_id.clone());
        for tab in tabs {
            let surface = SftpSurfaceId::Tab(tab);
            let _scope = self.enter_sftp_surface(surface);
            self.sftp_view().update(cx, |sftp, cx| {
                sftp.deactivate_view(surface, &remote, cx);
            });
        }
    }

    pub(in crate::workspace::sftp) fn sftp_remote_backend(
        &self,
        remote_id: &SftpRemoteId,
    ) -> Option<SftpRemoteBackend> {
        self.browser_routes().sftp_remote_backend(remote_id)
    }
    pub(in crate::workspace::sftp) fn acquire_sftp_transfer_backend(
        &self,
        remote_id: &SftpRemoteId,
        transfer_id: &str,
    ) -> Option<(SftpRemoteBackend, Option<ConnectionConsumerLease>)> {
        self.browser_routes()
            .acquire_sftp_transfer_backend(remote_id, transfer_id)
    }
    pub(in crate::workspace::sftp) fn sftp_remote_id_for_tab(
        &self,
        tab_id: TabId,
    ) -> Option<SftpRemoteId> {
        self.browser_routes().sftp_remote_id_for_tab(
            tab_id,
            &self.sftp_tab_nodes,
            &self.standalone_sftp_tabs,
        )
    }
    pub(in crate::workspace::sftp) fn sftp_pair_primary_remote_id(
        &self,
        cx: &App,
    ) -> Option<SftpRemoteId> {
        self.sftp_view().read(cx).pair_primary_remote_id.clone()
    }

    pub(in crate::workspace::sftp) fn request_sftp_remote_load(&mut self, cx: &mut Context<Self>) {
        self.sftp_view().update(cx, |sftp, cx| {
            sftp.request_remote_load();
            cx.notify();
        });
        self.maybe_start_sftp_remote_load(cx);
    }

    pub(in crate::workspace) fn request_sftp_pair_primary_load(&mut self, cx: &mut Context<Self>) {
        self.sftp_workers(cx).load_primary(self.sftp_view(), cx);
    }
    /// Resolve the terminal pane that a terminal-directory action should target.
    ///
    /// This intentionally does not consult the cwd-awareness setting: reading the
    /// terminal cwd is gated by that setting, writing a `cd` command is not.
    pub(in crate::workspace::sftp) fn sftp_terminal_target_pane(&self, cx: &App) -> Option<PaneId> {
        let remote = self.sftp_view().read(cx).current_remote_id.as_ref()?;
        let SftpRemoteId::Node(node) = remote else {
            return None;
        };
        // A detached browser must not mistake the main window's selected tab for its focus.
        let active = match self.sftp_surface_id() {
            SftpSurfaceId::Sidebar => self.active_terminal_cwd_scope_and_pane(cx),
            SftpSurfaceId::Tab(_) => None,
        };
        let pane_id = sftp_terminal_directory_pane(
            remote,
            active,
            &self.terminal.read(cx).last_ssh_terminal_panes,
        )?;
        let session = self.session_id_for_pane(pane_id, cx)?;
        // Recheck the live registration: a closed or replaced pane cannot select another server.
        if self
            .workspace_runtime
            .read(cx)
            .ssh_terminal_node_id(session)
            .as_ref()
            != Some(node)
        {
            return None;
        }
        Some(pane_id)
    }

    pub(in crate::workspace::sftp) fn sftp_terminal_directory(&self, cx: &App) -> Option<String> {
        if !self.terminal_current_directory_awareness_enabled() {
            return None;
        }
        let pane_id = self.sftp_terminal_target_pane(cx)?;
        let SftpRemoteId::Node(node) = self.sftp_view().read(cx).current_remote_id.clone()? else {
            return None;
        };
        self.terminal_cwd_snapshot_for_pane(CurrentDirectoryScope::ssh_node(node.0), pane_id, cx)
            .map(|snapshot| snapshot.path().to_string())
    }

    /// Send the visible SFTP directory to the matching SSH terminal as a visible `cd`.
    pub(in crate::workspace::sftp) fn sync_sftp_directory_to_terminal(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if path.is_empty() {
            return;
        }
        let Some(pane_id) = self.sftp_terminal_target_pane(cx) else {
            return;
        };
        let Some(command) = oxideterm_environment::current_directory_cd_command(&path) else {
            return;
        };
        let Some(pane) = self.tab_host.read(cx).panes().get(&pane_id).cloned() else {
            return;
        };
        match pane.read(cx).directory_sync_status() {
            DirectorySyncStatus::Ready => {}
            DirectorySyncStatus::Busy => {
                self.push_sftp_toast(
                    self.i18n.t("sftp.toast.sync_terminal_busy"),
                    None,
                    TerminalNoticeVariant::Error,
                    cx,
                );
                return;
            }
            DirectorySyncStatus::PromptUnknown => {
                self.push_sftp_toast(
                    self.i18n.t("sftp.toast.sync_prompt_unknown"),
                    None,
                    TerminalNoticeVariant::Warning,
                    cx,
                );
                return;
            }
        }
        // The SFTP path bar may still look focused after the terminal takes over.
        self.sftp_view().update(cx, |sftp, cx| {
            sftp.clear_input_focus(cx);
            sftp.dismiss_context_menu(cx);
        });
        let sent = pane.update(cx, |pane, cx| {
            if !pane.send_command_line(&command, cx) {
                return false;
            }
            // The command mark remains authoritative for success/rollback.
            pane.set_pending_current_working_directory_from_terminal_action(
                path.clone(),
                command.clone(),
                cx,
            );
            true
        });
        if !sent {
            self.push_sftp_toast(
                self.i18n.t("sftp.toast.sync_terminal_failed"),
                None,
                TerminalNoticeVariant::Error,
                cx,
            );
            return;
        }
        let tab_id = self
            .tabs(cx)
            .iter()
            .find(|tab| {
                tab.root_pane
                    .as_ref()
                    .is_some_and(|root| root.contains_pane(pane_id))
            })
            .map(|tab| tab.id);
        let Some(tab_id) = tab_id else {
            return;
        };
        self.tab_host
            .update(cx, |host, _| host.set_active_pane(Some(tab_id), pane_id));
        if !self.tab_host.read(cx).is_outside_main_window(tab_id) {
            self.set_main_window_active_tab(Some(tab_id), cx);
            self.focus_active_pane(window, cx);
        }
        cx.notify();
    }

    pub(in crate::workspace) fn maybe_auto_follow_sftp_terminal_directory(
        &mut self,
        triggering_pane: Option<PaneId>,
        cx: &mut Context<Self>,
    ) {
        let enabled = self
            .settings_store
            .settings()
            .sftp
            .follow_terminal_directory;
        if !enabled || !self.embedded_sftp_sidebar_is_visible(cx) {
            return;
        }
        let _scope = self.enter_sftp_surface(SftpSurfaceId::Sidebar);
        let Some(node) = self.embedded_sftp.bound_node() else {
            return;
        };

        if let Some(path) = self.sftp_view().read(cx).follow_directory(
            enabled,
            node,
            self.embedded_sftp_target(cx).as_ref(),
            triggering_pane,
            || self.sftp_terminal_target_pane(cx),
            |pane_id| {
                let pane = self.tab_host.read(cx).panes().get(&pane_id)?.read(cx);
                let directory = pane
                    .confirmed_working_directory()
                    .filter(|_| self.terminal_current_directory_awareness_enabled());
                // Only explicit opt-in warrants a hint, never a background
                // directory event, a pending command or a focus transition.
                if triggering_pane.is_none()
                    && directory.is_none()
                    && !pane.current_working_directory_is_pending()
                {
                    self.push_sftp_toast(
                        self.i18n.t("sftp.toolbar.follow_terminal_directory_hint"),
                        None,
                        TerminalNoticeVariant::Default,
                        cx,
                    );
                }
                directory
            },
        ) {
            self.set_sftp_path(SftpPane::Remote, path, cx);
        }
    }
    pub(in crate::workspace::sftp) fn reveal_sftp_terminal_directory(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self.sftp_terminal_directory(cx) else {
            return;
        };
        self.sftp_view().update(cx, |sftp, cx| {
            sftp.clear_input_focus(cx);
            sftp.dismiss_context_menu(cx);
            sftp.active_pane = SftpPane::Remote;
        });
        self.ime_marked_text = None;
        self.clear_ime_selection();
        self.set_sftp_path(SftpPane::Remote, path, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn open_sftp_tab(
        &mut self,
        node_id: NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let remote_path = self
            .active_ssh_terminal_cwd_path_for_node(&node_id, cx)
            .or_else(|| self.ssh_node_default_project_directory(&node_id));
        self.open_sftp_with_preference(node_id, remote_path, window, cx);
    }

    fn open_sftp_with_preference(
        &mut self,
        node_id: NodeId,
        remote_path: Option<String>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.node_allows_sftp(&node_id) {
            return;
        }
        match self.sftp_presentation_for_node(
            &node_id,
            self.settings_store.settings().sftp.presentation,
            cx,
        ) {
            oxideterm_settings::SftpPresentationPreference::Ask => {
                self.sftp_presentation_request = Some(SftpPresentationRequest {
                    sidebar_generation: self.rails.left.overlay_generation(),
                    node_id,
                    remote_path,
                });
                self.prepare_modal_interaction_boundary(cx);
                cx.notify();
            }
            oxideterm_settings::SftpPresentationPreference::Tab => {
                self.open_sftp_tab_surface(node_id, remote_path, cx);
                self.dismiss_sidebar_overlay(cx);
            }
            oxideterm_settings::SftpPresentationPreference::Sidebar => {
                self.open_sftp_sidebar_surface(node_id, remote_path, cx);
            }
        }
    }

    pub(in crate::workspace) fn sftp_presentation_for_node(
        &self,
        node_id: &NodeId,
        preferred: oxideterm_settings::SftpPresentationPreference,
        cx: &App,
    ) -> oxideterm_settings::SftpPresentationPreference {
        sftp_open_presentation(
            preferred,
            self.sftp_tab_nodes
                .values()
                .any(|existing| existing == node_id),
            self.active_tab(cx)
                .is_some_and(|tab| tab.kind == TabKind::Sftp),
        )
    }

    pub(in crate::workspace) fn open_sftp_tab_surface(
        &mut self,
        node_id: NodeId,
        initial_remote_path: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if !self.node_allows_sftp(&node_id) {
            return;
        }
        let node_title = self
            .ssh_nodes
            .get(&node_id)
            .map(|node| node.title.clone())
            .unwrap_or_else(|| node_id.0.clone());
        let title = node_title;
        let tab_id = if let Some((tab_id, _)) = self
            .sftp_tab_nodes
            .iter()
            .find(|(_, existing_node_id)| *existing_node_id == &node_id)
        {
            *tab_id
        } else {
            let tab_id = self.create_sftp_browser_tab(title, cx);
            self.sftp_tab_nodes.insert(tab_id, node_id.clone());
            tab_id
        };

        if self.focus_detached_tab_window(tab_id, cx) {
            return;
        }
        let _scope = self.enter_sftp_surface(SftpSurfaceId::Tab(tab_id));
        self.sftp_focused_surface = SftpSurfaceId::Tab(tab_id);
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Terminal;
        self.active_ssh_node_id = Some(node_id.clone());
        let same = {
            let state = self.sftp_view().read(cx);
            state.current_surface_id == Some(SftpSurfaceId::Tab(tab_id))
                && state.current_remote_id.as_ref() == Some(&SftpRemoteId::Node(node_id.clone()))
                && state.init_error.is_none()
                && initial_remote_path
                    .as_deref()
                    .is_none_or(|p| p.trim().is_empty() || p == state.remote_path)
        };
        if same {
            self.maybe_start_sftp_remote_load(cx);
            cx.notify();
            return;
        }
        self.activate_sftp_view_for_node(tab_id, &node_id, cx);
        if let Some(path) = initial_remote_path.filter(|path| !path.trim().is_empty()) {
            // SFTP keeps its own remembered path, but an explicit open from an
            // active SSH terminal can use that pane cwd as the initial folder.
            self.set_sftp_path(SftpPane::Remote, path, cx);
        }
        // Opening the SFTP surface mirrors Tauri's createTab path: it does
        // not start SSH. The SFTP worker consumes an already-connected node
        // and reports the router's not-connected error when the node is down.
        self.request_sftp_remote_load(cx);
        cx.notify();
    }

    /// Opens the dedicated independent-SFTP surface without consulting sidebar preferences.
    pub(in crate::workspace) fn open_standalone_sftp_tab_surface(
        &mut self,
        endpoint_id: String,
        endpoint_title: String,
        initial_remote_path: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let binding = StandaloneSftpTabBinding {
            primary_endpoint_id: endpoint_id,
            secondary_endpoint_id: None,
            secondary_initial_remote_path: None,
        };
        self.open_endpoint_browser(binding, endpoint_title, initial_remote_path, cx);
    }
    /// Opens one tab that owns two independent standalone SFTP endpoint consumers.
    pub(in crate::workspace) fn open_standalone_sftp_pair_tab_surface(
        &mut self,
        primary_endpoint_id: String,
        secondary_endpoint_id: String,
        endpoint_title: String,
        primary_initial_remote_path: Option<String>,
        secondary_initial_remote_path: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let binding = StandaloneSftpTabBinding {
            primary_endpoint_id,
            secondary_endpoint_id: Some(secondary_endpoint_id),
            secondary_initial_remote_path,
        };
        self.open_endpoint_browser(binding, endpoint_title, primary_initial_remote_path, cx);
    }

    fn open_endpoint_browser(
        &mut self,
        binding: StandaloneSftpTabBinding,
        title: String,
        primary_path: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let tab_id = binding
            .existing_tab(&self.standalone_sftp_tabs)
            .unwrap_or_else(|| {
                let tab_id = self.create_sftp_browser_tab(title, cx);
                self.standalone_sftp_tabs.insert(tab_id, binding.clone());
                tab_id
            });
        if self.focus_detached_tab_window(tab_id, cx) {
            return;
        }
        let surface = SftpSurfaceId::Tab(tab_id);
        let _scope = self.enter_sftp_surface(surface);
        self.sftp_focused_surface = surface;
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Terminal;
        self.active_ssh_node_id = None;
        let already_open = {
            let state = self.sftp_view().read(cx);
            state.current_surface_id == Some(surface)
                && state.current_remote_id.is_some()
                && state.init_error.is_none()
                && state.pair_primary_remote_id.is_some() == binding.secondary_endpoint_id.is_some()
        };
        if already_open {
            self.maybe_start_sftp_remote_load(cx);
            cx.notify();
            return;
        }
        let pair = binding.secondary_endpoint_id.is_some();
        if let Some(path) = self.browser_routes().activate_standalone(
            self.sftp_view(),
            tab_id,
            binding,
            primary_path,
            cx,
        ) {
            self.set_sftp_path(SftpPane::Remote, path, cx);
        }
        if pair {
            self.request_sftp_pair_primary_load(cx);
        }
        self.request_sftp_remote_load(cx);
        cx.notify();
    }

    fn create_sftp_browser_tab(&mut self, title: String, cx: &mut Context<Self>) -> TabId {
        let tab_id = self.alloc_tab_id(cx);
        self.insert_tab(
            Tab {
                id: tab_id,
                kind: TabKind::Sftp,
                title,
                title_source: TabTitleSource::Static,
                root_pane: None,
                active_pane_id: None,
            },
            cx,
        );
        tab_id
    }
    pub(in crate::workspace) fn open_sftp_tab_at_remote_path(
        &mut self,
        node_id: NodeId,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let remote_path = (!path.trim().is_empty()).then_some(path);
        self.open_sftp_with_preference(node_id, remote_path, window, cx);
    }

    pub(in crate::workspace) fn choose_sftp_presentation(
        &mut self,
        preference: oxideterm_settings::SftpPresentationPreference,
        cx: &mut Context<Self>,
    ) {
        let Some(request) = self.sftp_presentation_request.take() else {
            return;
        };
        self.edit_settings(|settings| settings.sftp.presentation = preference, cx);
        match self.sftp_presentation_for_node(&request.node_id, preference, cx) {
            oxideterm_settings::SftpPresentationPreference::Ask => {}
            oxideterm_settings::SftpPresentationPreference::Tab => {
                self.open_sftp_tab_surface(request.node_id, request.remote_path, cx);
                if request.sidebar_generation.is_some()
                    && self.rails.left.overlay_generation() == request.sidebar_generation
                {
                    self.dismiss_sidebar_overlay(cx);
                }
            }
            oxideterm_settings::SftpPresentationPreference::Sidebar => {
                if request.sidebar_generation.is_none()
                    || self.rails.left.overlay_generation() == request.sidebar_generation
                {
                    self.open_sftp_sidebar_surface(request.node_id, request.remote_path, cx);
                }
            }
        }
    }

    pub(in crate::workspace) fn open_sftp_sidebar_surface(
        &mut self,
        node_id: NodeId,
        remote_path: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if !self.node_allows_sftp(&node_id) {
            return;
        }
        self.workspace_runtime.update(cx, |runtime, _| {
            runtime.retain_node_attempt_for_workspace(&node_id)
        });
        let _scope = self.enter_sftp_surface(SftpSurfaceId::Sidebar);
        // An explicit request for another server stays visible until the user enables following.
        self.embedded_sftp = if self.active_ssh_terminal_node_id(cx).as_ref() == Some(&node_id) {
            EmbeddedSftpSidebar::FollowFocus(Some(node_id.clone()))
        } else {
            EmbeddedSftpSidebar::Pinned(node_id.clone())
        };
        self.bind_sftp_surface_lease(SftpSurfaceId::Sidebar, &node_id);
        self.active_ssh_node_id = Some(node_id.clone());
        self.expanded_ssh_nodes.insert(node_id.clone());
        self.sftp_view().update(cx, |sftp, cx| {
            sftp.activate_view(SftpSurfaceId::Sidebar, SftpRemoteId::Node(node_id));
            cx.notify();
        });
        if let Some(path) = remote_path.filter(|path| !path.trim().is_empty()) {
            self.set_sftp_path(SftpPane::Remote, path, cx);
        }
        // Showing a navigator that hosts the embedded SFTP surface is the
        // visibility boundary that starts the pending node-backed directory
        // request exactly once. Keep the Session Manager panel when it is the
        // visible one instead of jumping to Active Sessions.
        if self.sidebar_hosts_embedded_sftp() {
            if self.rails.left.collapsed() {
                self.set_sidebar_collapsed_with_motion(false, cx);
                self.persist_sidebar_settings(cx);
            }
            self.activate_embedded_sftp_sidebar_if_visible(cx);
        } else {
            self.set_sidebar_section(SidebarSection::Sessions, cx);
        }
        // The sidebar is a consumer of the node-owned SFTP channel. Hiding it
        // never releases or disconnects the physical SSH node.
        cx.notify();
    }

    pub(in crate::workspace) fn close_embedded_sftp(&mut self, cx: &mut Context<Self>) {
        let previous = std::mem::take(&mut self.embedded_sftp);
        if previous.is_open() {
            self.retire_embedded_sftp(previous.bound_node(), cx);
        }
    }

    pub(in crate::workspace) fn close_embedded_sftp_for_node(
        &mut self,
        node_id: &NodeId,
        cx: &mut Context<Self>,
    ) {
        let other_terminals = self
            .workspace_runtime
            .read(cx)
            .has_ssh_terminal_outside_node(node_id);
        if self.embedded_sftp.release_node(node_id, other_terminals) {
            self.retire_embedded_sftp(Some(node_id), cx);
        }
    }

    fn retire_embedded_sftp(&mut self, node_id: Option<&NodeId>, cx: &mut Context<Self>) {
        let _scope = self.enter_sftp_surface(SftpSurfaceId::Sidebar);
        self.sftp_surface_leases.remove(&SftpSurfaceId::Sidebar);
        self.embedded_sftp_sidebar_resizing = false;
        if self
            .sftp_presentation_request
            .as_ref()
            .is_some_and(|request| Some(&request.node_id) == node_id)
        {
            self.sftp_presentation_request = None;
        }
        if self
            .sftp_view()
            .update(cx, |sftp, cx| sftp.retire_sidebar(None, cx))
        {
            self.ime_marked_text = None;
        }
        // Removing the embedded view releases only its presentation identity.
        // NodeRouter and any transfers, forwards, or sibling terminals retain
        // their independent ownership until their own lifecycle ends.
        cx.notify();
    }

    pub(in crate::workspace) fn embedded_sftp_target(&self, cx: &App) -> Option<NodeId> {
        self.embedded_sftp
            .target(|| self.active_ssh_terminal_node_id(cx))
            .filter(|node| self.node_allows_sftp(node))
    }

    pub(in crate::workspace) fn embedded_sftp_sidebar_dialog_view<'a>(
        &self,
        cx: &'a App,
    ) -> Option<&'a SftpWorkspaceEntity> {
        let sftp = self.sftp_view.read(cx);
        (self.embedded_sftp_sidebar_is_visible(cx) && sftp.dialog_is_open()).then_some(sftp)
    }

    pub(in crate::workspace) fn embedded_sftp_sidebar_is_visible(&self, cx: &App) -> bool {
        let sftp = self.sftp_view.read(cx);
        !self.rails.left.collapsed()
            && self.sidebar_hosts_embedded_sftp()
            && self.embedded_sftp.bound_node().is_some()
            && sftp.current_surface_id == Some(SftpSurfaceId::Sidebar)
            && self
                .active_content_tab(cx)
                .is_none_or(|tab| tab.kind != TabKind::Sftp)
    }

    pub(in crate::workspace) fn sync_sftp_sidebar_on_pane_selection(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let pane = self.active_pane_id(cx);
        let changed = self.terminal.read(cx).sftp_focus_pane != pane;
        self.activate_embedded_sftp_sidebar_if_visible(cx);
        if changed && let Some(pane) = pane {
            self.maybe_auto_follow_sftp_terminal_directory(Some(pane), cx);
        }
    }

    pub(in crate::workspace) fn activate_embedded_sftp_sidebar_if_visible(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        // Opening or pinning the sidebar establishes a baseline without following a directory.
        let pane = self.active_pane_id(cx);
        if self.terminal.read(cx).sftp_focus_pane != pane {
            self.terminal
                .update(cx, |state, _| state.sftp_focus_pane = pane);
        }
        let _scope = self.enter_sftp_surface(SftpSurfaceId::Sidebar);
        if self.rails.left.collapsed()
            || !self.sidebar_hosts_embedded_sftp()
            || self
                .active_tab(cx)
                .is_some_and(|tab| tab.kind == TabKind::Sftp)
        {
            return;
        }
        let target = self.embedded_sftp_target(cx);
        self.embedded_sftp.follow(target.as_ref());

        if self
            .sftp_view()
            .update(cx, |sftp, cx| sftp.retire_sidebar(target.as_ref(), cx))
        {
            self.ime_marked_text = None;
        }
        let Some(node_id) = target else {
            self.sftp_surface_leases.remove(&SftpSurfaceId::Sidebar);
            return;
        };
        self.bind_sftp_surface_lease(SftpSurfaceId::Sidebar, &node_id);
        self.sftp_view()
            .update(cx, |sftp, cx| sftp.resume_sidebar(node_id, cx));
        // Hidden views may already be active while retaining a queued load;
        // every visibility transition must wake that pending request.
        self.maybe_start_sftp_remote_load(cx);
    }

    pub(in crate::workspace) fn activate_sftp_view_for_node(
        &mut self,
        tab_id: TabId,
        node_id: &NodeId,
        cx: &mut Context<Self>,
    ) {
        if !self.node_allows_sftp(node_id) {
            return;
        }
        self.workspace_runtime.update(cx, |runtime, _| {
            runtime.retain_node_attempt_for_workspace(node_id)
        });
        self.bind_sftp_surface_lease(SftpSurfaceId::Tab(tab_id), node_id);
        self.ensure_sftp_page(tab_id, cx);
        let _scope = self.enter_sftp_surface(SftpSurfaceId::Tab(tab_id));
        self.sftp_view().update(cx, |sftp, cx| {
            sftp.activate_view(
                SftpSurfaceId::Tab(tab_id),
                SftpRemoteId::Node(node_id.clone()),
            );
            cx.notify();
        });
        self.maybe_start_sftp_remote_load(cx);
    }

    pub(in crate::workspace) fn maybe_start_sftp_remote_load(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        self.sftp_workers(cx).start_pending(
            self.sftp_view(),
            |surface, id, cx| self.sftp_surface_is_visible(surface, id, cx),
            cx,
        )
    }
    pub(in crate::workspace) fn handle_sftp_worker_effects(
        &mut self,
        effect_batch: &SftpWorkspaceEffects,
        cx: &mut Context<Self>,
    ) {
        let delivery = effect_batch.delivery();
        for effect in effect_batch.take() {
            let action = self
                .sftp_workers(cx)
                .dispatch_browser(effect, delivery, |surface, id| {
                    self.sftp_surface_is_visible(surface, id, cx)
                });
            match action {
                Some(BrowserEffect::Bind(node, session, cwd)) => {
                    if let Ok(event) = self
                        .node_router
                        .bind_sftp_session(&node, session, Some(cwd))
                    {
                        self.emit_node_event(event);
                    }
                }
                Some(BrowserEffect::Toast(title, description, variant)) => {
                    self.push_sftp_toast(title, description, variant, cx)
                }
                Some(BrowserEffect::Reconnect(id, transfer, id_no, success)) => self
                    .on_sftp_transfer_finished_for_reconnect(
                        &id,
                        &transfer,
                        Some(id_no),
                        success,
                        cx,
                    ),
                Some(BrowserEffect::Notice(notice)) => self.push_workspace_notice(notice, cx),
                Some(BrowserEffect::ReloadPair) => self.request_sftp_pair_primary_load(cx),
                None => {}
            }
        }
    }

    pub(in crate::workspace) fn request_visible_sftp_remote_load(
        &self,
        surface_id: SftpSurfaceId,
        remote_id: SftpRemoteId,
        delivery: delivery::ActiveDeliverySender<SftpWorkerResult>,
        cx: &App,
    ) {
        if self.sftp_surface_is_visible(surface_id, &remote_id, cx) {
            let _ = delivery.send(SftpWorkerResult::StartRemoteLoad {
                surface_id,
                remote_id,
            });
        }
    }

    fn sftp_surface_is_visible(
        &self,
        surface_id: SftpSurfaceId,
        remote_id: &SftpRemoteId,
        cx: &App,
    ) -> bool {
        match surface_id {
            SftpSurfaceId::Tab(tab_id) => {
                self.tab_host.read(cx).surface_is_visible(tab_id)
                    && self
                        .tabs(cx)
                        .iter()
                        .any(|tab| tab.id == tab_id && tab.kind == TabKind::Sftp)
                    && self.sftp_remote_id_for_tab(tab_id).as_ref() == Some(remote_id)
            }
            SftpSurfaceId::Sidebar => {
                let Some(node_id) = remote_id.node_id() else {
                    return false;
                };
                !self.rails.left.collapsed()
                    && self.sidebar_hosts_embedded_sftp()
                    && !self
                        .active_tab(cx)
                        .is_some_and(|tab| tab.kind == TabKind::Sftp)
                    && self.embedded_sftp_target(cx).as_ref() == Some(node_id)
            }
        }
    }

    pub(in crate::workspace) fn visible_sftp_remote_id(&self, cx: &App) -> Option<SftpRemoteId> {
        let sftp = self.sftp_view().read(cx);
        let surface_id = sftp.current_surface_id?;
        let remote_id = sftp.current_remote_id.clone()?;
        self.sftp_surface_is_visible(surface_id, &remote_id, cx)
            .then_some(remote_id)
    }

    pub(in crate::workspace::sftp) fn visible_sftp_node_id(&self, cx: &App) -> Option<NodeId> {
        self.visible_sftp_remote_id(cx)?.node_id().cloned()
    }

    pub(in crate::workspace) fn apply_sftp_ready_event(
        &mut self,
        node_id: &NodeId,
        ready: bool,
        cwd: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let surfaces = std::iter::once(SftpSurfaceId::Sidebar)
            .chain(self.sftp_pages.keys().copied().map(SftpSurfaceId::Tab))
            .collect::<Vec<_>>();
        for surface in surfaces {
            let _scope = self.enter_sftp_surface(surface);
            self.sftp_view().update(cx, |sftp, cx| {
                sftp.update_ready_for(node_id, ready, &cwd, cx)
            });
        }
    }
}
