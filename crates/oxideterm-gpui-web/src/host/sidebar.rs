mod groups;
use super::{chrome::glyph, *};
use oxideterm_gpui_connections::session_manager::SessionManagerOpenTarget;
use oxideterm_gpui_host_tools::rail::{self, overflow_tools, view::ToolRail};
use oxideterm_gpui_shell::{
    activity::{self, PRIMARY_SIDEBAR_CONTENT_TOP_INSET},
    chrome::{activity_button, context_rail_icon_button_options, context_rail_icon_color_hex},
    sessions::{
        self as session_view,
        tree::{self, SESSION_TREE_CHILD_ICON_SIZE, SESSION_TREE_ICON_SIZE, SessionActionVariant},
    },
};
use oxideterm_gpui_ui::{
    button::{ButtonRadius, IconButtonOptions, icon_button},
    motion::{MotionDuration, exit_settle_duration, fade_in},
};
use oxideterm_settings::SessionSortOrder;
const MONITOR_EMERALD: u32 = 0x34d399;

struct ActiveNodeGroup {
    node_id: String,
    endpoint: Option<(String, String)>,
    title: String,
    subtitle: String,
    port: u32,
    local_group: bool,
    ble_group: bool,
    connected: bool,
    terminals: Vec<(TabId, PaneId, TerminalSessionId)>,
}

impl Workspace {
    pub(crate) fn files_navigator_visible(&self, cx: &App) -> bool {
        matches!(
            self.rails.section,
            SidebarSection::Sessions | SidebarSection::Connections
        ) && !self.rails.left.collapsed()
            && !self.settings.read(cx).settings(cx).sidebar_ui.zen_mode
    }
    pub(crate) fn show_files_navigator(&mut self, cx: &mut Context<Self>) {
        if !matches!(
            self.rails.section,
            SidebarSection::Sessions | SidebarSection::Connections
        ) && let Some(generation) = self
            .rails
            .select_section(SidebarSection::Sessions, &self.tokens)
        {
            self.rails.finish_section_transition(generation);
        }
        if self.rails.left.collapsed() {
            self.collapse(RailSide::Left, false, cx);
        }
    }
    pub(super) fn collapse(&mut self, side: RailSide, close: bool, cx: &mut Context<Self>) {
        let rail = self.rails.rail_mut(side);
        let generation = rail.set_collapsed(close, &self.tokens);
        if close && rail.mounted() {
            let delay = exit_settle_duration(&self.tokens, MotionDuration::Control);
            at_deadline(Instant::now() + delay, cx, move |h, _, cx| {
                if h.rails.rail_mut(side).finish_collapse(generation) {
                    cx.notify();
                }
            })
            .detach();
        }
        self.save_display(cx);
    }

    fn host_tools_dimmed(&self) -> bool {
        let sidebar_open = !self.rails.right.collapsed()
            && self.rails.context_panel == ContextSidebarPanel::HostTools;
        if sidebar_open || self.context_tools_menu.is_some() {
            return false;
        }
        !self.layout.active_tab().is_some_and(|tab| {
            matches!(
                tab.kind,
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
        })
    }

    fn rail_button(
        &self,
        icon: LucideIcon,
        id: impl Into<ElementId>,
        label: String,
        active: bool,
        dimmed: bool,
        count: u32,
        cx: &Context<Self>,
        activate: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + Clone + 'static,
    ) -> AnyElement {
        let t = &self.tokens;
        let critical = icon == LucideIcon::Bell && self.notifications.unread_critical_count > 0;
        let button = activity_button(
            t,
            icon,
            active,
            dimmed,
            rgb(t.ui.shell_active_bg()),
            count,
            if critical { t.ui.error } else { t.ui.accent },
        );
        self.bind_button(button, id, label, None, cx, activate)
    }

    fn page_button(
        &self,
        action: Action,
        icon: LucideIcon,
        kind: TabKind,
        key: &'static str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let active = self.layout.active_tab().is_some_and(|t| t.kind == kind);
        let count = if action == Action::Notifications && !self.notifications.dnd_enabled {
            self.notifications.unread_count
        } else {
            0
        };
        self.rail_button(
            icon,
            key,
            self.i18n.t(key),
            active,
            false,
            count,
            cx,
            move |h, w, cx| h.action(action, w, cx),
        )
    }

    fn drawer_button(
        &self,
        section: SidebarSection,
        icon: LucideIcon,
        key: &'static str,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.rail_button(
            icon,
            key,
            self.i18n.t(key),
            self.rails.section == section && !self.rails.left.collapsed(),
            false,
            0,
            cx,
            move |h, w, cx| h.request(ShellRequest::Select(section), w, cx),
        )
    }

