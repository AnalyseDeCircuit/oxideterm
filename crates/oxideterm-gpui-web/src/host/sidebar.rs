use super::{chrome::glyph, *};
use oxideterm_gpui_connections::session_manager::{
    SessionManagerOpenTarget, SessionSortField, SortDirection,
};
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
    modal::popover_backdrop,
    motion::{MotionDuration, exit_settle_duration, fade_in, popover_zoom_enter, slide_fade_in_x},
    select::{select_option, select_option_action, select_overlay_popup, select_separator},
};
use oxideterm_settings::SessionSortOrder;
const MONITOR_EMERALD: u32 = 0x34d399;

struct ActiveNodeGroup {
    node_id: String,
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

    fn sidebar_header_action(
        &self,
        id: impl Into<ElementId>,
        icon: LucideIcon,
        tooltip: String,
        active: bool,
        cx: &Context<Self>,
        activate: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + Clone + 'static,
    ) -> AnyElement {
        let t = &self.tokens;
        let btn = icon_button(
            t,
            glyph(
                icon,
                t.metrics.sidebar_action_icon_size,
                if active { t.ui.text } else { t.ui.text_muted },
            ),
            IconButtonOptions {
                has_background: active,
                background: active.then_some(rgb(t.ui.bg_active)),
                hover_background: Some(rgb(t.ui.bg_hover)),
                ..IconButtonOptions::opaque_toolbar(t.metrics.sidebar_action_size, ButtonRadius::Md)
            },
        );
        div()
            .ml(px(2.0))
            .child(self.bind_button(btn, id, tooltip, None, cx, activate))
            .into_any_element()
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

    pub(super) fn render_connections_sort_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.connections_sort_menu_open
            || self.rails.left.collapsed()
            || self.rails.section != SidebarSection::Connections
        {
            return None;
        }
        let fields = [
            SessionSortField::Name,
            SessionSortField::Host,
            SessionSortField::Port,
            SessionSortField::Username,
            SessionSortField::AuthType,
            SessionSortField::Group,
            SessionSortField::LastUsed,
        ];
        let mut popup = select_overlay_popup(&self.tokens, 220.0);
        for field in fields {
            let active = self.connections_sort_field == field;
            let mut label = self.i18n.t(field.label_key());
            if active {
                label.push_str(match self.connections_sort_direction {
                    SortDirection::Asc => " ↑",
                    SortDirection::Desc => " ↓",
                });
            }
            popup = popup.child(select_option_action(
                select_option(&self.tokens, label, active),
                false,
                false,
                cx.listener(move |h, _, _, cx| {
                    if h.connections_sort_field == field {
                        h.connections_sort_direction = match h.connections_sort_direction {
                            SortDirection::Asc => SortDirection::Desc,
                            SortDirection::Desc => SortDirection::Asc,
                        };
                    } else {
                        h.connections_sort_field = field;
                        h.connections_sort_direction = SortDirection::Asc;
                    }
                    h.connections_sort_menu_open = false;
                    cx.stop_propagation();
                    cx.notify();
                }),
            ));
        }
        let m = self.tokens.metrics;
        let anchor_x = m.activity_bar_width + self.rails.left.width() - 42.0;
        let anchor_y = m.titlebar_height + m.tabbar_height + 4.0;
        Some(
            popover_backdrop()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|h, _, _, cx| {
                        h.connections_sort_menu_open = false;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|h, _, _, cx| {
                        h.connections_sort_menu_open = false;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(deferred(
                    anchored()
                        .anchor(Corner::TopRight)
                        .position(point(px(anchor_x), px(anchor_y)))
                        .position_mode(AnchoredPositionMode::Window)
                        .snap_to_window_with_margin(px(8.0))
                        .child(popover_zoom_enter(
                            &self.tokens,
                            ("connections-sort-menu-motion", self.popover_generation),
                            div().child(popup),
                            -6.0,
                            point(0.5, 0.0),
                        )),
                ))
                .into_any_element(),
        )
    }

    pub(super) fn render_connection_context_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let (node_id, pos) = self.connection_context_menu.clone()?;
        let is_ble = crate::ble::is_ble_node(&node_id);
        let connect_id = node_id.clone();
        let edit_id = node_id.clone();
        let delete_id = node_id.clone();
        let mut popup = select_overlay_popup(&self.tokens, 176.0).child(select_option_action(
            select_option(
                &self.tokens,
                self.i18n.t("sessionManager.actions.connect"),
                false,
            ),
            false,
            false,
            cx.listener(move |h, _, w, cx| {
                h.connection_context_menu = None;
                h.connect_catalog_item(&connect_id, w, cx);
                cx.stop_propagation();
            }),
        ));
        if !is_ble
            && self.demo
            && !self
                .files
                .as_ref()
                .is_some_and(|f| f.sftp_profiles.contains_key(&node_id))
        {
            let sftp_id = node_id.clone();
            popup = popup.child(select_option_action(
                select_option(
                    &self.tokens,
                    self.i18n.t("sessions.tree.actions.sftp"),
                    false,
                ),
                false,
                false,
                cx.listener(move |h, _, _, cx| {
                    h.connection_context_menu = None;
                    h.open_node_sftp(&sftp_id, cx);
                    cx.stop_propagation();
                }),
            ));
        }
        popup = popup
            .child(select_separator(&self.tokens))
            .child(select_option_action(
                select_option(
                    &self.tokens,
                    self.i18n.t("sessionManager.actions.edit"),
                    false,
                ),
                false,
                false,
                cx.listener(move |h, _, w, cx| {
                    h.connection_context_menu = None;
                    h.form(Some(&edit_id), None, w, cx);
                    cx.stop_propagation();
                }),
            ))
            .child(select_option_action(
                select_option(
                    &self.tokens,
                    self.i18n.t("sessionManager.actions.delete"),
                    false,
                ),
                false,
                false,
                cx.listener(move |h, _, w, cx| {
                    h.connection_context_menu = None;
                    h.request_profile_delete(&delete_id, w, cx);
                    cx.stop_propagation();
                }),
            ));
        Some(
            popover_backdrop()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|h, _, _, cx| {
                        h.connection_context_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|h, _, _, cx| {
                        h.connection_context_menu = None;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
                .child(deferred(
                    anchored()
                        .anchor(Corner::TopLeft)
                        .position(pos)
                        .position_mode(AnchoredPositionMode::Window)
                        .snap_to_window_with_margin(px(8.0))
                        .child(popover_zoom_enter(
                            &self.tokens,
                            ("connection-context-menu-motion", self.popover_generation),
                            div().child(popup),
                            -4.0,
                            point(0.0, 0.0),
                        )),
                ))
                .into_any_element(),
        )
    }

    pub(super) fn left_drawer(&self, cx: &Context<Self>) -> AnyElement {
        let t = self.tokens;
        let section = self.rails.section;
        let transition_gen = self.rails.section_transition(section.panel());
        if section == SidebarSection::Connections && self.demo {
            let title_key = "sidebar.panels.connections_header";
            let title_inner = div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(t.metrics.sidebar_title_font_size))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(t.ui.text_muted))
                .child(self.i18n.t(title_key));
            let title_element = if let Some(transition) = transition_gen {
                fade_in(
                    &t,
                    ("sidebar-header-title", transition as usize),
                    title_inner,
                    MotionDuration::Micro,
                )
            } else {
                title_inner.into_any_element()
            };
            let mut header = div().px(px(10.0)).gap(px(4.0)).child(title_element);

            let sort_icon = self.connections_sort_direction.icon();
            let actions = div()
                .flex()
                .items_center()
                .child(self.sidebar_header_action(
                    "sidebar-connections-search",
                    LucideIcon::Search,
                    self.i18n.t("sidebar.search.title"),
                    self.connections_search_open,
                    cx,
                    |h, w, cx| {
                        h.connections_sort_menu_open = false;
                        h.connections_search_open = !h.connections_search_open;
                        h.begin_disclosure(
                            "connections-search".into(),
                            h.connections_search_open,
                            cx,
                        );
                        let view = h.fields.view(Field::Connections);
                        if h.connections_search_open {
                            w.focus(&view.read(cx).focus_handle(cx), cx);
                        } else {
                            view.update(cx, |v, cx| v.reset("", false, cx));
                            w.focus(&h.focus, cx);
                        }
                        cx.notify();
                    },
                ))
                .child(self.sidebar_header_action(
                    "sidebar-connections-sort",
                    sort_icon,
                    self.i18n.t("sidebar.tooltips.sort"),
                    self.connections_sort_menu_open,
                    cx,
                    |h, _, cx| {
                        h.connections_sort_menu_open = !h.connections_sort_menu_open;
                        if h.connections_sort_menu_open {
                            h.popover_generation = h.popover_generation.wrapping_add(1);
                        }
                        h.session_sort_menu_open = false;
                        cx.notify();
                    },
                ))
                .child(self.sidebar_header_action(
                    "sidebar-connections-open-tab",
                    LucideIcon::ExternalLink,
                    self.i18n.t("sidebar.tooltips.open_in_tab"),
                    false,
                    cx,
                    |h, w, cx| h.action(Action::Catalog, w, cx),
                ))
                .child(self.sidebar_header_action(
                    "sidebar-connections-new",
                    LucideIcon::Plus,
                    self.i18n.t("sidebar.tooltips.new_connection"),
                    false,
                    cx,
                    |h, w, cx| h.action(Action::NewConnection, w, cx),
                ));
            header = header.child(if let Some(transition) = transition_gen {
                fade_in(
                    &t,
                    ("sidebar-header-actions", transition as usize),
                    actions,
                    MotionDuration::Micro,
                )
            } else {
                actions.into_any_element()
            });
            let body_col = div()
                .size_full()
                .flex()
                .flex_col()
                .min_h_0()
                .when(
                    self.disclosure_motions
                        .retained("connections-search", self.connections_search_open),
                    |col| {
                        col.child(self.disclosure_motions.render(
                            "connections-search",
                            &t,
                            div().w_full().child(self.render_sidebar_search_bar(
                                "connections-search-input",
                                Field::Connections,
                                cx,
                            )),
                            Some(36.0),
                        ))
                    },
                )
                .child(div().flex_1().min_h_0().child(self.connections_sidebar(cx)));
            let body = if let Some(transition) = transition_gen {
                slide_fade_in_x(
                    &t,
                    ("sidebar-section-body", transition as usize),
                    body_col,
                    -10.0,
                    MotionDuration::Micro,
                )
            } else {
                body_col.into_any_element()
            };
            return self.drawer(header, body, None);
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
                            h.connections_sort_menu_open = false;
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

        for group in groups {
            let expanded = self.expanded_nodes.contains(&group.node_id);
            let owns_terminal = active_terminal.is_some_and(|active_id| {
                group.terminals.iter().any(|(_, _, sid)| *sid == active_id)
            });
            let owns_tool_tab = tool_node.as_deref() == Some(group.node_id.as_str());
            let owns_active_tab = owns_terminal || owns_tool_tab;
            let header = self.render_session_node_header(group, expanded, owns_active_tab, cx);

            let disc_key = format!("session-node:{}", group.node_id);
            let show_children = self.disclosure_motions.retained(&disc_key, expanded);
            let children = if show_children {
                self.render_session_node_children(group, active_terminal, cx)
            } else {
                Vec::new()
            };
            list = list.child(session_view::list_item(tree::node(
                &t,
                &self.disclosure_motions,
                &disc_key,
                header,
                children,
            )));
        }

        list.into_any_element()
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
        let display_title = if self.session_host_view && !group.subtitle.is_empty() {
            group.subtitle.clone()
        } else {
            group.title.clone()
        };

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
            1,
            &[],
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
    fn connections_sidebar(&self, cx: &Context<Self>) -> AnyElement {
        let t = self.tokens;
        let theme = t.ui;
        let query = self
            .fields
            .view(Field::Connections)
            .read(cx)
            .text()
            .trim()
            .to_lowercase();
        let mut items: Vec<_> = self
            .catalog_data
            .items
            .iter()
            .filter_map(|row| match &row.target {
                SessionManagerOpenTarget::Connection(id)
                | SessionManagerOpenTarget::Ble(id)
                | SessionManagerOpenTarget::StandaloneSftp(id)
                    if query.is_empty()
                        || row.name.to_lowercase().contains(&query)
                        || row.subtitle.to_lowercase().contains(&query)
                        || row.host.to_lowercase().contains(&query) =>
                {
                    Some((id.clone(), row))
                }
                _ => None,
            })
            .collect();
        items.sort_by(|a, b| {
            let ord = match self.connections_sort_field {
                SessionSortField::Name => a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase()),
                SessionSortField::Host => a.1.host.to_lowercase().cmp(&b.1.host.to_lowercase()),
                SessionSortField::Port => a.1.port.cmp(&b.1.port),
                SessionSortField::Username => {
                    a.1.username
                        .to_lowercase()
                        .cmp(&b.1.username.to_lowercase())
                }
                SessionSortField::AuthType => {
                    crate::ble::is_ble_node(&a.0).cmp(&crate::ble::is_ble_node(&b.0))
                }
                SessionSortField::Group => a.1.group.cmp(&b.1.group),
                SessionSortField::LastUsed => a.1.last_used.cmp(&b.1.last_used),
            };
            match self.connections_sort_direction {
                SortDirection::Asc => ord,
                SortDirection::Desc => ord.reverse(),
            }
        });

        if items.is_empty() {
            if !query.is_empty() {
                return div()
                    .p_4()
                    .text_size(px(t.metrics.sidebar_title_font_size))
                    .text_color(rgb(theme.text_muted))
                    .child(self.i18n.t("sidebar.search.empty"))
                    .into_any_element();
            }
            return div()
                .id("connections-sidebar-empty")
                .size_full()
                .px_3()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .child(glyph(
                    LucideIcon::LayoutList,
                    t.metrics.empty_sidebar_icon_size,
                    theme.text_muted,
                ))
                .child(
                    div()
                        .text_size(px(t.metrics.empty_sidebar_title_font_size))
                        .text_color(rgb(theme.text_muted))
                        .child(self.i18n.t("layout.empty.recent_connections_empty")),
                )
                .into_any_element();
        }

        div()
            .id("connections-sidebar-list")
            .size_full()
            .overflow_y_scroll()
            .pt(px(PRIMARY_SIDEBAR_CONTENT_TOP_INSET))
            .px_1()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .children(items.into_iter().map(|(node_id, row)| {
                let is_ble = crate::ble::is_ble_node(&node_id);
                let is_connected = self
                    .sessions
                    .values()
                    .any(|s| s.node == node_id && s.connected(self.ready));
                let is_selected = self.selected_connection_id.as_deref() == Some(node_id.as_str());
                let semantic = if is_ble { theme.warning } else { theme.info };
                let icon_box = div()
                    .size(px(24.0))
                    .flex_none()
                    .rounded(px(t.radii.sm))
                    .bg(rgba((semantic << 8) | 0x26))
                    .when(!is_ble, |badge| {
                        badge
                            .border_1()
                            .border_color(rgba((theme.text << 8) | 0x1a))
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(glyph(
                        if is_ble {
                            LucideIcon::Bluetooth
                        } else if matches!(row.target, SessionManagerOpenTarget::StandaloneSftp(_))
                        {
                            LucideIcon::FolderSync
                        } else {
                            LucideIcon::Server
                        },
                        14.0,
                        semantic,
                    ));
                let click_id = node_id.clone();
                let ctx_id = node_id.clone();
                div()
                    .id(SharedString::from(format!(
                        "connections-sidebar-row-{node_id}"
                    )))
                    .relative()
                    .w_full()
                    .min_w_0()
                    .px_2()
                    .py(px(5.0))
                    .rounded(px(t.radii.sm))
                    .flex()
                    .items_center()
                    .gap(px(t.spacing.two))
                    .cursor_pointer()
                    .when(is_selected, |r| {
                        r.bg(rgba((theme.accent << 8) | 0x1a)).child(
                            div()
                                .absolute()
                                .left_0()
                                .top(px(5.0))
                                .bottom(px(5.0))
                                .w(px(2.0))
                                .rounded_full()
                                .bg(rgb(theme.accent)),
                        )
                    })
                    .when(!is_selected, |r| {
                        r.hover(move |r| r.bg(rgb(theme.bg_hover)))
                    })
                    .child(icon_box)
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1()
                                    .when(is_connected, |title_row| {
                                        title_row.child(
                                            div()
                                                .flex_none()
                                                .size(px(6.0))
                                                .rounded_full()
                                                .bg(rgb(theme.success)),
                                        )
                                    })
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(t.metrics.ui_text_xs))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(theme.text))
                                            .child(row.name.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(t.metrics.ui_text_2xs))
                                    .text_color(rgb(theme.text_muted))
                                    .child(row.subtitle.clone()),
                            ),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |h, e: &MouseDownEvent, w, cx| {
                            h.selected_connection_id = Some(click_id.clone());
                            if e.click_count >= 2 {
                                h.connect_catalog_item(&click_id, w, cx);
                            } else {
                                cx.notify();
                            }
                            cx.stop_propagation();
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |h, e: &MouseDownEvent, _, cx| {
                            h.selected_connection_id = Some(ctx_id.clone());
                            h.popover_generation = h.popover_generation.wrapping_add(1);
                            h.connection_context_menu = Some((ctx_id.clone(), e.position));
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
            }))
            .into_any_element()
    }
}
