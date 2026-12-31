use super::*;
use oxideterm_gpui_host_tools::rail::{RailEntry, ToolOrder, view::ToolRail};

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
        let sidebar = &self.settings_store.settings().sidebar_ui;
        let edge_inset = if oxideterm_gpui_shell::modern_context_panel_in_sheet(
            &self.tokens,
            sidebar.zen_mode,
            self.rails.right.floating(),
        ) {
            oxideterm_gpui_shell::MODERN_SHEET_GUTTER
        } else {
            0.0
        };
        ToolRail {
            order: ToolOrder::from_sidebar(sidebar),
            tokens: &self.tokens,
            header_height: self.window_titlebar_height(window) + self.tokens.metrics.tabbar_height,
            inset: PRIMARY_SIDEBAR_CONTENT_TOP_INSET,
            edge_inset,
            lock_visible: sidebar.show_app_lock_icon,
        }
    }

    fn context_tool_active(&self, tool: ContextSidebarTool, cx: &App) -> bool {
        self.context_sidebar_visible()
            && self.rails.context_panel == ContextSidebarPanel::HostTools
            && self.host_tools.read(cx).active_tool() == tool
    }

    fn context_entry_active(&self, entry: RailEntry, rail: &ToolRail<'_>, cx: &App) -> bool {
        if !self.context_sidebar_visible()
            || self.rails.context_panel != ContextSidebarPanel::HostTools
        {
            return false;
        }
        let active_tool = self.host_tools.read(cx).active_tool();
        match entry {
            RailEntry::Tool(tool) => active_tool == tool,
            RailEntry::Group(group_index) => {
                rail.order
                    .group_info(group_index)
                    .is_some_and(|group| group.tools.contains(&active_tool))
                    && !rail.order.has_pinned_tool(active_tool)
            }
        }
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

    fn activate_context_entry(&mut self, entry: RailEntry, cx: &mut Context<Self>) {
        match entry {
            RailEntry::Tool(tool) => self.activate_context_tool(tool, cx),
            RailEntry::Group(group_index) => {
                let order = ToolOrder::from_sidebar(&self.settings_store.settings().sidebar_ui);
                let Some(group) = order.group_info(group_index) else {
                    return;
                };
                let target = self.host_tools.read(cx).last_tool_in_tools(&group.tools);
                self.activate_context_tool(target, cx);
            }
        }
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

    pub(in crate::workspace) fn render_context_tool_buttons(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rail = self.tool_rail(window);
        let dimmed = self.context_host_tools_dimmed(cx);
        let assistant =
            self.render_activity_icon(SidebarSection::Assistant, LucideIcon::Sparkles, cx);
        rail.column(
            window,
            assistant,
            true,
            || {
                oxideterm_gpui_shell::activity::separator(
                    &self.tokens,
                    self.workspace_chrome_divider(),
                )
            },
            |entry| {
                let active = entry.map_or_else(
                    || {
                        self.context_tools_menu.is_some()
                            || rail
                                .overflow(window)
                                .iter()
                                .any(|e| self.context_entry_active(*e, &rail, cx))
                    },
                    |e| self.context_entry_active(e, &rail, cx),
                );
                let (icon, tooltip, id) = match entry {
                    Some(RailEntry::Group(group_index)) => {
                        let Some(group) = rail.order.group_info(group_index) else {
                            return div().into_any_element();
                        };
                        let last = self.host_tools.read(cx).last_tool_in_tools(&group.tools);
                        let tooltip = if group.tools.len() == 1 {
                            self.i18n.t(last.label_key())
                        } else {
                            format!(
                                "{} · {}",
                                group.label(&self.i18n),
                                self.i18n.t(last.label_key())
                            )
                        };
                        (group.icon(), tooltip, "context-tool-group")
                    }
                    Some(RailEntry::Tool(tool)) => {
                        (tool.icon(), self.i18n.t(tool.label_key()), "context-tool")
                    }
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
                        if let Some(entry) = entry {
                            this.activate_context_entry(entry, cx);
                            cx.stop_propagation();
                            return;
                        }
                        let open = this.context_tools_menu.is_none();
                        this.prepare_modal_interaction_boundary(cx);
                        if open {
                            let rail = this.tool_rail(window);
                            let overflow = rail.overflow(window);
                            if overflow.is_empty() {
                                return;
                            }
                            let active_tool = this.host_tools.read(cx).active_tool();
                            let index = overflow
                                .iter()
                                .position(|entry| match entry {
                                    RailEntry::Tool(tool) => *tool == active_tool,
                                    RailEntry::Group(group_index) => rail
                                        .order
                                        .group_info(*group_index)
                                        .is_some_and(|group| group.tools.contains(&active_tool)),
                                })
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
        if self.rails.right.hidden() {
            self.context_tools_menu = None;
            return None;
        }
        let rail = self.tool_rail(window);
        let menu = rail.menu(
            window,
            &self.i18n,
            highlighted,
            &self.context_tools_menu_scroll,
            self.settings_store.settings().sidebar_ui.swap_sidebars,
            "context-tools-menu-motion",
            |entry| self.context_entry_active(entry, &rail, cx),
            |this, entry, _, cx| match entry {
                Some(entry) => this.activate_context_entry(entry, cx),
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
        use oxideterm_gpui_host_tools::rail::{OverflowKey, overflow_key};
        if self.context_tools_menu.is_none() {
            return false;
        }
        let rail = self.tool_rail(window);
        let count = rail.visible_count(window);
        let order = rail.order;
        match overflow_key(
            order.overflow_entries(count),
            key,
            &mut self.context_tools_menu,
            &self.context_tools_menu_scroll,
            cx,
        ) {
            OverflowKey::Inactive => false,
            OverflowKey::Consumed => true,
            OverflowKey::Activate(entry) => {
                self.activate_context_entry(entry, cx);
                true
            }
        }
    }
}