    pub(super) fn left_activity_rail(
        &self,
        env: &ShellEnvironment,
        cx: &Context<Self>,
    ) -> AnyElement {
        use SidebarSection::*;
        let divider = self.chrome_divider();
        let primary =
            activity::primary(
                &self.tokens,
                divider,
                self.demo,
                |section, icon| match section {
                    Sessions => {
                        Some(self.drawer_button(section, icon, "sidebar.panels.sessions", cx))
                    }
                    Connections if self.demo => Some(self.drawer_button(
                        section,
                        icon,
                        "sidebar.panels.session_manager",
                        cx,
                    )),
                    Runtime if self.demo => Some(self.page_button(
                        Action::Runtime,
                        icon,
                        TabKind::Runtime,
                        "sidebar.panels.runtime",
                        cx,
                    )),
                    Extensions if self.action_available(Action::Plugins, cx) => {
                        Some(self.page_button(
                            Action::Plugins,
                            icon,
                            TabKind::PluginManager,
                            "sidebar.panels.plugins",
                            cx,
                        ))
                    }
                    CloudSync if self.action_available(Action::CloudSync, cx) => {
                        Some(self.page_button(
                            Action::CloudSync,
                            icon,
                            TabKind::CloudSync,
                            "plugin.cloud_sync.panel_title",
                            cx,
                        ))
                    }
                    Knowledge if self.demo => Some(self.page_button(
                        Action::Knowledge,
                        icon,
                        TabKind::Knowledge,
                        "sidebar.panels.knowledge",
                        cx,
                    )),
                    _ => None,
                },
            );
        let body = activity::left_body(
            primary,
            activity::footer(&self.tokens, divider),
            env.chrome_background,
            |section, icon| match section {
                Workspace if self.ready => Some(self.rail_button(
                    icon,
                    "sidebar.actions.new_local_terminal",
                    self.i18n.t(if self.demo {
                        "sidebar.actions.new_local_terminal"
                    } else {
                        "menu.new_terminal"
                    }),
                    false,
                    false,
                    self.sessions.values().filter(|s| s.node == "local").count() as u32,
                    cx,
                    |h, w, cx| h.action(Action::Terminal, w, cx),
                )),
                Files if self.action_available(Action::Files, cx) => Some(self.page_button(
                    Action::Files,
                    icon,
                    TabKind::FileManager,
                    "sidebar.panels.files",
                    cx,
                )),
                Notifications => Some(self.page_button(
                    Action::Notifications,
                    icon,
                    TabKind::NotificationCenter,
                    "sidebar.panels.notifications",
                    cx,
                )),
                Settings => Some(self.page_button(
                    Action::Settings,
                    icon,
                    TabKind::Settings,
                    "sidebar.tooltips.settings",
                    cx,
                )),
                _ => None,
            },
            None,
        );
        activity_rail(RailSide::Left, !self.rails.left.collapsed(), body, env, cx)
    }

