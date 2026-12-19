use super::*;
use oxideterm_gpui_host_tools::rail::{TOOLS, overflow_tools, view::ToolRail};

fn context_host_tools_in_focus(
    active_surface: ActiveSurface,
    active_tab_kind: Option<&TabKind>,
    host_tools_sidebar_open: bool,
    tools_menu_open: bool,
) -> bool {
    if host_tools_sidebar_open || tools_menu_open {
        return true;
    }
    if active_surface != ActiveSurface::Terminal {
        return false;
    }
    matches!(
        active_tab_kind,
        Some(
            TabKind::Workspace
                | TabKind::LocalTerminal
                | TabKind::SshTerminal
                | TabKind::MoshTerminal
                | TabKind::EtTerminal
                | TabKind::Sftp
                | TabKind::Ide
                | TabKind::Forwards
                | TabKind::Runtime
                | TabKind::ConnectionPool
                | TabKind::Topology
        )
    )
}

impl WorkspaceApp {
    fn tool_rail(&self, window: &Window) -> ToolRail<'_> {
        ToolRail {
            tokens: &self.tokens,
            header_height: self.window_titlebar_height(window) + self.tokens.metrics.tabbar_height,
            inset: PRIMARY_SIDEBAR_CONTENT_TOP_INSET,
            lock_visible: self.settings_store.settings().sidebar_ui.show_app_lock_icon,
        }
    }
    fn context_tool_count(&self, window: &Window) -> usize {
        self.tool_rail(window).visible_count(window)
    }
    fn context_tool_active(&self, tool: ContextSidebarTool, cx: &App) -> bool {
        self.context_sidebar_visible()
            && self.rails.context_panel == ContextSidebarPanel::HostTools
            && self.host_tools.read(cx).active_tool() == tool
    }

    fn activate_context_tool(&mut self, tool: ContextSidebarTool, cx: &mut Context<Self>) {
        self.context_tools_menu = None;
        self.clear_all_workspace_tooltips(cx);
        if self.context_tool_active(tool, cx) {
            self.collapse_context_sidebar(cx);
            return;
        }
        // Mount the panel before selecting the tool: the first page snapshot is
        // requested by selection and that request is gated on the sidebar being
        // visible, so selecting first would leave the panel loading forever.
        if !self.context_sidebar_visible()
            || self.rails.context_panel != ContextSidebarPanel::HostTools
        {
            self.open_context_sidebar_panel(ContextSidebarPanel::HostTools, cx);
        }
        self.host_tools.update(cx, |host_tools, cx| {
            host_tools.select_sidebar_tool(tool, cx)
        });
        cx.notify();
    }

    fn has_live_ssh_connections(&self) -> bool {
        self.ssh_registry
            .list()
            .into_iter()
            .any(|info| !matches!(info.state, ConnectionState::Disconnected))
    }

    fn context_host_tools_dimmed(&self, cx: &App) -> bool {
        let host_tools_sidebar_open = self.context_sidebar_visible()
            && self.rails.context_panel == ContextSidebarPanel::HostTools;
        let active_tab_kind = self.active_content_tab(cx).map(|tab| &tab.kind);
        !context_host_tools_in_focus(
            self.active_surface,
            active_tab_kind,
            host_tools_sidebar_open,
            self.context_tools_menu.is_some(),
        )
    }

    fn context_tool_tooltip(&self, label_key: &str, local_only: bool) -> String {
        let tool = self.i18n.t(label_key);
        if !local_only {
            return tool;
        }
        let target = self.i18n.t("sidebar.host_connection.local_machine");
        self.i18n.t_with(
            "sidebar.tooltips.host_tool_local_target",
            &[("tool", tool.as_str()), ("target", target.as_str())],
        )
    }

    pub(in crate::workspace) fn render_context_tool_buttons(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = self.context_tool_count(window);
        let dimmed = self.context_host_tools_dimmed(cx);
        let local_only = !self.has_live_ssh_connections();
        let assistant =
            self.render_activity_icon(SidebarSection::Assistant, LucideIcon::Sparkles, cx);
        self.tool_rail(window).column(
            window,
            assistant,
            true,
            || {
                oxideterm_gpui_shell::activity::separator(
                    &self.tokens,
                    self.workspace_chrome_divider(),
                )
            },
            |tool| {
                let active = tool.map_or_else(
                    || {
                        self.context_tools_menu.is_some()
                            || TOOLS[count..]
                                .iter()
                                .any(|t| self.context_tool_active(*t, cx))
                    },
                    |t| self.context_tool_active(t, cx),
                );
                let (icon, tooltip, id) = match tool {
                    Some(tool) => (
                        tool.icon(),
                        self.context_tool_tooltip(tool.label_key(), local_only),
                        "context-tool",
                    ),
                    None => (
                        LucideIcon::MoreVertical,
                        self.i18n.t("sidebar.panels.more_tools"),
                        "context-tools-more",
                    ),
                };
                self.workspace_tooltip_icon_button(
                    icon,
                    self.tokens.metrics.activity_icon_glyph_size,
                    rgb(context_rail_icon_color_hex(&self.tokens, active, dimmed)),
                    context_rail_icon_button_options(
                        &self.tokens,
                        self.settings_panel_background(self.tokens.ui.shell_active_bg()),
                        active,
                        dimmed,
                    ),
                    tooltip,
                    id,
                    true,
                    cx.listener(move |this, _, window, cx| {
                        if let Some(tool) = tool {
                            this.activate_context_tool(tool, cx);
                            cx.stop_propagation();
                            return;
                        }
                        let open = this.context_tools_menu.is_none();
                        this.prepare_modal_interaction_boundary(cx);
                        if open {
                            let overflow = overflow_tools(this.context_tool_count(window));
                            if overflow.is_empty() {
                                return;
                            }
                            let active_tool = this.host_tools.read(cx).active_tool();
                            let index = overflow
                                .iter()
                                .position(|tool| *tool == active_tool)
                                .unwrap_or(0);
                            this.context_tools_menu = Some(overflow[index]);
                            this.context_tools_menu_scroll.scroll_to_item(index);
                            window.focus(&this.focus_handle, cx);
                        }
                        cx.stop_propagation();
                        cx.notify();
                    }),
                    cx.entity(),
                )
            },
        )
    }

    pub(in crate::workspace) fn render_context_tools_menu(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let highlighted = self.context_tools_menu?;
        if self.settings_store.settings().sidebar_ui.zen_mode {
            self.context_tools_menu = None;
            return None;
        }
        let menu = self.tool_rail(window).menu(
            window,
            &self.i18n,
            highlighted,
            &self.context_tools_menu_scroll,
            self.settings_store.settings().sidebar_ui.swap_sidebars,
            "context-tools-menu-motion",
            |tool| self.context_tool_active(tool, cx),
            |this, tool, _, cx| match tool {
                Some(tool) => this.activate_context_tool(tool, cx),
                None => this.context_tools_menu = None,
            },
            cx,
        );
        if menu.is_none() {
            self.context_tools_menu = None;
        }
        menu
    }

    pub(in crate::workspace) fn handle_context_tools_menu_key(
        &mut self,
        key: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(highlighted) = self.context_tools_menu else {
            return false;
        };
        let overflow = overflow_tools(self.context_tool_count(window));
        if overflow.is_empty() {
            self.context_tools_menu = None;
            return false;
        }
        let index = overflow
            .iter()
            .position(|tool| *tool == highlighted)
            .unwrap_or(0);
        let next = match key {
            "escape" | "tab" => {
                self.context_tools_menu = None;
                cx.notify();
                return true;
            }
            "enter" | "space" | " " => {
                self.activate_context_tool(overflow[index], cx);
                return true;
            }
            "arrowdown" | "down" => browser_behavior::browser_select_next_index(
                index,
                overflow.len(),
                browser_behavior::BrowserSelectKeyDirection::Next,
            ),
            "arrowup" | "up" => browser_behavior::browser_select_next_index(
                index,
                overflow.len(),
                browser_behavior::BrowserSelectKeyDirection::Previous,
            ),
            "home" => 0,
            "end" => overflow.len() - 1,
            _ => return true,
        };
        self.context_tools_menu = Some(overflow[next]);
        self.context_tools_menu_scroll.scroll_to_item(next);
        cx.notify();
        true
    }
}
