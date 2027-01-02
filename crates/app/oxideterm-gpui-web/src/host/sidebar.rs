mod groups;
use super::{chrome::glyph, *};
use oxideterm_gpui_connections::session_manager::SessionManagerOpenTarget;
use oxideterm_gpui_host_tools::rail::{RailEntry, ToolOrder, view::ToolRail};
use oxideterm_gpui_shell::{
    activity::{self, PRIMARY_SIDEBAR_CONTENT_TOP_INSET},
    chrome::{
        activity_button_with_pill, context_rail_icon_button_options, context_rail_icon_color_hex,
    },
    sessions::{
        self as session_view,
        tree::{self, SESSION_TREE_CHILD_ICON_SIZE, SESSION_TREE_ICON_SIZE, SessionActionVariant},
    },
};
use oxideterm_gpui_ui::{
    button::icon_button,
    motion::{MotionDuration, exit_settle_duration},
};
use oxideterm_settings::SessionSortOrder;
mod selection;
use groups::SessionRow;
use oxideterm_gpui_ui::virtual_list::{
    sync_tauri_variable_list_state_by_signatures, tauri_virtual_list,
};
pub(super) use selection::SessionList;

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
    pub(crate) fn files_navigator_visible(&self, _cx: &App) -> bool {
        matches!(
            self.rails.section,
            SidebarSection::Sessions | SidebarSection::Connections
        ) && !self.rails.left.collapsed()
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
    pub(crate) fn collapse(&mut self, side: RailSide, close: bool, cx: &mut Context<Self>) {
        if close && side == RailSide::Left {
            self.session_sort_menu_open = false;
        }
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
        self.save_rails(cx);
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

    #[allow(clippy::too_many_arguments)]
    fn rail_button_with_pill(
        &self,
        icon: LucideIcon,
        id: impl Into<ElementId>,
        label: String,
        active: bool,
        dimmed: bool,
        count: u32,
        paint_active_pill: bool,
        cx: &Context<Self>,
        activate: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + Clone + 'static,
    ) -> AnyElement {
        let t = &self.tokens;
        let critical = icon == LucideIcon::Bell && self.notifications.unread_critical_count > 0;
        let button = activity_button_with_pill(
            t,
            icon,
            active,
            dimmed,
            rgb(t.ui.shell_active_bg()),
            count,
            if critical { t.ui.error } else { t.ui.accent },
            paint_active_pill,
        );
        self.bind_button(button, id, label, None, cx, activate)
    }

    #[allow(clippy::too_many_arguments)]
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
        self.rail_button_with_pill(icon, id, label, active, dimmed, count, true, cx, activate)
    }

    fn page_button(
        &self,
        action: Action,
        icon: LucideIcon,
        kind: TabKind,
        key: &'static str,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.page_button_with_pill(action, icon, kind, key, true, cx)
    }

    fn page_button_with_pill(
        &self,
        action: Action,
        icon: LucideIcon,
        kind: TabKind,
        key: &'static str,
        paint_active_pill: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let active = self.layout.active_tab().is_some_and(|t| t.kind == kind);
        let count = if action == Action::Notifications && !self.notifications.dnd_enabled {
            self.notifications.unread_count
        } else {
            0
        };
        self.rail_button_with_pill(
            icon,
            key,
            self.i18n.t(key),
            active,
            false,
            count,
            paint_active_pill,
            cx,
            move |h, w, cx| h.action(action, w, cx),
        )
    }

    fn drawer_button_with_pill(
        &self,
        section: SidebarSection,
        icon: LucideIcon,
        key: &'static str,
        paint_active_pill: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.rail_button_with_pill(
            icon,
            key,
            self.i18n.t(key),
            self.rails.section == section && !self.rails.left.collapsed(),
            false,
            0,
            paint_active_pill,
            cx,
            move |h, w, cx| h.request(ShellRequest::Select(section), w, cx),
        )
    }

    pub(super) fn navigation_label(
        &self,
        section: SidebarSection,
        cx: &App,
    ) -> Option<&'static str> {
        use SidebarSection::*;
        Some(match section {
            Sessions => "sidebar.panels.sessions",
            Connections if self.demo => "sidebar.panels.session_manager",
            Runtime if self.demo => "sidebar.panels.runtime",
            Extensions if self.action_available(Action::Plugins, cx) => "sidebar.panels.plugins",
            CloudSync if self.action_available(Action::CloudSync, cx) => {
                "plugin.cloud_sync.panel_title"
            }
            Knowledge if self.demo => "sidebar.panels.knowledge",
            Workspace if self.ready => {
                if self.demo {
                    "sidebar.actions.new_local_terminal"
                } else {
                    "menu.new_terminal"
                }
            }
            Files if self.action_available(Action::Files, cx) => "sidebar.panels.files",
            Notifications => "sidebar.panels.notifications",
            Settings => "sidebar.tooltips.settings",
            _ => return None,
        })
    }

    pub(super) fn left_activity_rail(
        &self,
        env: &ShellEnvironment,
        cx: &Context<Self>,
    ) -> AnyElement {
        use SidebarSection::*;
        let divider = self.chrome_divider();
        let hidden = &self
            .settings
            .read(cx)
            .settings(cx)
            .sidebar_ui
            .hidden_toolbar_items
            .navigation;
        let active_primary = SidebarSection::PRIMARY_ITEMS
            .into_iter()
            .map(|(section, _)| section)
            .find(|&section| {
                if hidden.contains(section.as_settings_key())
                    || self.navigation_label(section, cx).is_none()
                {
                    return false;
                }
                match section {
                    Sessions | Connections => {
                        self.rails.section == section && !self.rails.left.collapsed()
                    }
                    Runtime => self
                        .layout
                        .active_tab()
                        .is_some_and(|t| t.kind == TabKind::Runtime),
                    Extensions => self
                        .layout
                        .active_tab()
                        .is_some_and(|t| t.kind == TabKind::PluginManager),
                    CloudSync => self
                        .layout
                        .active_tab()
                        .is_some_and(|t| t.kind == TabKind::CloudSync),
                    Knowledge => self
                        .layout
                        .active_tab()
                        .is_some_and(|t| t.kind == TabKind::Knowledge),
                    _ => false,
                }
            });
        let primary = activity::primary(
            &self.tokens,
            divider,
            self.demo,
            active_primary,
            |section, icon| {
                if hidden.contains(section.as_settings_key()) {
                    return None;
                }
                let label = self.navigation_label(section, cx)?;
                let own_pill = active_primary != Some(section);
                match section {
                    Sessions => {
                        Some(self.drawer_button_with_pill(section, icon, label, own_pill, cx))
                    }
                    Connections => {
                        Some(self.drawer_button_with_pill(section, icon, label, own_pill, cx))
                    }
                    Runtime => Some(self.page_button_with_pill(
                        Action::Runtime,
                        icon,
                        TabKind::Runtime,
                        label,
                        own_pill,
                        cx,
                    )),
                    Extensions => Some(self.page_button_with_pill(
                        Action::Plugins,
                        icon,
                        TabKind::PluginManager,
                        label,
                        own_pill,
                        cx,
                    )),
                    CloudSync => Some(self.page_button_with_pill(
                        Action::CloudSync,
                        icon,
                        TabKind::CloudSync,
                        label,
                        own_pill,
                        cx,
                    )),
                    Knowledge => Some(self.page_button_with_pill(
                        Action::Knowledge,
                        icon,
                        TabKind::Knowledge,
                        label,
                        own_pill,
                        cx,
                    )),
                    _ => None,
                }
            },
        );
        let body = activity::left_body(
            primary,
            activity::footer(&self.tokens, divider),
            self.rail_fill(RailSide::Left, self.tokens.ui.shell_bg()),
            |section, icon| {
                if section != Settings && hidden.contains(section.as_settings_key()) {
                    return None;
                }
                let label = self.navigation_label(section, cx)?;
                match section {
                    Workspace => Some(self.rail_button(
                        icon,
                        "sidebar.actions.new_local_terminal",
                        self.i18n.t(label),
                        false,
                        false,
                        0,
                        cx,
                        |h, w, cx| h.action(Action::Terminal, w, cx),
                    )),
                    Files => {
                        Some(self.page_button(Action::Files, icon, TabKind::FileManager, label, cx))
                    }
                    Notifications => Some(self.page_button(
                        Action::Notifications,
                        icon,
                        TabKind::NotificationCenter,
                        label,
                        cx,
                    )),
                    Settings => {
                        Some(self.page_button(Action::Settings, icon, TabKind::Settings, label, cx))
                    }
                    _ => None,
                }
            },
            None,
        );
        activity_rail(
            RailSide::Left,
            self.rails.left.floating(),
            !self.rails.left.collapsed(),
            body,
            env,
            cx,
        )
    }

    fn tool_rail(&self, cx: &App) -> ToolRail<'_> {
        let m = self.tokens.metrics;
        let sidebar = &self.settings.read(cx).settings(cx).sidebar_ui;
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
            header_height: if self.onboarding_locked() {
                0.0
            } else {
                m.titlebar_height
            } + m.tabbar_height,
            inset: PRIMARY_SIDEBAR_CONTENT_TOP_INSET,
            edge_inset,
            lock_visible: false,
        }
    }

    fn context_entry_active(&self, entry: RailEntry, rail: &ToolRail<'_>, cx: &App) -> bool {
        if self.rails.right.collapsed()
            || self.rails.context_panel != ContextSidebarPanel::HostTools
        {
            return false;
        }
        let Some(active_tool) = self
            .tools
            .monitor
            .as_ref()
            .map(|m| m.read(cx).active_tool(cx))
        else {
            return false;
        };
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

    fn activate_context_entry(&mut self, entry: RailEntry, w: &mut Window, cx: &mut Context<Self>) {
        let tool = match entry {
            RailEntry::Tool(tool) => tool,
            RailEntry::Group(group_index) => {
                let order =
                    ToolOrder::from_sidebar(&self.settings.read(cx).settings(cx).sidebar_ui);
                let Some(group) = order.group_info(group_index) else {
                    return;
                };
                self.tools
                    .monitor
                    .as_ref()
                    .map(|m| m.read(cx).last_tool_in_tools(&group.tools, cx))
                    .unwrap_or_else(|| group.tools[0])
            }
        };
        self.action(Action::HostTool(tool), w, cx);
    }

    pub(super) fn right_activity_rail(
        &self,
        w: &Window,
        env: &ShellEnvironment,
        cx: &Context<Self>,
    ) -> AnyElement {
        let visible = !self.rails.right.collapsed();
        let dimmed = self.host_tools_dimmed();
        let rail = self.tool_rail(cx);

        let assistant = self.rail_button(
            LucideIcon::Sparkles,
            Action::Assistant.key(),
            self.i18n.t(Action::Assistant.key()),
            visible && self.rails.context_panel == ContextSidebarPanel::Assistant,
            false,
            u32::from(self.assistant.read(cx).state.read(cx).sidebar_attention()),
            cx,
            |h, w, cx| h.action(Action::Assistant, w, cx),
        );
        let tools = rail.column(
            w,
            assistant,
            self.tools.monitor.is_some(),
            || activity::separator(&self.tokens, self.chrome_divider()),
            |entry| {
                let active = entry.map_or_else(
                    || {
                        self.context_tools_menu.is_some()
                            || rail
                                .overflow(w)
                                .iter()
                                .any(|e| self.context_entry_active(*e, &rail, cx))
                    },
                    |e| self.context_entry_active(e, &rail, cx),
                );
                let (icon, id, tooltip) = match entry {
                    Some(RailEntry::Group(group_index)) => {
                        let Some(group) = rail.order.group_info(group_index) else {
                            return div().into_any_element();
                        };
                        let last = self
                            .tools
                            .monitor
                            .as_ref()
                            .map(|m| m.read(cx).last_tool_in_tools(&group.tools, cx))
                            .unwrap_or_else(|| group.tools[0]);
                        let tooltip = if group.tools.len() == 1 {
                            self.i18n.t(last.label_key())
                        } else {
                            format!(
                                "{} · {}",
                                group.label(&self.i18n),
                                self.i18n.t(last.label_key())
                            )
                        };
                        (group.icon(), "context-tool-group", tooltip)
                    }
                    Some(RailEntry::Tool(tool)) => {
                        (tool.icon(), tool.label_key(), self.i18n.t(tool.label_key()))
                    }
                    None => (
                        LucideIcon::MoreVertical,
                        "context-tools-more",
                        self.i18n.t("sidebar.panels.more_tools"),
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
                self.bind_button(button, id, tooltip, None, cx, move |h, w, cx| {
                    if let Some(entry) = entry {
                        h.context_tools_menu = None;
                        h.activate_context_entry(entry, w, cx);
                        return;
                    }
                    if h.context_tools_menu.is_some() {
                        h.context_tools_menu = None;
                    } else {
                        h.session_sort_menu_open = false;
                        let rail = h.tool_rail(cx);
                        let overflow = rail.overflow(w);
                        if !overflow.is_empty() {
                            let current =
                                h.tools.monitor.as_ref().map(|m| m.read(cx).active_tool(cx));
                            let index = overflow
                                .iter()
                                .position(|entry| match entry {
                                    RailEntry::Tool(tool) => Some(*tool) == current,
                                    RailEntry::Group(group_index) => current.is_some_and(|t| {
                                        rail.order
                                            .group_info(*group_index)
                                            .is_some_and(|group| group.tools.contains(&t))
                                    }),
                                })
                                .unwrap_or(0);
                            let highlighted = overflow[index];
                            h.popover_generation = h.popover_generation.wrapping_add(1);
                            h.context_tools_menu = Some(highlighted);
                            h.context_tools_menu_scroll.scroll_to_item(index);
                            w.focus(&h.focus, cx);
                        }
                    }
                    cx.notify();
                })
            },
        );
        let zen = self.settings.read(cx).settings(cx).sidebar_ui.zen_mode;
        let in_sheet = oxideterm_gpui_shell::modern_context_panel_in_sheet(
            &self.tokens,
            zen,
            self.rails.right.floating(),
        );
        let body = activity::right_body(
            &self.tokens,
            self.rail_fill(
                RailSide::Right,
                if in_sheet {
                    self.tokens.ui.bg
                } else {
                    self.tokens.ui.shell_bg()
                },
            ),
            tools,
            None,
        );
        activity_rail(
            RailSide::Right,
            self.rails.right.floating(),
            !self.rails.right.collapsed(),
            body,
            env,
            cx,
        )
    }

    pub(super) fn context_tools_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use oxideterm_gpui_host_tools::rail::{OverflowKey, overflow_key};
        if self.context_tools_menu.is_none() {
            return false;
        }
        let rail = self.tool_rail(cx);
        let count = rail.visible_count(w);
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
                self.activate_context_entry(entry, w, cx);
                cx.notify();
                true
            }
        }
    }

    pub(super) fn render_context_tools_menu(
        &mut self,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let highlighted = self.context_tools_menu?;
        if self.rails.right.hidden() {
            self.context_tools_menu = None;
            return None;
        }
        let rail = self.tool_rail(cx);
        let menu = rail.menu(
            w,
            &self.i18n,
            highlighted,
            &self.context_tools_menu_scroll,
            false,
            ("context-tools-menu-motion", self.popover_generation),
            |entry| self.context_entry_active(entry, &rail, cx),
            |h, entry, w, cx| {
                h.context_tools_menu = None;
                if let Some(entry) = entry {
                    h.activate_context_entry(entry, w, cx);
                }
            },
            cx,
        );
        if menu.is_none() {
            self.context_tools_menu = None;
        }
        menu
    }

    pub(super) fn right_drawer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.tokens;
        let sidebar = self.settings.read(cx).settings(cx).sidebar_ui.clone();
        let in_sheet = oxideterm_gpui_shell::modern_context_panel_in_sheet(
            &t,
            sidebar.zen_mode,
            self.rails.right.floating(),
        );
        let (title, content, toggle) = match self.rails.context_panel {
            ContextSidebarPanel::Assistant => {
                let writable = self
                    .active_session()
                    .and_then(|id| self.sessions.get(&id))
                    .is_some_and(|s| s.writable(self.ready));
                self.assistant.update(cx, |a, cx| {
                    a.panel(self.rails.right.width(), writable, in_sheet, cx)
                });
                let title = oxideterm_gpui_shell::context_panel::title(
                    &t,
                    glyph(
                        LucideIcon::Sparkles,
                        t.metrics.tab_icon_size,
                        t.ui.text_secondary,
                    ),
                    self.i18n.t("sidebar.panels.ai").into_any_element(),
                );
                (title, self.assistant.clone().into_any_element(), None)
            }
            ContextSidebarPanel::HostTools => {
                let monitor = self.tools.monitor.as_ref()?;
                let width = self.rails.right.width();
                let needs_sync = {
                    let m = monitor.read(cx);
                    m.width != width
                        || m.group_host_tools != sidebar.group_host_tools
                        || m.pinned_host_tools != sidebar.pinned_host_tools
                        || m.host_tools_layout != sidebar.host_tools_layout
                };
                if needs_sync {
                    monitor.update(cx, |m, cx| {
                        m.width = width;
                        m.group_host_tools = sidebar.group_host_tools;
                        m.pinned_host_tools = sidebar.pinned_host_tools.clone();
                        m.host_tools_layout = sidebar.host_tools_layout.clone();
                        cx.notify();
                    });
                }
                let toolbar = monitor.read(cx).toolbar.clone();
                let title = toolbar.update(cx, |tb, cx| {
                    tb.render_tool_switcher_trigger(&t, &self.i18n, cx)
                });
                (
                    title,
                    monitor.clone().into_any_element(),
                    Some(toolbar.into_any_element()),
                )
            }
        };
        let base_color = if in_sheet { t.ui.bg } else { t.ui.shell_bg() };
        Some(oxideterm_gpui_shell::context_panel::panel(
            &t,
            div().flex_none(),
            title,
            toggle,
            content,
            self.rail_fill(RailSide::Right, base_color),
            self.chrome_divider(),
            self.rail_fill(RailSide::Right, base_color),
        ))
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
            self.rail_fill(RailSide::Left, theme.shell_bg()),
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
            self.settings
                .read(cx)
                .settings(cx)
                .sidebar_ui
                .session_sort_order,
            ("session-sort-menu-motion", self.popover_generation),
            |h, order, cx| {
                h.session_sort_menu_open = false;
                if let Some(order) = order {
                    h.settings.update(cx, |s, cx| {
                        s.edit_preferences(cx, |prefs| prefs.sidebar_ui.session_sort_order = order)
                    });
                }
            },
            cx,
        ))
    }

    pub(super) fn left_drawer(&mut self, cx: &Context<Self>) -> AnyElement {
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
                .text_color(rgb(t.ui.text_secondary))
                .child(self.i18n.t("sidebar.panels.sessions_header"))
                .into_any_element(),
        );
        let owner = cx.weak_entity();
        let actions = session_view::HeaderActions {
            search_open: self.session_search_open,
            sort_open: self.session_sort_menu_open,
            host_view: self.session_host_view,
            has_disconnected: false,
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
                    ReconnectAll => "sidebar-sessions-reconnect-all",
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
                            h.context_tools_menu = None;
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
                        ReconnectAll => {}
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
        let background = self.rail_fill(RailSide::Left, t.ui.shell_bg());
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
        let all_groups = self.active_session_groups(cx);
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
        let rows = self.session_rows(filtered_groups, cx);
        self.session_list.sync_selection(&rows);
        let selected = self.session_list.selected.len();
        let footer = (!rows.is_empty() || active_count > 0 || selected > 0).then(|| {
            session_view::footer(
                &t,
                &self.i18n,
                active_count,
                selected,
                None,
                background,
                self.chrome_divider(),
            )
        });
        session_view::panel(
            &t,
            transition_gen,
            background,
            None,
            header.into_any_element(),
            search,
            self.sessions_sidebar(rows, !query.is_empty(), cx),
            footer,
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

    fn active_session_groups(&self, cx: &App) -> Vec<ActiveNodeGroup> {
        let mut by_node: Vec<ActiveNodeGroup> = Vec::new();
        let mut indices = HashMap::<&str, usize>::new();
        let mut profiles = HashMap::new();
        let mut needed: std::collections::HashSet<_> = self
            .sessions
            .values()
            .filter(|s| !s.is_ble() && s.node != "local")
            .map(|s| s.node.as_str())
            .collect();
        for row in &self.catalog_data.items {
            if needed.is_empty() {
                break;
            }
            if let SessionManagerOpenTarget::Connection(id) = &row.target
                && needed.remove(id.as_str())
            {
                profiles.insert(id.as_str(), row);
            }
        }
        for (_, tab) in self.layout.unfiltered_main_tabs() {
            let Some(root) = &tab.root_pane else {
                continue;
            };
            root.visit_leaves(&mut |pane, session_id| {
                let Some(session_id) = session_id else {
                    return;
                };
                let Some(session) = self.sessions.get(&session_id) else {
                    return;
                };
                if let Some(&index) = indices.get(session.node.as_str()) {
                    let group = &mut by_node[index];
                    group.terminals.push((tab.id, pane, session_id));
                    group.connected |= session.connected(self.ready);
                } else {
                    let local_group = session.node == "local";
                    let ble_group = session.is_ble();
                    let profile = profiles.get(session.node.as_str()).copied();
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
                    indices.insert(session.node.as_str(), by_node.len());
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
            });
        }
        match self
            .settings
            .read(cx)
            .settings(cx)
            .sidebar_ui
            .session_sort_order
        {
            SessionSortOrder::Default => {}
            SessionSortOrder::NameAscending => {
                by_node.sort_by_cached_key(|n| n.title.to_lowercase());
            }
            SessionSortOrder::NameDescending => {
                by_node.sort_by_cached_key(|n| std::cmp::Reverse(n.title.to_lowercase()));
            }
            SessionSortOrder::ConnectedFirst => {
                by_node
                    .sort_by_cached_key(|n| (!n.connected, n.local_group, n.title.to_lowercase()));
            }
        }
        by_node
    }

    fn sessions_sidebar(
        &mut self,
        groups: Vec<SessionRow>,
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
        let focused_node = active_terminal
            .and_then(|sid| self.sessions.get(&sid))
            .map(|s| s.node.clone())
            .or_else(|| tool_node.clone());
        let spec = SessionList::spec();
        let signatures = groups
            .iter()
            .map(|row| row.signature(self))
            .collect::<Vec<_>>();
        sync_tauri_variable_list_state_by_signatures(
            &self.session_list.state,
            &mut self.session_list.cache,
            if self.session_host_view {
                "hosts"
            } else {
                "sessions"
            },
            &signatures,
            spec,
        );
        let owner = cx.entity();
        session_view::list("sessions-sidebar-list")
            .on_click(cx.listener(|h, _, _, cx| {
                h.session_list.clear();
                cx.notify();
            }))
            .child(tauri_virtual_list(
                self.session_list.state.clone(),
                spec,
                move |i, _, cx| {
                    owner.update(cx, |h, cx| {
                        let focused = |group: &ActiveNodeGroup| {
                            active_terminal.is_some_and(|id| {
                                group.terminals.iter().any(|(_, _, sid)| *sid == id)
                            }) || tool_node.as_deref() == Some(group.node_id.as_str())
                        };
                        h.render_session_row(
                            &groups[i],
                            focused_node.as_deref(),
                            active_terminal,
                            focused,
                            cx,
                        )
                    })
                },
            ))
            .into_any_element()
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
        let display_title = if self.privacy_mode {
            oxideterm_gpui_ui::mask_display_name(
                &group.title,
                group.endpoint.as_ref().map(|(host, _)| host.as_str()),
            )
        } else {
            group.title.clone()
        };
        let settings = self.settings.read(cx).settings(cx);
        let toggle =
            move |h: &mut Self, event: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                if h.session_list
                    .select_click(event, std::slice::from_ref(&node_id))
                {
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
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
        let selected = self.session_list.selected.contains(&group.node_id);
        let show_bar = selected && self.session_list.selected.len() > 1;
        let highlight_parent = (owns_active_tab && !expanded) || show_bar;
        let row = tree::node_row(&t, highlight_parent, show_bar, tree::node_height(&t)).id(
            SharedString::from(format!("session-node-header-{}", group.node_id)),
        );
        tree::NodeHeader {
            id: &group.node_id,
            title: display_title,
            port: (!group.local_group
                && !group.ble_group
                && !self.privacy_mode
                && group.port != 22)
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
            dim_chevron: false,
            trailing_actions: None,
        }
        .render(&t, row, cx.listener(toggle.clone()))
        .on_mouse_down(
            MouseButton::Right,
            self.selection_listener(vec![group.node_id.clone()], cx),
        )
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
                let activity = (!oxideterm_gpui_ui::privacy_mode_enabled())
                    .then(|| {
                        let session = self.sessions.get(&session_id)?;
                        let indicator = oxideterm_gpui_terminal_view::activity::indicator(
                            &session.view.read(cx).program_activity,
                            &self.tokens,
                        )?;
                        Some(tree::TerminalRowBadge {
                            icon: indicator.icon,
                            color: indicator.color,
                            progress: indicator.progress,
                            attention: indicator.attention,
                        })
                    })
                    .flatten();
                tree::terminal(
                    &self.tokens,
                    session_id,
                    active,
                    label,
                    icon,
                    activity,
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
                        h.dismiss_sidebar_overlay(cx);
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