    fn tool_rail(&self) -> ToolRail<'_> {
        let m = self.tokens.metrics;
        ToolRail {
            tokens: &self.tokens,
            header_height: if self.onboarding_locked() {
                0.0
            } else {
                m.titlebar_height
            } + m.tabbar_height,
            inset: PRIMARY_SIDEBAR_CONTENT_TOP_INSET,
            lock_visible: false,
        }
    }
    fn context_tool_count(&self, w: &Window) -> usize {
        self.tool_rail().visible_count(w)
    }
    fn context_tool_active(&self, tool: ContextSidebarTool, cx: &App) -> bool {
        !self.rails.right.collapsed()
            && self.rails.context_panel == ContextSidebarPanel::HostTools
            && self
                .tools
                .monitor
                .as_ref()
                .is_some_and(|m| m.read(cx).active_tool(cx) == tool)
    }

    pub(super) fn right_activity_rail(
        &self,
        w: &Window,
        env: &ShellEnvironment,
        cx: &Context<Self>,
    ) -> AnyElement {
        let visible = !self.rails.right.collapsed();
        let dimmed = self.host_tools_dimmed();
        let count = self.context_tool_count(w);

        let assistant = self.rail_button(
            LucideIcon::Sparkles,
            Action::Assistant.key(),
            self.i18n.t(Action::Assistant.key()),
            visible && self.rails.context_panel == ContextSidebarPanel::Assistant,
            false,
            0,
            cx,
            |h, w, cx| h.action(Action::Assistant, w, cx),
        );
        let tools = self.tool_rail().column(
            w,
            assistant,
            self.tools.monitor.is_some(),
            || activity::separator(&self.tokens, self.chrome_divider()),
            |tool| {
                let active = tool.map_or_else(
                    || {
                        self.context_tools_menu.is_some()
                            || rail::TOOLS[count..]
                                .iter()
                                .any(|t| self.context_tool_active(*t, cx))
                    },
                    |t| self.context_tool_active(t, cx),
                );
                let (icon, id, key) = match tool {
                    Some(tool) => (tool.icon(), tool.label_key(), tool.label_key()),
                    None => (
                        LucideIcon::MoreVertical,
                        "context-tools-more",
                        "sidebar.panels.more_tools",
                    ),
                };
                let t = &self.tokens;
                let button = icon_button(
                    t,
                    glyph(
                        icon,
                        t.metrics.activity_icon_glyph_size,
                        context_rail_icon_color_hex(t, active, dimmed),
                    ),
                    context_rail_icon_button_options(
                        t,
                        rgb(t.ui.shell_active_bg()),
                        active,
                        dimmed,
                    ),
                );
                self.bind_button(button, id, self.i18n.t(key), None, cx, move |h, w, cx| {
                    if let Some(tool) = tool {
                        h.context_tools_menu = None;
                        h.action(Action::HostTool(tool), w, cx);
                        return;
                    }
                    if h.context_tools_menu.is_some() {
                        h.context_tools_menu = None;
                    } else {
                        let overflow = overflow_tools(h.context_tool_count(w));
                        if let Some(first) = overflow.first().copied() {
                            let current =
                                h.tools.monitor.as_ref().map(|m| m.read(cx).active_tool(cx));
                            let highlighted = current
                                .filter(|tool| overflow.contains(tool))
                                .unwrap_or(first);
                            h.popover_generation = h.popover_generation.wrapping_add(1);
                            h.context_tools_menu = Some(highlighted);
                            if let Some(index) =
                                overflow.iter().position(|tool| *tool == highlighted)
                            {
                                h.context_tools_menu_scroll.scroll_to_item(index);
                            }
                            w.focus(&h.focus, cx);
                        }
                    }
                    cx.notify();
                })
            },
        );
        let body = activity::right_body(&self.tokens, env.chrome_background, tools, None);
        activity_rail(RailSide::Right, visible, body, env, cx)
    }

    pub(super) fn context_tools_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use oxideterm_gpui_ui::select::{BrowserSelectKeyDirection, browser_select_next_index};
        let Some(highlighted) = self.context_tools_menu else {
            return false;
        };
        let overflow = overflow_tools(self.context_tool_count(w));
        if overflow.is_empty() {
            self.context_tools_menu = None;
            cx.notify();
            return false;
        }
        let index = overflow
            .iter()
            .position(|&tool| tool == highlighted)
            .unwrap_or(0);
        match key {
            "escape" | "tab" => self.context_tools_menu = None,
            "enter" | "space" | " " => {
                self.context_tools_menu = None;
                self.action(Action::HostTool(overflow[index]), w, cx);
            }
            key => {
                let next = match key {
                    "home" => 0,
                    "end" => overflow.len() - 1,
                    "arrowup" | "up" => browser_select_next_index(
                        index,
                        overflow.len(),
                        BrowserSelectKeyDirection::Previous,
                    ),
                    "arrowdown" | "down" => browser_select_next_index(
                        index,
                        overflow.len(),
                        BrowserSelectKeyDirection::Next,
                    ),
                    _ => return true,
                };
                self.context_tools_menu = Some(overflow[next]);
                self.context_tools_menu_scroll.scroll_to_item(next);
            }
        }
        cx.notify();
        true
    }

    pub(super) fn render_context_tools_menu(
        &mut self,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let highlighted = self.context_tools_menu?;
        if self.settings.read(cx).settings(cx).sidebar_ui.zen_mode {
            self.context_tools_menu = None;
            return None;
        }
        let menu = self.tool_rail().menu(
            w,
            &self.i18n,
            highlighted,
            &self.context_tools_menu_scroll,
            false,
            ("context-tools-menu-motion", self.popover_generation),
            |tool| self.context_tool_active(tool, cx),
            |h, tool, w, cx| {
                h.context_tools_menu = None;
                if let Some(tool) = tool {
                    h.action(Action::HostTool(tool), w, cx);
                }
            },
            cx,
        );
        if menu.is_none() {
            self.context_tools_menu = None;
        }
        menu
    }

    fn drawer(&self, header: Div, content: AnyElement, footer: Option<AnyElement>) -> AnyElement {
        let t = self.tokens;
        div()
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                header
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .h(px(t.metrics.tabbar_height))
                    .flex()
                    .items_center()
                    .bg(self.chrome_fill(t.ui.shell_bg()))
                    .occlude()
                    .border_b_1()
                    .border_color(self.chrome_divider()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .bg(self.chrome_fill(t.ui.shell_bg()))
                    .child(content),
            )
            .children(footer)
            .into_any_element()
    }

    pub(super) fn right_drawer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.tokens;
        let (panel_key, icon, key, content, toggle) = match self.rails.context_panel {
            ContextSidebarPanel::Assistant => {
                let writable = self
                    .active_session()
                    .and_then(|id| self.sessions.get(&id))
                    .is_some_and(|s| s.writable(self.ready));
                self.assistant
                    .update(cx, |a, cx| a.panel(self.rails.right.width(), writable, cx));
                (
                    0usize,
                    LucideIcon::Sparkles,
                    Action::Assistant.key(),
                    self.assistant.clone().into_any_element(),
                    None,
                )
            }
            ContextSidebarPanel::HostTools => {
                let monitor = self.tools.monitor.as_ref()?;
                let width = self.rails.right.width();
                if monitor.read(cx).width != width {
                    monitor.update(cx, |m, cx| {
                        m.width = width;
                        cx.notify();
                    });
                }
                let tool = monitor.read(cx).active_tool(cx);
                let enabled = monitor.read(cx).tool_enabled(tool);
                let toggle = (tool != ContextSidebarTool::Container).then(|| {
                    let color = if enabled {
                        MONITOR_EMERALD
                    } else {
                        t.ui.text_muted
                    };
                    let btn = icon_button(
                        &t,
                        glyph(LucideIcon::Power, 14.0, color),
                        IconButtonOptions::opaque_toolbar(28.0, ButtonRadius::Md),
                    );
                    self.bind_button(
                        btn,
                        "host-tool-monitoring-toggle",
                        self.i18n.t(if enabled {
                            "profiler.panel.disabled"
                        } else {
                            "profiler.panel.enable"
                        }),
                        None,
                        cx,
                        move |h, _, cx| {
                            if let Some(m) = &h.tools.monitor {
                                m.update(cx, |m, cx| m.set_tool_enabled(tool, !enabled, cx));
                            }
                            cx.notify();
                        },
                    )
                });
                let tool_idx = rail::TOOLS
                    .iter()
                    .position(|candidate| *candidate == tool)
                    .map_or(1, |idx| idx + 1);
                (
                    tool_idx,
                    tool.icon(),
                    tool.label_key(),
                    monitor.clone().into_any_element(),
                    toggle,
                )
            }
        };
        let header_title = fade_in(
            &t,
            ("right-sidebar-title", panel_key),
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(t.spacing.two))
                .child(glyph(icon, t.metrics.tab_icon_size, t.ui.text_secondary))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(t.metrics.titlebar_label_font_size))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(t.ui.text))
                        .child(self.i18n.t(key)),
                ),
            MotionDuration::Micro,
        );
        let header = div()
            .px_3()
            .gap(px(t.spacing.two))
            .child(header_title)
            .children(toggle);
        let animated_content = fade_in(
            &t,
            ("right-sidebar-body", panel_key),
            div().size_full().child(content),
            MotionDuration::Micro,
        );
        Some(self.drawer(header, animated_content, None))
    }

    fn render_sidebar_search_bar(
        &self,
        id: &'static str,
        field: Field,
        cx: &Context<Self>,
    ) -> AnyElement {
        let t = self.tokens;
        let theme = t.ui;
        let view = self.fields.view(field);
        let empty = view.read(cx).text().is_empty();
        session_view::search_row(
            &t,
            self.chrome_fill(theme.shell_bg()),
            self.chrome_divider(),
        )
        .id(id)
        .child(div().flex_1().min_w_0().h(px(22.)).child(view.clone()))
        .when(!empty, |bar| {
            bar.child(
                div()
                    .id(SharedString::from(format!("{id}-clear")))
                    .size(px(18.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(t.radii.sm))
                    .cursor_pointer()
                    .hover(move |b| b.bg(rgb(theme.bg_hover)))
                    .child(glyph(LucideIcon::X, 11.0, theme.text_muted))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |h, _, w, cx| {
                            let view = h.fields.view(field);
                            view.update(cx, |v, cx| v.reset("", false, cx));
                            w.focus(&view.read(cx).focus_handle(cx), cx);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
            )
        })
        .into_any_element()
    }

    pub(super) fn render_session_sort_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.session_sort_menu_open
            || self.rails.left.collapsed()
            || self.rails.section != SidebarSection::Sessions
        {
            return None;
        }
        Some(oxideterm_gpui_connections::session_sort::menu(
            &self.tokens,
            &self.i18n,
            self.session_sort_anchor?,
            self.session_sort_order,
            ("session-sort-menu-motion", self.popover_generation),
            |h, order, _| {
                h.session_sort_menu_open = false;
                if let Some(order) = order {
                    h.session_sort_order = order;
                }
            },
            cx,
        ))
    }

    pub(super) fn left_drawer(&self, cx: &Context<Self>) -> AnyElement {
        let t = self.tokens;
        let section = self.rails.section;
        let transition_gen = self.rails.section_transition(section.panel());
        if section == SidebarSection::Connections && self.demo {
            return self.catalog.clone().into_any_element();
        }

        use session_view::HeaderAction::*;
        let title = session_view::header_title(
            &t,
            transition_gen,
            div()
                .truncate()
                .text_color(rgb(t.ui.text_muted))
                .child(self.i18n.t("sidebar.panels.sessions_header"))
                .into_any_element(),
        );
        let owner = cx.weak_entity();
        let actions = session_view::HeaderActions {
            search_open: self.session_search_open,
            sort_open: self.session_sort_menu_open,
            host_view: self.session_host_view,
            can_create: self.action_available(Action::NewConnection, cx),
        }
        .render(
            &t,
            transition_gen,
            |button| {
                let action = button.action;
                let id = match action {
                    Search => "sidebar-sessions-search",
                    Sort => "sidebar-sessions-sort",
                    View => "sidebar-sessions-view",
                    New => "sidebar-sessions-new",
                };
                let icon = svg()
                    .path(button.icon.path())
                    .size(px(button.size))
                    .text_color(button.color)
                    .into_any_element();
                self.bind_button(
                    icon_button(&t, icon, button.options),
                    id,
                    self.i18n.t(button.label_key),
                    None,
                    cx,
                    move |h, w, cx| match action {
                        Search => {
                            h.session_sort_menu_open = false;
                            h.session_search_open = !h.session_search_open;
                            h.begin_disclosure("session-search".into(), h.session_search_open, cx);
                            let view = h.fields.view(Field::Sessions);
                            if h.session_search_open {
                                w.focus(&view.read(cx).focus_handle(cx), cx);
                            } else {
                                view.update(cx, |v, cx| v.reset("", false, cx));
                                w.focus(&h.focus, cx);
                            }
                            cx.notify();
                        }
                        Sort => {
                            h.session_sort_menu_open = !h.session_sort_menu_open;
                            if h.session_sort_menu_open {
                                h.popover_generation = h.popover_generation.wrapping_add(1);
                            }
                            cx.notify();
                        }
                        View => {
                            h.session_host_view = !h.session_host_view;
                            cx.notify();
                        }
                        New => h.action(Action::NewConnection, w, cx),
                    },
                )
            },
            move |anchor, window, cx| {
                window.defer(cx, move |_, cx| {
                    let _ = owner.update(cx, |h, cx| {
                        let position = Some(anchor.bounds.bottom_right());
                        if h.session_sort_anchor != position {
                            h.session_sort_anchor = position;
                            if h.session_sort_menu_open {
                                cx.notify();
                            }
                        }
                    });
                });
            },
        );
        let background = self.chrome_fill(t.ui.shell_bg());
        let header = session_view::header(
            &t,
            div().w_full().min_w_0().occlude(),
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(title)
                .into_any_element(),
            background,
            self.chrome_divider(),
        )
        .child(actions);
        let all_groups = self.active_session_groups();
        let active_count = all_groups
            .iter()
            .map(|g| if g.local_group { g.terminals.len() } else { 1 })
            .sum::<usize>();
        let query = self
            .fields
            .view(Field::Sessions)
            .read(cx)
            .text()
            .trim()
            .to_lowercase();
        let filtered_groups: Vec<ActiveNodeGroup> = if query.is_empty() {
            all_groups
        } else {
            all_groups
                .into_iter()
                .filter(|g| {
                    g.title.to_lowercase().contains(&query)
                        || g.subtitle.to_lowercase().contains(&query)
                        || g.node_id.to_lowercase().contains(&query)
                })
                .collect()
        };
        let search = self
            .disclosure_motions
            .retained("session-search", self.session_search_open)
            .then(|| {
                session_view::search(
                    &t,
                    &self.disclosure_motions,
                    "session-search",
                    self.render_sidebar_search_bar("sessions-search-input", Field::Sessions, cx),
                )
            });
        let footer = session_view::footer(
            &t,
            &self.i18n,
            active_count,
            0,
            None,
            background,
            self.chrome_divider(),
        );
        session_view::panel(
            &t,
            transition_gen,
            background,
            None,
            header.into_any_element(),
            search,
            self.sessions_sidebar(&filtered_groups, !query.is_empty(), cx),
            Some(footer),
        )
    }

    pub(crate) fn reveal_session_node(
        &mut self,
        node: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_search_open = false;
        self.fields
            .view(Field::Sessions)
            .update(cx, |v, cx| v.reset("", false, cx));
        self.expanded_nodes.insert(node.into());
        if self.session_host_view {
            self.reveal_host_group(node);
        }
        if self.rails.section != SidebarSection::Sessions || self.rails.left.collapsed() {
            self.request(ShellRequest::Select(SidebarSection::Sessions), w, cx);
        }
        self.changed(cx);
    }

    fn active_session_groups(&self) -> Vec<ActiveNodeGroup> {
        let mut by_node: Vec<ActiveNodeGroup> = Vec::new();
        for (_, tab) in self.layout.unfiltered_main_tabs() {
            let Some(root) = &tab.root_pane else {
                continue;
            };
            let mut panes = Vec::new();
            root.collect_pane_ids(&mut panes);
            for pane in panes {
                let Some(session_id) = root.session_id_for_pane(pane) else {
                    continue;
                };
                let Some(session) = self.sessions.get(&session_id) else {
                    continue;
                };
                if let Some(group) = by_node.iter_mut().find(|g| g.node_id == session.node) {
                    group.terminals.push((tab.id, pane, session_id));
                    group.connected |= session.connected(self.ready);
                } else {
                    let local_group = session.node == "local";
                    let ble_group = session.is_ble();
                    let profile = self.catalog_data.items.iter().find(|row| {
                        matches!(&row.target, SessionManagerOpenTarget::Connection(id) if id == &session.node)
                    });
                    let title = if local_group {
                        self.i18n
                            .t("modals.new_connection.transport_local_terminal")
                    } else if let Some((name, _)) = session.ble_labels() {
                        name.to_owned()
                    } else if let Some(p) = profile {
                        p.name.clone()
                    } else {
                        session.node.clone()
                    };
                    let subtitle = if let Some((_, device)) = session.ble_labels() {
                        device.to_owned()
                    } else {
                        profile.map(|p| p.subtitle.clone()).unwrap_or_default()
                    };
                    let port = if ble_group {
                        0
                    } else {
                        profile.map_or(22, |p| p.port)
                    };
                    by_node.push(ActiveNodeGroup {
                        node_id: session.node.clone(),
                        endpoint: if self.session_host_view && !ble_group && !local_group {
                            profile.map(|r| (r.host.clone(), r.username.clone()))
                        } else {
                            None
                        },
                        title,
                        subtitle,
                        port,
                        local_group,
                        ble_group,
                        connected: session.connected(self.ready),
                        terminals: vec![(tab.id, pane, session_id)],
                    });
                }
            }
        }
        match self.session_sort_order {
            SessionSortOrder::Default => {}
            SessionSortOrder::NameAscending => {
                by_node.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
            }
            SessionSortOrder::NameDescending => {
                by_node.sort_by(|a, b| b.title.to_lowercase().cmp(&a.title.to_lowercase()));
            }
            SessionSortOrder::ConnectedFirst => {
                by_node.sort_by(|a, b| {
                    b.connected
                        .cmp(&a.connected)
                        .then_with(|| a.local_group.cmp(&b.local_group))
                        .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                });
            }
        }
        by_node
    }

    fn sessions_sidebar(
        &self,
        groups: &[ActiveNodeGroup],
        filtering: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let t = self.tokens;
        let active_terminal = self.active_session();
        let tool_node = self
            .focused_tab()
            .and_then(|t| match t.kind {
                TabKind::Forwards => self.tools.forwards.node(t.id),
                TabKind::Ide => self.projects.project_node(t.id),
                _ => None,
            })
            .map(str::to_owned)
            .or_else(|| {
                let page = self
                    .files
                    .as_ref()?
                    .sftp_pages
                    .get(&self.focused_tab()?.id)?
                    .read(cx);
                page.target
                    .profile
                    .is_none()
                    .then(|| page.target.id.clone())
            });

        if groups.is_empty() {
            let empty = (!filtering).then(|| {
                session_view::empty(
                    &t,
                    self.i18n.t("sessions.tree.no_sessions").into_any_element(),
                    self.action_available(Action::NewConnection, cx)
                        .then(|| self.i18n.t("sessions.tree.click_to_add").into_any_element()),
                )
            });
            return session_view::empty_body(&t, &self.i18n, empty).into_any_element();
        }
        let mut list = session_view::list("sessions-sidebar-list")
            .overflow_y_scroll()
            .flex()
            .flex_col();

        let focused = |group: &ActiveNodeGroup| {
            active_terminal.is_some_and(|id| group.terminals.iter().any(|(_, _, sid)| *sid == id))
                || tool_node.as_deref() == Some(group.node_id.as_str())
        };
        if self.session_host_view {
            return self.host_groups(list, groups, active_terminal, focused, cx);
        }
        for group in groups {
            list = list.child(self.session_node(group, focused(group), active_terminal, cx));
        }
        list.into_any_element()
    }
    fn session_node(
        &self,
        group: &ActiveNodeGroup,
        owns_active_tab: bool,
        active_terminal: Option<TerminalSessionId>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let t = self.tokens;
        let expanded = self.expanded_nodes.contains(&group.node_id);
        let header = self.render_session_node_header(group, expanded, owns_active_tab, cx);

        let disc_key = format!("session-node:{}", group.node_id);
        let show_children = self.disclosure_motions.retained(&disc_key, expanded);
        let children = if show_children {
            self.render_session_node_children(group, active_terminal, 1, &[], cx)
        } else {
            Vec::new()
        };
        session_view::list_item(tree::node(
            &t,
            &self.disclosure_motions,
            &disc_key,
            header,
            children,
        ))
        .into_any_element()
    }

    fn render_session_node_header(
        &self,
        group: &ActiveNodeGroup,
        expanded: bool,
        owns_active_tab: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let t = self.tokens;
        let theme = t.ui;
        let icon_color = if owns_active_tab {
            theme.accent
        } else {
            theme.text_muted
        };
        let leading_icon = if group.ble_group {
            LucideIcon::Bluetooth
        } else if group.local_group {
            LucideIcon::Terminal
        } else {
            LucideIcon::Server
        };
        let connected = group.connected;
        let node_id = group.node_id.clone();
        let terminal_count = group.terminals.len();
        let display_title = group.title.clone();
        let settings = self.settings.read(cx).settings(cx);
        let toggle = move |h: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
            let now_expanded = if h.expanded_nodes.insert(node_id.clone()) {
                true
            } else {
                h.expanded_nodes.remove(&node_id);
                false
            };
            h.begin_disclosure(format!("session-node:{node_id}"), now_expanded, cx);
            cx.stop_propagation();
            cx.notify();
        };
        let row = tree::node_row(&t, owns_active_tab, false, tree::node_height(&t)).id(
            SharedString::from(format!("session-node-header-{}", group.node_id)),
        );
        tree::NodeHeader {
            id: &group.node_id,
            title: display_title,
            port: (!group.local_group && !group.ble_group && group.port != 22)
                .then(|| format!(":{}", group.port)),
            leading_icon: glyph(leading_icon, SESSION_TREE_ICON_SIZE, icon_color),
            expanded,
            chevron_label: self.i18n.t(if expanded {
                "settings_view.tool_use_collapse"
            } else {
                "settings_view.tool_use_expand"
            }),
            mono_font_family: oxideterm_gpui_settings_view::components::settings_mono_font_family(
                settings,
            ),
            terminal_count,
            local_group: group.local_group,
            show_ssh_badge: !group.local_group
                && !group.ble_group
                && settings.sidebar_ui.show_connection_type_badges,
            dot_color: if connected {
                theme.success
            } else {
                theme.text_muted
            },
            reorder_hint: false,
        }
        .render(&t, row, cx.listener(toggle.clone()))
        .on_click(cx.listener(toggle))
        .into_any_element()
    }

    fn render_session_node_children(
        &self,
        group: &ActiveNodeGroup,
        active_terminal: Option<TerminalSessionId>,
        depth: usize,
        rails: &[bool],
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        #[derive(Clone, Copy)]
        enum Command {
            Terminal,
            Sftp,
            Ide,
            Forwards,
            Close,
        }
        use Command::*;
        let node = group.node_id.as_str();
        let mut tools = Vec::with_capacity(4);
        if !group.ble_group {
            tools.push(Terminal);
            if self.demo && !group.local_group {
                if self.node_allows_sftp(node) {
                    tools.push(Sftp);
                }
                if self.node_allows_ide(node) {
                    tools.push(Ide);
                }
                if self.node_allows_port_forwarding(node) {
                    tools.push(Forwards);
                }
            }
        }
        // A gateway can close its terminal consumers, not disconnect a shared SSH node.
        let lifecycle = (!group.local_group).then_some(Close);
        tree::segments(
            &self.tokens,
            depth,
            rails,
            false,
            &group.terminals,
            tools.into_iter(),
            lifecycle.into_iter(),
            |&(tab_id, pane_id, session_id), index| {
                let active = active_terminal == Some(session_id);
                let theme = self.tokens.ui;
                let label = self
                    .i18n
                    .t("sessions.tree.terminal")
                    .replace("{{number}}", &index.to_string());
                let icon = glyph(
                    LucideIcon::Terminal,
                    SESSION_TREE_CHILD_ICON_SIZE,
                    if active {
                        theme.accent
                    } else {
                        theme.text_muted
                    },
                );
                tree::terminal(
                    &self.tokens,
                    session_id,
                    active,
                    label,
                    icon,
                    cx.listener(move |h, _, w, cx| {
                        h.pane_request(
                            ShellPaneRequest::ClosePane(
                                tab_id,
                                pane_id,
                                PaneContent::Terminal(session_id),
                            ),
                            w,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                    cx.listener(move |h, _, w, cx| {
                        h.activate_page(tab_id, cx);
                        h.pane_request(
                            ShellPaneRequest::Focus(
                                tab_id,
                                pane_id,
                                PaneContent::Terminal(session_id),
                            ),
                            w,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                )
            },
            |command, lifecycle| {
                let (key, icon, label, active) = match command {
                    Terminal => (
                        "new-terminal",
                        LucideIcon::Plus,
                        "sessions.tree.actions.new_terminal",
                        false,
                    ),
                    Sftp => (
                        "sftp",
                        LucideIcon::FolderOpen,
                        "sessions.tree.actions.sftp",
                        self.focused_tab()
                            .and_then(|t| self.files.as_ref()?.sftp_pages.get(&t.id))
                            .is_some_and(|p| p.read(cx).target.id == node),
                    ),
                    Ide => (
                        "ide",
                        LucideIcon::Code2,
                        "connections.monitor.ide",
                        self.focused_tab()
                            .and_then(|t| self.projects.project_node(t.id))
                            == Some(node),
                    ),
                    Forwards => (
                        "port-forwarding",
                        LucideIcon::ArrowLeftRight,
                        "sessions.tree.actions.port_forwarding",
                        self.focused_tab()
                            .and_then(|t| self.tools.forwards.node(t.id))
                            == Some(node),
                    ),
                    Close => (
                        "disconnect",
                        LucideIcon::WifiOff,
                        if group.ble_group {
                            "sessions.tree.actions.disconnect"
                        } else {
                            "tabbar.close_terminals"
                        },
                        false,
                    ),
                };
                let target = node.to_owned();
                tree::action(
                    &self.tokens,
                    node,
                    key,
                    icon,
                    self.i18n.t(label),
                    if lifecycle {
                        SessionActionVariant::Danger
                    } else {
                        SessionActionVariant::Primary
                    },
                    active,
                    cx.listener(move |h, _, w, cx| {
                        match command {
                            Terminal => {
                                h.new_terminal(target.clone(), None, w, cx);
                            }
                            Sftp if h.node_allows_sftp(&target) => {
                                h.open_node_sftp(&target, cx);
                            }
                            Ide if h.node_allows_ide(&target) => {
                                h.open_node_ide(&target, w, cx);
                            }
                            Forwards if h.node_allows_port_forwarding(&target) => {
                                h.open_node_forwards(&target, cx);
                            }
                            Close => h.request_close_terminals(Some(&target), w, cx),
                            _ => {}
                        }
                        cx.stop_propagation();
                    }),
                )
            },
        )
    }
}
