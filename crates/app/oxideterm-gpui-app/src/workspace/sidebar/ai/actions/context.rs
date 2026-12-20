use oxideterm_gpui_ai::conversation::{
    context::{AiIdeContext, build_ide_code_context},
    runtime::{PaneContext, ambient_budget},
};

impl WorkspaceApp {
    fn ai_panes<'a>(&self, cx: &'a App) -> PaneContext<'a> {
        PaneContext {
            tabs: self.tabs(cx),
            active: self.active_tab(cx),
            panes: self.tab_host.read(cx).panes(),
        }
    }

    pub(in crate::workspace) fn resolve_ai_sidebar_context_block(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let ide = self.ai_active_ide_context(cx)?;
        build_ide_code_context(
            ide.active_file.as_deref(),
            ide.active_language.as_deref(),
            ide.code_snippet.as_deref(),
            ide.snippet_start_line,
        )
    }

    pub(in crate::workspace) fn resolve_ai_sidebar_system_prompt_segment(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let host = self.tab_host.read(cx);
        Some(
            self.ai_panes(cx).environment_prompt(
                self.active_content_tab(cx).map(|tab| &tab.kind),
                self.active_pane_id(cx),
                || {
                    self.ai_active_ssh_session(cx)
                        .and_then(|(_, node_id)| self.ssh_nodes.get(&node_id))
                        .map(|node| {
                            (
                                node.endpoint.username.as_str(),
                                node.endpoint.host.as_str(),
                                node.endpoint.port,
                            )
                        })
                },
                |id| host.container_tab_id(id) == id,
                self.ai_active_ide_context(cx).map(|ide| AiIdeContext {
                    project_root: ide.project_root,
                    project_name: ide.project_name,
                    git_branch: ide.git_branch,
                    active_file: ide.active_file,
                    active_language: ide.active_language,
                    is_dirty: ide.is_dirty,
                    open_tab_count: ide.open_tab_count,
                    open_tab_paths: ide.open_tab_paths,
                }),
                self.ai_active_sftp_context(cx)
                    .map(|(_, path, files)| (path, files)),
                cx,
            ),
        )
    }

    pub(in crate::workspace) fn session_id_for_pane(
        &self,
        pane_id: PaneId,
        cx: &App,
    ) -> Option<TerminalSessionId> {
        self.tabs(cx)
            .iter()
            .find_map(|tab| tab.root_pane.as_ref()?.session_id_for_pane(pane_id))
    }

    pub(in crate::workspace) fn ai_active_terminal_session_id(
        &self,
        cx: &App,
    ) -> Option<TerminalSessionId> {
        let tab = self.active_tab(cx)?;
        let pane_id = tab.active_pane_id?;
        tab.root_pane.as_ref()?.session_id_for_pane(pane_id)
    }

    pub(in crate::workspace) fn ai_active_ssh_session(
        &self,
        cx: &App,
    ) -> Option<(TerminalSessionId, NodeId)> {
        let session_id = self.ai_active_terminal_session_id(cx)?;
        let node_id = self
            .workspace_runtime
            .read(cx)
            .ssh_terminal_node_id(session_id)?;
        Some((session_id, node_id))
    }

    pub(in crate::workspace) fn ai_active_ide_context(
        &self,
        cx: &App,
    ) -> Option<oxideterm_gpui_ide::IdeAiContextSnapshot> {
        let active_ide_tab = self
            .active_content_tab(cx)
            .and_then(|tab| (tab.kind == TabKind::Ide).then_some(tab.id));
        self.ide_workspace.read(cx).ai_context_snapshot(
            active_ide_tab,
            |node| self.node_allows_ide(node),
            cx,
        )
    }

    pub(in crate::workspace) fn ai_active_sftp_context(
        &self,
        cx: &App,
    ) -> Option<(NodeId, String, Vec<String>)> {
        let tab_id = self.active_content_tab_id(cx)?;
        let node_id = self.sftp_tab_nodes.get(&tab_id)?.clone();
        if !self.node_allows_sftp(&node_id) {
            return None;
        }
        let _scope = self.enter_sftp_surface(crate::workspace::sftp::SftpSurfaceId::Tab(tab_id));
        let sftp = self.sftp_view().read(cx);
        let remote_path = sftp.current_remote_path().trim().to_string();
        if remote_path.is_empty() {
            return None;
        }
        Some((node_id, remote_path, sftp.selected_remote_files()))
    }

    pub(in crate::workspace) fn ai_active_terminal_context_available(&self, cx: &App) -> bool {
        self.ai_panes(cx).available()
    }
    pub(in crate::workspace) fn ai_active_tab_has_split_panes(&self, cx: &App) -> bool {
        self.ai_panes(cx).split()
    }
    pub(in crate::workspace) fn ai_has_ide_context(&self, cx: &App) -> bool {
        self.ai_active_ide_context(cx).is_some()
    }

    pub(in crate::workspace) fn ai_has_sftp_context(&self, cx: &App) -> bool {
        self.ai_active_sftp_context(cx).is_some()
    }

    pub(in crate::workspace) fn ai_ambient_context_budget(&self) -> usize {
        ambient_budget(&self.settings_store.settings().ai)
    }
}
