use super::*;
use gpui::StatefulInteractiveElement;
use oxideterm_gpui_shell::activity;
use oxideterm_gpui_shell::toolbar_menu::{Area, Choice, ToolbarMenu};
use std::{
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
};

impl WorkspaceApp {
    pub(in crate::workspace) fn render_activity_bar(
        &mut self,
        env: &ShellEnvironment,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let divider = self.workspace_chrome_divider();
        let popover = self.render_detached_local_terminals_popover(cx);
        let hidden = &self
            .settings_store
            .settings()
            .sidebar_ui
            .hidden_toolbar_items
            .navigation;
        let active_primary = SidebarSection::PRIMARY_ITEMS
            .into_iter()
            .map(|(section, _)| section)
            .find(|&section| {
                !hidden.contains(section.as_settings_key())
                    && self.is_activity_section_active(section, cx)
            });
        let mut primary_items = activity::primary(
            &self.tokens,
            divider,
            true,
            active_primary,
            |section, icon| {
                (!hidden.contains(section.as_settings_key()))
                    .then(|| self.render_activity_icon_with_pill(section, icon, false, cx))
            },
        );
        let mut plugin_activity_items = self
            .plugin_entity
            .read(cx)
            .registry()
            .contributions()
            .runtime_activity_bar_items();
        let mut plugin_sidebar_panels = self
            .plugin_entity
            .read(cx)
            .registry()
            .contributions()
            .runtime_sidebar_panels();
        if !hidden.is_empty() {
            plugin_activity_items.retain(|item| {
                !hidden.contains(&ToolbarMenu::plugin_id(
                    "action",
                    &item.plugin_id,
                    &item.item_id,
                ))
            });
            plugin_sidebar_panels.retain(|panel| {
                !hidden.contains(&ToolbarMenu::plugin_id(
                    "panel",
                    &panel.plugin_id,
                    &panel.panel_id,
                ))
            });
        }
        // Keep built-in entries stationary as plugins are enabled or disabled.
        if plugin_sidebar_panels
            .iter()
            .any(|panel| panel.position == "top")
            || plugin_activity_items
                .iter()
                .any(|item| item.position == "top")
        {
            primary_items = primary_items.child(activity::separator(&self.tokens, divider));
        }
        for panel in plugin_sidebar_panels
            .iter()
            .filter(|panel| panel.position == "top")
            .cloned()
        {
            primary_items =
                primary_items.child(self.render_plugin_sidebar_activity_icon(panel, cx));
        }
        for item in plugin_activity_items
            .iter()
            .filter(|item| item.position == "top")
            .cloned()
        {
            primary_items = primary_items.child(self.render_plugin_activity_action_icon(item, cx));
        }

        let mut bottom = activity::footer(&self.tokens, divider);
        for panel in plugin_sidebar_panels
            .into_iter()
            .filter(|panel| panel.position == "bottom")
        {
            bottom = bottom.child(self.render_plugin_sidebar_activity_icon(panel, cx));
        }
        for item in plugin_activity_items
            .into_iter()
            .filter(|item| item.position == "bottom")
        {
            bottom = bottom.child(self.render_plugin_activity_action_icon(item, cx));
        }
        let body = activity::left_body(
            primary_items,
            bottom,
            self.rail_surface_background(RailSide::Left, theme.shell_bg()),
            |section, icon| {
                (section == SidebarSection::Settings || !hidden.contains(section.as_settings_key()))
                    .then(|| self.render_activity_icon(section, icon, cx))
            },
            popover,
        );
        oxideterm_gpui_shell::activity_rail(
            RailSide::Left,
            self.rails.left.floating(),
            !self.rails.left.collapsed(),
            body,
            env,
            cx,
        )
    }

    pub(in crate::workspace) fn render_context_activity_bar(
        &self,
        window: &Window,
        env: &ShellEnvironment,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let floating = self.rails.right.floating();
        let tools = self.render_context_tool_buttons(window, cx);
        let lock = self
            .settings_store
            .settings()
            .sidebar_ui
            .show_app_lock_icon
            .then(|| {
                self.render_app_lock_button(self.tokens.metrics.activity_icon_size, cx)
                    .into_any_element()
            });
        let body = activity::right_body(
            &self.tokens,
            self.rail_surface_background(RailSide::Right, self.context_sidebar_base_color()),
            tools,
            lock,
        );
        oxideterm_gpui_shell::activity_rail(
            RailSide::Right,
            floating,
            self.context_sidebar_visible(),
            body,
            env,
            cx,
        )
    }

    fn is_activity_section_active(&self, section: SidebarSection, cx: &App) -> bool {
        match section {
            SidebarSection::Terminal => false,
            SidebarSection::Runtime => self
                .active_content_tab(cx)
                .is_some_and(|tab| tab.kind == TabKind::Runtime),
            SidebarSection::Network => {
                self.active_content_tab(cx)
                    .is_some_and(|tab| tab.kind == TabKind::Runtime)
                    && self.host_tools.read(cx).active_runtime_section
                        == ConnectionRuntimeSection::Topology
            }
            SidebarSection::Files => self
                .active_content_tab(cx)
                .is_some_and(|tab| tab.kind == TabKind::FileManager),
            SidebarSection::Notifications => self
                .active_content_tab(cx)
                .is_some_and(|tab| tab.kind == TabKind::NotificationCenter),
            SidebarSection::Extensions => self
                .active_content_tab(cx)
                .is_some_and(|tab| tab.kind == TabKind::PluginManager),
            SidebarSection::CloudSync => self
                .active_content_tab(cx)
                .is_some_and(|tab| tab.kind == TabKind::CloudSync),
            SidebarSection::Knowledge => self
                .active_content_tab(cx)
                .is_some_and(|tab| tab.kind == TabKind::Knowledge),
            SidebarSection::Settings => self
                .active_content_tab(cx)
                .is_some_and(|tab| tab.kind == TabKind::Settings),
            SidebarSection::Assistant => self.ai_sidebar_visible(),
            SidebarSection::HostTools => {
                self.context_sidebar_visible()
                    && self.rails.context_panel == ContextSidebarPanel::HostTools
            }
            _ => self.rails.section == section && !self.rails.left.collapsed(),
        }
    }

    pub(in crate::workspace) fn render_activity_icon(
        &self,
        section: SidebarSection,
        icon: LucideIcon,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_activity_icon_with_pill(section, icon, true, cx)
    }

    fn render_activity_icon_with_pill(
        &self,
        section: SidebarSection,
        icon: LucideIcon,
        paint_active_pill: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let active = self.is_activity_section_active(section, cx);
        let tooltip = self.activity_icon_tooltip(section);
        let tooltip_id = format!("activity-icon-{}", section.as_settings_key());
        let tooltip_id_for_move = tooltip_id.clone();
        let badge_count = if section == SidebarSection::Assistant {
            u32::from(
                self.settings_store.settings().ai.enabled
                    && self.ai.state.read(cx).sidebar_attention(),
            )
        } else {
            self.activity_icon_badge_count(section)
        };
        let badge_is_error = section == SidebarSection::Notifications
            && !self.notification_center.notifications.dnd_enabled
            && self.notification_center.notifications.unread_critical_count > 0;
        let badge_color = if badge_is_error {
            theme.error
        } else if section == SidebarSection::Workspace && badge_count > 0 {
            theme.warning
        } else {
            theme.accent
        };
        let ai_disabled =
            section == SidebarSection::Assistant && !self.settings_store.settings().ai.enabled;
        oxideterm_gpui_shell::chrome::activity_button_with_pill(
            &self.tokens,
            icon,
            active,
            ai_disabled,
            self.settings_panel_background(theme.shell_active_bg()),
            badge_count,
            badge_color,
            paint_active_pill,
        )
        .id(("activity-icon", section as u64))
        .when(self.tokens.is_modern_shell(), |el| {
            el.active(|style| style.opacity(0.74))
        })
        .role(gpui::Role::Button)
        .aria_label(tooltip)
        .aria_toggled(if active {
            gpui::Toggled::True
        } else {
            gpui::Toggled::False
        })
        .when(section == SidebarSection::Workspace, |button| {
            button.debug_selector(|| "local-terminal-activity".into())
        })
        .on_mouse_move(cx.listener({
            move |this, event: &MouseMoveEvent, _window, cx| {
                this.queue_workspace_tooltip(
                    tooltip_id_for_move.clone(),
                    tooltip,
                    f32::from(event.position.x) + 12.0,
                    f32::from(event.position.y) + 16.0,
                    cx,
                );
            }
        }))
        .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
            if !*hovered {
                this.clear_workspace_tooltip(&tooltip_id, cx);
            }
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _event, window, cx| {
                this.request(ShellRequest::Select(section), window, cx);
            }),
        )
        .into_any_element()
    }

    fn activity_icon_badge_count(&self, section: SidebarSection) -> u32 {
        let notifications = &self.notification_center.notifications;
        match section {
            SidebarSection::Notifications if !notifications.dnd_enabled => {
                notifications.unread_count
            }
            SidebarSection::Workspace => {
                self.detached_local_terminals.len().min(u32::MAX as usize) as u32
            }
            _ => 0,
        }
    }

    pub(in crate::workspace) fn activity_icon_tooltip(
        &self,
        section: SidebarSection,
    ) -> &'static str {
        match section {
            SidebarSection::Sessions => self.i18n.t_ref("sidebar.panels.sessions"),
            SidebarSection::Connections => self.i18n.t_ref("sidebar.panels.session_manager"),
            SidebarSection::Forwards => self.i18n.t_ref("forwards.table.title"),
            SidebarSection::Terminal => self.i18n.t_ref("sidebar.panels.runtime_overview"),
            SidebarSection::Runtime => self.i18n.t_ref("sidebar.panels.runtime"),
            SidebarSection::Network => self.i18n.t_ref("sidebar.panels.connection_matrix"),
            SidebarSection::Extensions => self.i18n.t_ref("sidebar.panels.plugins"),
            SidebarSection::CloudSync => self.i18n.t_ref("plugin.cloud_sync.panel_title"),
            SidebarSection::Knowledge => self.i18n.t_ref("sidebar.panels.knowledge"),
            SidebarSection::Assistant => {
                if self.settings_store.settings().ai.enabled {
                    self.i18n.t_ref("sidebar.panels.ai")
                } else {
                    self.i18n.t_ref("sidebar.tooltips.ai_disabled")
                }
            }
            SidebarSection::HostTools => self.i18n.t_ref("sidebar.panels.host_tools"),
            SidebarSection::Automation => self.i18n.t_ref("sidebar.panels.activity"),
            SidebarSection::Workspace if !self.detached_local_terminals.is_empty() => {
                self.i18n.t_ref("local_shell.background.title")
            }
            SidebarSection::Workspace => self.i18n.t_ref("sidebar.actions.new_local_terminal"),
            SidebarSection::Files => self.i18n.t_ref("sidebar.panels.files"),
            SidebarSection::Notifications => self.i18n.t_ref("sidebar.panels.notifications"),
            SidebarSection::Settings => self.i18n.t_ref("sidebar.tooltips.settings"),
        }
    }

    pub(in crate::workspace) fn render_plugin_sidebar_activity_icon(
        &self,
        panel: plugin_host::NativePluginRuntimeSidebarPanelContribution,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let selection = plugin_ui::NativePluginSidebarPanelSelection {
            plugin_id: panel.plugin_id.clone(),
            panel_id: panel.panel_id.clone(),
        };
        let active = self.rails.section == SidebarSection::Extensions
            && self
                .plugin_manager_state(cx)
                .active_sidebar_panel
                .as_ref()
                .is_some_and(|active_panel| active_panel == &selection);
        let tooltip = panel.title.clone();
        let tooltip_id = format!("activity-plugin-{}-{}", panel.plugin_id, panel.panel_id);
        let tooltip_id_for_move = tooltip_id.clone();
        let icon = LucideIcon::from_plugin_name(&panel.icon);

        let button = oxideterm_gpui_ui::button::icon_button(
            &self.tokens,
            Self::render_lucide_icon(
                icon,
                self.tokens.metrics.activity_icon_glyph_size,
                rgb(if active { theme.accent } else { theme.text }),
            ),
            oxideterm_gpui_ui::button::IconButtonOptions {
                size: self.tokens.metrics.activity_icon_size,
                radius: oxideterm_gpui_ui::button::ButtonRadius::Md,
                has_background: active,
                background: active.then(|| self.settings_panel_background(theme.shell_active_bg())),
                border: active.then(|| rgb(theme.border)),
                hover_background: Some(rgb(theme.bg_hover)),
                idle_opacity: 1.0,
                ..oxideterm_gpui_ui::button::IconButtonOptions::compact(
                    self.tokens.metrics.activity_icon_size,
                )
            },
        );
        let button = if active {
            oxideterm_gpui_ui::theme_card_surface_shadow(button, &self.tokens)
        } else {
            button
        };

        button
            .id((
                "activity-plugin-icon",
                native_plugin_sidebar_activity_id(&panel),
            ))
            .role(gpui::Role::Button)
            .aria_label(tooltip.clone())
            .aria_toggled(if active {
                gpui::Toggled::True
            } else {
                gpui::Toggled::False
            })
            .relative()
            .mb(px(self.tokens.metrics.activity_icon_gap))
            .on_mouse_move(cx.listener({
                move |this, event: &MouseMoveEvent, _window, cx| {
                    this.queue_workspace_tooltip(
                        tooltip_id_for_move.clone(),
                        tooltip.clone(),
                        f32::from(event.position.x) + 12.0,
                        f32::from(event.position.y) + 16.0,
                        cx,
                    );
                }
            }))
            .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                if !*hovered {
                    this.clear_workspace_tooltip(&tooltip_id, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    let requested_panel_is_visible = !this.rails.left.collapsed()
                        && this.rails.section == SidebarSection::Extensions
                        && this
                            .plugin_manager_state(cx)
                            .active_sidebar_panel
                            .as_ref()
                            .is_some_and(|active_panel| active_panel == &selection);
                    if requested_panel_is_visible {
                        this.toggle_sidebar(cx);
                        cx.stop_propagation();
                        return;
                    }
                    // Mirrors Tauri's `sidebarActiveSection = "plugin:<id>:<panel>"`
                    // path: choosing a plugin panel switches only the sidebar
                    // content, while Plugin Manager remains a separate tab.
                    this.plugin_entity.update(cx, |plugins, _cx| {
                        plugins.select_sidebar_panel(selection.clone());
                    });
                    this.active_surface = ActiveSurface::Terminal;
                    this.set_sidebar_section(SidebarSection::Extensions, cx);
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }

    pub(in crate::workspace) fn render_plugin_activity_action_icon(
        &self,
        item: plugin_host::NativePluginRuntimeActivityBarItemContribution,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let tooltip_id = format!("activity-plugin-action-{}-{}", item.plugin_id, item.item_id);
        let tooltip_id_for_move = tooltip_id.clone();
        let tooltip = item.title.clone();
        let plugin_id = item.plugin_id.clone();
        let command = item.command.clone();
        let icon = LucideIcon::from_plugin_name(&item.icon);
        let button = oxideterm_gpui_ui::button::icon_button(
            &self.tokens,
            Self::render_lucide_icon(
                icon,
                self.tokens.metrics.activity_icon_glyph_size,
                rgb(theme.text),
            ),
            oxideterm_gpui_ui::button::IconButtonOptions {
                size: self.tokens.metrics.activity_icon_size,
                radius: oxideterm_gpui_ui::button::ButtonRadius::Md,
                hover_background: Some(rgb(theme.bg_hover)),
                idle_opacity: 1.0,
                ..oxideterm_gpui_ui::button::IconButtonOptions::compact(
                    self.tokens.metrics.activity_icon_size,
                )
            },
        );

        button
            .id((
                "activity-plugin-action",
                native_plugin_activity_bar_item_id(&item),
            ))
            .relative()
            .mb(px(self.tokens.metrics.activity_icon_gap))
            .on_mouse_move(
                cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                    this.queue_workspace_tooltip(
                        tooltip_id_for_move.clone(),
                        tooltip.clone(),
                        f32::from(event.position.x) + 12.0,
                        f32::from(event.position.y) + 16.0,
                        cx,
                    );
                }),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                if !*hovered {
                    this.clear_workspace_tooltip(&tooltip_id, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    // Action items invoke only the manifest-declared command
                    // associated with their host-owned runtime registration.
                    this.dispatch_native_plugin_command(plugin_id.clone(), command.clone(), cx);
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }

    pub(in crate::workspace) fn render_lucide_icon(
        icon: LucideIcon,
        size: f32,
        color: Rgba,
    ) -> AnyElement {
        svg()
            .path(icon.path())
            .size(px(size))
            .text_color(color)
            .into_any_element()
    }

    pub(in crate::workspace) fn render_animated_chevron(
        &self,
        id: impl Into<gpui::ElementId>,
        expanded: bool,
        size: f32,
        color: Rgba,
    ) -> AnyElement {
        // A single right-facing asset keeps state changes continuous instead
        // of swapping two unrelated SVG trees between renders.
        oxideterm_gpui_ui::motion::animated_chevron(
            &self.tokens,
            id,
            svg()
                .path(LucideIcon::ChevronRight.path())
                .size(px(size))
                .text_color(color),
            expanded,
        )
    }
}

pub(in crate::workspace) fn native_plugin_sidebar_activity_id(
    panel: &plugin_host::NativePluginRuntimeSidebarPanelContribution,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    panel.registration_id.hash(&mut hasher);
    panel.plugin_id.hash(&mut hasher);
    panel.panel_id.hash(&mut hasher);
    hasher.finish()
}

impl ShellHost for WorkspaceApp {
    fn request(&mut self, request: ShellRequest, window: &mut Window, cx: &mut Context<Self>) {
        match request {
            ShellRequest::CustomizeToolbar(area, position) => {
                if self.onboarding_disclaimer_locked() {
                    return;
                }
                self.prepare_modal_interaction_boundary(cx);
                self.close_terminal_command_overlays(cx);
                self.clear_all_workspace_tooltips(cx);
                let mut menu = ToolbarMenu::new(area, position);
                menu.allow_swap =
                    area != Area::Terminal && !self.settings_store.settings().sidebar_ui.zen_mode;
                menu.allow_hide = area == Area::Terminal;
                match area {
                    Area::Navigation => {
                        menu.navigation(|section| {
                            Some(self.activity_icon_tooltip(section).to_owned())
                        });
                        let contributions = self.plugin_entity.read(cx).registry().contributions();
                        let panels = contributions.runtime_sidebar_panels();
                        let actions = contributions.runtime_activity_bar_items();
                        if !panels.is_empty() || !actions.is_empty() {
                            menu.separator();
                        }
                        for panel in panels {
                            menu.add(
                                ToolbarMenu::plugin_id("panel", &panel.plugin_id, &panel.panel_id),
                                panel.title,
                            );
                        }
                        for item in actions {
                            menu.add(
                                ToolbarMenu::plugin_id("action", &item.plugin_id, &item.item_id),
                                item.title,
                            );
                        }
                    }
                    Area::Tools => oxideterm_gpui_host_tools::rail::menu_items(
                        |entry| match entry {
                            Some((id, label)) => menu.add(id, label),
                            None => menu.separator(),
                        },
                        &self.i18n,
                        true,
                        true,
                        self.settings_store.settings().sidebar_ui.group_host_tools,
                        &self.settings_store.settings().sidebar_ui.host_tools_layout,
                    ),
                    Area::Terminal => {
                        for (group_index, group) in
                            oxideterm_gpui_command_sender::toolbar::BarButton::MENU_GROUPS
                                .iter()
                                .enumerate()
                        {
                            if group_index > 0 {
                                menu.separator();
                            }
                            for &button in *group {
                                menu.add(button.id(), button.label(&self.i18n));
                            }
                        }
                    }
                }
                self.rails.toolbar_menu = Some(menu);
                cx.notify();
            }
            ShellRequest::ToolbarChoice(choice) => {
                if matches!(choice, Choice::SwapSides) {
                    self.rails.toolbar_menu = None;
                    self.swap_sidebars(cx);
                } else if matches!(choice, Choice::HideBar) {
                    self.rails.toolbar_menu = None;
                    self.toggle_terminal_command_bar(cx);
                } else if matches!(choice, Choice::Dismiss) {
                    self.rails.toolbar_menu = None;
                } else if let Some(menu) = &self.rails.toolbar_menu {
                    let close_after = menu.is_group_host_tools_toggle(choice);
                    menu.apply(choice, &mut self.settings_store.settings_mut().sidebar_ui);
                    if close_after {
                        self.rails.toolbar_menu = None;
                    }
                    self.persist_sidebar_settings_store(cx);
                    App::notify(cx, self.terminal_command_sender.entity_id());
                }
                cx.notify();
            }
            ShellRequest::ExitZen => self.toggle_zen_mode(cx),
            ShellRequest::HoverZenStrip(hovered) => self.set_zen_exit_hot_zone_hovered(hovered, cx),
            ShellRequest::HoverZenPill(hovered) => self.set_zen_exit_pill_hovered(hovered, cx),
            ShellRequest::DragResize(x) => self.drag_rail_resize(x, window, cx),
            ShellRequest::EndResize => self.finish_rail_resize(cx),
            ShellRequest::Select(section) => {
                if section == SidebarSection::Settings {
                    self.open_settings(window, cx);
                } else if matches!(section, SidebarSection::Terminal | SidebarSection::Runtime) {
                    self.open_connection_runtime_tab(
                        ConnectionRuntimeSection::Overview,
                        window,
                        cx,
                    );
                } else if section == SidebarSection::Network {
                    self.open_topology_tab(window, cx);
                } else if section == SidebarSection::Workspace {
                    if !self.detached_local_terminals.is_empty() {
                        let open = !self.detached_local_terminals_popover_open;
                        // Run outside-click cleanup before opening, since it also closes this list.
                        self.dismiss_workspace_overlays_and_blur_inputs(window, cx);
                        self.prepare_modal_interaction_boundary(cx);
                        self.detached_local_terminals_popover_open = open;
                        cx.stop_propagation();
                        cx.notify();
                    } else {
                        if self.create_local_terminal_tab(window, cx).is_ok() {
                            self.dismiss_sidebar_overlay(cx);
                        }
                    }
                } else if section == SidebarSection::Files {
                    self.open_file_manager_tab(window, cx);
                } else if section == SidebarSection::Notifications {
                    self.open_notification_center_tab(window, cx);
                } else if section == SidebarSection::Assistant {
                    let _ = self.toggle_ai_sidebar(cx);
                } else if section == SidebarSection::Knowledge {
                    self.open_knowledge_workspace_tab(window, cx);
                } else if section == SidebarSection::HostTools {
                    let _ = self.toggle_context_sidebar_panel(ContextSidebarPanel::HostTools, cx);
                } else if section == SidebarSection::CloudSync {
                    self.open_cloud_sync_tab(window, cx);
                } else if section == SidebarSection::Extensions {
                    self.open_plugin_manager_tab(window, cx);
                } else if section == SidebarSection::Connections {
                    // While the Session Manager already lives in a tab the
                    // icon is inert; the tab's context menu owns switching
                    // back to the sidebar form.
                    if !self
                        .tabs(cx)
                        .iter()
                        .any(|tab| tab.kind == TabKind::SessionManager)
                    {
                        self.active_surface = ActiveSurface::Terminal;
                        self.toggle_sidebar_section(section, cx);
                    }
                } else {
                    self.active_surface = ActiveSurface::Terminal;
                    self.toggle_sidebar_section(section, cx);
                }
                if matches!(
                    section,
                    SidebarSection::Settings
                        | SidebarSection::Notifications
                        | SidebarSection::Terminal
                        | SidebarSection::Runtime
                        | SidebarSection::Network
                        | SidebarSection::Files
                        | SidebarSection::Knowledge
                        | SidebarSection::CloudSync
                        | SidebarSection::Extensions
                ) {
                    self.dismiss_sidebar_overlay(cx);
                }
            }
            ShellRequest::Toggle(side) => self.toggle_whole_sidebar(side, cx),
            ShellRequest::TogglePanel(side) => match side {
                RailSide::Left => self.toggle_sidebar(cx),
                RailSide::Right => {
                    let panel = if self.rails.context_panel == ContextSidebarPanel::Assistant
                        && !self.settings_store.settings().ai.enabled
                    {
                        ContextSidebarPanel::HostTools
                    } else {
                        self.rails.context_panel
                    };
                    let _ = self.toggle_context_sidebar_panel(panel, cx);
                }
            },
            ShellRequest::DismissOverlay => {
                self.dismiss_sidebar_overlay(cx);
            }
            ShellRequest::ToggleFloating => {
                if !self.settings_store.settings().sidebar_ui.zen_mode
                    && !self.onboarding_disclaimer_locked()
                {
                    self.rails.toggle_floating(&self.tokens);
                    App::notify(cx, self.active_sessions.panel.entity_id());
                    App::notify(cx, self.ai.state.entity_id());
                    App::notify(cx, self.ai.transcript.entity_id());
                    self.sidebar_visibility_changed(RailSide::Left, cx);
                    self.sidebar_visibility_changed(RailSide::Right, cx);
                    self.persist_sidebar_settings(cx);
                    cx.notify();
                }
            }
            ShellRequest::Pin(side) => {
                if !self.settings_store.settings().sidebar_ui.zen_mode {
                    let was_collapsed = self.rails.rail(side).collapsed();
                    self.rails.rail_mut(side).toggle_pin(&self.tokens);
                    match side {
                        RailSide::Left => {
                            App::notify(cx, self.active_sessions.panel.entity_id());
                        }
                        RailSide::Right => {
                            App::notify(cx, self.ai.state.entity_id());
                            App::notify(cx, self.ai.transcript.entity_id());
                        }
                    }
                    if was_collapsed != self.rails.rail(side).collapsed() {
                        self.sidebar_visibility_changed(side, cx);
                    }
                    self.persist_sidebar_settings(cx);
                    cx.notify();
                }
            }
            ShellRequest::BeginResize(side) => self.start_rail_resize(side, cx),
            ShellRequest::ShowToggleHint(side, label, position) => {
                self.queue_workspace_tooltip(
                    side.toggle_id(),
                    label,
                    f32::from(position.x) + 12.0,
                    f32::from(position.y) + 16.0,
                    cx,
                );
            }
            ShellRequest::HideToggleHint(side) => {
                self.clear_workspace_tooltip(side.toggle_id(), cx)
            }
        }
    }
}

pub(in crate::workspace) fn native_plugin_activity_bar_item_id(
    item: &plugin_host::NativePluginRuntimeActivityBarItemContribution,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    item.registration_id.hash(&mut hasher);
    item.plugin_id.hash(&mut hasher);
    item.item_id.hash(&mut hasher);
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::session_manager::tests::isolated_workspace_fixture;

    #[gpui::test]
    fn sidebar_switches_in_restored_zen_leave_the_normal_layout_intact(
        cx: &mut gpui::TestAppContext,
    ) {
        let Some(_dir) = isolated_workspace_fixture(cx, "OXIDETERM_SIDEBAR_ZEN_DIR") else {
            return;
        };
        cx.executor().allow_parking();
        let mut settings = SettingsStore::load_from_path(default_settings_path()).unwrap();
        let prefs = settings.settings_mut();
        prefs.onboarding_completed = true;
        prefs.ssh_config.auto_load_hosts = false;
        prefs.appearance.zen_mode_keep_tabbar = true;
        prefs.sidebar_ui.zen_mode = true;
        prefs.sidebar_ui.width = 315;
        prefs.sidebar_ui.navigation_hidden = true;
        prefs.sidebar_ui.collapsed = false;
        settings.save().unwrap();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let ws = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(ws, window, cx)
        });
        let ws = shell.read_with(cx, |shell, _| shell.session_entity());
        cx.update(|w, cx| w.draw(cx).clear(cx));
        let center = cx.debug_bounds("workspace-main-content").unwrap();
        let left = cx.debug_bounds("activity-sidebar-toggle").unwrap();
        let right = cx.debug_bounds("context-sidebar-toggle").unwrap();
        assert!(cx.debug_bounds("local-terminal-activity").is_none());
        cx.simulate_click(left.center(), gpui::Modifiers::default());
        cx.update(|w, cx| w.draw(cx).clear(cx));
        assert_eq!(cx.debug_bounds("workspace-main-content"), Some(center));
        let floating = cx.debug_bounds("workspace-sidebar-overlay").unwrap();
        assert_eq!(floating.top(), center.top());
        assert_eq!(floating.size.width, px(315.));
        assert!(cx.debug_bounds("sidebar-floating-toggle").is_none());
        cx.simulate_click(right.center(), gpui::Modifiers::default());
        cx.update(|w, cx| w.draw(cx).clear(cx));
        assert_eq!(
            cx.debug_bounds("workspace-sidebar-overlay")
                .unwrap()
                .right(),
            center.right()
        );
        ws.read_with(cx, |ws, _| {
            assert!(ws.rails.left.overlay_open() && ws.rails.right.overlay_open());
        });
        let exit = cx.debug_bounds("zen-exit-tabbar-button").unwrap();
        cx.simulate_click(exit.center(), gpui::Modifiers::default());
        cx.update(|w, cx| w.draw(cx).clear(cx));
        assert!(cx.debug_bounds("workspace-sidebar-overlay").is_none());
        assert!(cx.debug_bounds("local-terminal-activity").is_none());
        let persisted = SettingsStore::load_from_path(default_settings_path()).unwrap();
        let ui = &persisted.settings().sidebar_ui;
        assert!(!ui.zen_mode && ui.navigation_hidden && !ui.collapsed);
        assert_eq!(ui.width, 315);
        let switch = cx.debug_bounds("activity-sidebar-toggle").unwrap();
        cx.simulate_click(switch.center(), gpui::Modifiers::default());
        cx.update(|w, cx| w.draw(cx).clear(cx));
        let float_btn = cx.debug_bounds("sidebar-floating-toggle").unwrap();
        cx.simulate_click(float_btn.center(), gpui::Modifiers::default());
        cx.update(|w, cx| w.draw(cx).clear(cx));
        ws.read_with(cx, |ws, _| {
            assert!(ws.rails.floating());
            assert_eq!(ws.rails.overlay(), None);
        });
        let left_toggle = cx.debug_bounds("activity-sidebar-toggle").unwrap();
        cx.simulate_click(left_toggle.center(), gpui::Modifiers::default());
        cx.update(|w, cx| w.draw(cx).clear(cx));
        ws.read_with(cx, |ws, _| {
            assert_eq!(ws.rails.overlay(), Some(RailSide::Left))
        });
        let origin = ws.read_with(cx, |ws, _| ws.manual_sidebar_origin());
        cx.simulate_keystrokes("escape");
        ws.read_with(cx, |ws, _| assert_eq!(ws.rails.overlay(), None));
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.toggle_whole_sidebar(RailSide::Left, cx);
                let node = NodeId::new("fixture");
                ws.maybe_open_sftp_after_terminal_open(
                    origin,
                    &node,
                    TerminalSessionId(1),
                    false,
                    window,
                    cx,
                );
                assert_eq!(ws.rails.overlay(), Some(RailSide::Left));
                ws.maybe_open_sftp_after_terminal_open(
                    ws.manual_sidebar_origin(),
                    &node,
                    TerminalSessionId(2),
                    false,
                    window,
                    cx,
                );
                assert_eq!(ws.rails.overlay(), None);
                ws.toggle_zen_mode(cx);
            })
        });
        // Unlike a simulated click, a direct update leaves the layout write queued.
        cx.run_until_parked();
        let persisted = SettingsStore::load_from_path(default_settings_path()).unwrap();
        assert!(persisted.settings().sidebar_ui.zen_mode);
        assert!(persisted.settings().sidebar_ui.navigation_floating);
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.settings_store
                    .settings_mut()
                    .appearance
                    .zen_mode_keep_tabbar = false;
                cx.notify();
            });
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("activity-sidebar-toggle").is_none());
        let zone = cx.debug_bounds("zen-exit-hot-zone").unwrap();
        cx.simulate_mouse_move(zone.center(), None, gpui::Modifiers::default());
        cx.update(|w, cx| w.draw(cx).clear(cx));
        assert!(cx.debug_bounds("workspace-sidebar-overlay").is_none());
        let switch = cx.debug_bounds("activity-sidebar-toggle").unwrap();
        cx.simulate_click(switch.center(), gpui::Modifiers::default());
        cx.update(|w, cx| w.draw(cx).clear(cx));
        assert_eq!(
            cx.debug_bounds("workspace-sidebar-overlay").unwrap().top(),
            cx.debug_bounds("workspace-main-content").unwrap().top()
        );
    }

    #[gpui::test]
    fn welcome_and_settings_clicks_dismiss_only_the_sidebar_and_activate_the_control(
        cx: &mut gpui::TestAppContext,
    ) {
        use oxideterm_settings_model::TerminalSettingsPage;

        let Some(_dir) = isolated_workspace_fixture(cx, "OXIDETERM_SIDEBAR_PAGE_CLICK_DIR") else {
            return;
        };
        cx.executor().allow_parking();
        let mut settings = SettingsStore::load_from_path(default_settings_path()).unwrap();
        let prefs = settings.settings_mut();
        prefs.onboarding_completed = true;
        prefs.ssh_config.auto_load_hosts = false;
        prefs.sidebar_ui.navigation_floating = true;
        prefs.sidebar_ui.tools_floating = true;
        settings.save().unwrap();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let ws = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(ws, window, cx)
        });
        let ws = shell.read_with(cx, |shell, _| shell.session_entity());
        cx.simulate_resize(gpui::size(px(1400.), px(900.)));
        cx.update(|w, cx| w.draw(cx).clear(cx));
        ws.read_with(cx, |ws, cx| assert!(ws.active_content_tab(cx).is_none()));
        let left = cx.debug_bounds("activity-sidebar-toggle").unwrap();
        cx.simulate_click(left.center(), gpui::Modifiers::default());
        cx.update(|w, cx| w.draw(cx).clear(cx));
        let overlay = cx.debug_bounds("workspace-sidebar-overlay").unwrap();
        cx.simulate_click(overlay.center(), gpui::Modifiers::default());
        ws.read_with(cx, |ws, _| {
            assert_eq!(ws.rails.overlay(), Some(RailSide::Left))
        });
        let main = cx.debug_bounds("workspace-main-content").unwrap();
        let blank = main.bottom_right() - gpui::point(px(24.), px(24.));
        cx.simulate_click(blank, gpui::Modifiers::default());
        ws.read_with(cx, |ws, _| assert_eq!(ws.rails.overlay(), None));

        ws.update_in(cx, |ws, window, cx| {
            ws.settings_workspace.update(cx, |settings, cx| {
                settings.set_active_tab(SettingsTab::Terminal, cx);
                settings.set_terminal_page(TerminalSettingsPage::Display, cx);
            });
            ws.open_settings(window, cx);
            ws.sync_settings_section_list_state(cx);
        });
        cx.run_until_parked();
        cx.update(|w, cx| w.draw(cx).clear(cx));
        let right = cx.debug_bounds("context-sidebar-toggle").unwrap();
        cx.simulate_click(right.center(), gpui::Modifiers::default());
        cx.update(|w, cx| w.draw(cx).clear(cx));
        let input = cx
            .debug_bounds(TerminalSettingsPage::Input.label_key())
            .unwrap();
        let overlay = cx.debug_bounds("workspace-sidebar-overlay").unwrap();
        assert!(input.right() < overlay.left());
        cx.simulate_click(input.center(), gpui::Modifiers::default());
        ws.read_with(cx, |ws, cx| {
            assert_eq!(ws.rails.overlay(), None);
            assert_eq!(
                ws.settings_workspace
                    .read(cx)
                    .route_snapshot()
                    .terminal_page,
                TerminalSettingsPage::Input
            );
        });
    }

    #[gpui::test]
    fn local_terminal_activity_reopens_and_restores_only_background_sessions(
        cx: &mut gpui::TestAppContext,
    ) {
        let Some(_dir) = isolated_workspace_fixture(cx, "OXIDETERM_LOCAL_ACTIVITY_DIR") else {
            return;
        };
        cx.executor().allow_parking();
        let mut settings = SettingsStore::load_from_path(default_settings_path()).unwrap();
        settings.settings_mut().onboarding_completed = true;
        settings.settings_mut().ssh_config.auto_load_hosts = false;
        settings.save().unwrap();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let ws = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(ws, window, cx)
        });
        let ws = shell.read_with(cx, |shell, _| shell.session_entity());
        let section = SidebarSection::Workspace;
        let (foreground, (id, background)) = cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                #[cfg(unix)]
                let shell = oxideterm_terminal::ShellInfo::new("fixture", "Fixture", "/bin/sh");
                #[cfg(windows)]
                let shell = oxideterm_terminal::ShellInfo::new("fixture", "Fixture", "cmd.exe")
                    .with_args(vec!["/D".into(), "/Q".into()]);
                let config = LocalPtyConfig {
                    shell: Some(shell),
                    load_profile: false,
                    ..Default::default()
                };
                let (_, foreground) = ws
                    .create_local_terminal_tab_with_owned_session(
                        config.clone(),
                        "front".into(),
                        window,
                        cx,
                    )
                    .unwrap();
                let background = ws
                    .create_local_terminal_tab_with_owned_session(config, "back".into(), window, cx)
                    .unwrap();
                assert_eq!(ws.activity_icon_badge_count(section), 0);
                ws.detach_active_local_terminal_from_palette(window, cx);
                assert_eq!(ws.activity_icon_badge_count(section), 1);
                assert_eq!(
                    ws.activity_icon_tooltip(section),
                    ws.i18n.t("local_shell.background.title")
                );
                (foreground, background)
            })
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.update(|_, cx| {
            ws.update(cx, |ws, cx| {
                ws.push_notification_entry(
                    WorkspaceNotificationKind::Connection,
                    WorkspaceNotificationSeverity::Info,
                    "first",
                    None,
                    WorkspaceNotificationScope::Global,
                    None,
                );
                ws.notification_center.notifications.dnd_enabled = true;
                cx.notify();
            })
        });
        // Classic pinned rail toggle collapses/expands the drawer while keeping icons visible.
        assert!(cx.debug_bounds("activity-sidebar-toggle").is_none());
        let panel_toggle = cx.debug_bounds("activity-rail-panel-toggle").unwrap();
        cx.simulate_click(panel_toggle.center(), gpui::Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("local-terminal-activity").is_some());
        cx.simulate_click(panel_toggle.center(), gpui::Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        // Hiding the whole sidebar moves the toggle (with attention dot) into the top titlebar.
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| ws.toggle_whole_sidebar(RailSide::Left, cx));
            window.draw(cx).clear(cx);
        });
        assert_eq!(
            cx.debug_bounds("navigation-attention").unwrap().size.width,
            px(6.)
        );
        assert!(cx.debug_bounds("local-terminal-activity").is_none());
        let toggle = cx.debug_bounds("activity-sidebar-toggle").unwrap();
        cx.simulate_click(toggle.center(), gpui::Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("navigation-attention").is_none());
        assert!(cx.debug_bounds("activity-sidebar-toggle").is_none());
        let trigger = cx.debug_bounds("local-terminal-activity").unwrap();
        // The space below the trigger is outside the list and has no action of its own.
        let gap = ws.read_with(cx, |ws, _| ws.tokens.metrics.activity_icon_gap);
        let outside = trigger.bottom_center() + gpui::point(px(0.), px(gap / 2.));
        cx.simulate_click(outside, gpui::Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("restore-local-terminal").is_none());
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                let sender_id = ws.terminal_command_sender.read(cx).active_document_id();
                ws.focus_terminal_command_sender_input(sender_id, window, cx);
                ws.terminal_recording_menu_open = true;
                assert!(ws.terminal_command_sender.read(cx).compact_focused());
            });
            window.draw(cx).clear(cx);
        });
        cx.simulate_click(trigger.center(), gpui::Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let restore = cx.debug_bounds("restore-local-terminal").unwrap();
        ws.read_with(cx, |ws, cx| {
            assert!(!ws.terminal_recording_menu_open);
            assert!(!ws.terminal_command_sender.read(cx).compact_focused());
        });
        cx.simulate_click(restore.center(), gpui::Modifiers::default());
        ws.read_with(cx, |ws, cx| {
            assert_eq!(ws.active_terminal_session_id(cx), Some(id));
            assert_eq!(ws.activity_icon_badge_count(section), 0);
            assert_eq!(
                ws.activity_icon_tooltip(section),
                ws.i18n.t("sidebar.actions.new_local_terminal")
            );
        });
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.toggle_whole_sidebar(RailSide::Left, cx);
                assert!(!ws.shell_environment(window, cx).attention[0]);
                ws.notification_center.notifications.dnd_enabled = false;
                assert!(ws.shell_environment(window, cx).attention[0]);
                ws.notification_center.active_view = WorkspaceActivityView::Notifications;
                ws.open_notification_center_tab(window, cx);
                ws.push_notification_entry(
                    WorkspaceNotificationKind::Connection,
                    WorkspaceNotificationSeverity::Info,
                    "second",
                    None,
                    WorkspaceNotificationScope::Global,
                    None,
                );
                assert_eq!(
                    ws.activity_icon_badge_count(SidebarSection::Notifications),
                    1
                );
                ws.open_notification_center_tab(window, cx);
                assert!(!ws.shell_environment(window, cx).attention[0]);
                ws.focus_terminal_session(id, window, cx);
                let tab = ws.tab_host.read(cx).active_tab_id().unwrap();
                assert!(
                    ws.tab_host
                        .update(cx, |host, _| host.move_to_other_group(tab))
                );
                ws.set_active_tab(tab, window, cx);
                ws.settings_store
                    .settings_mut()
                    .appearance
                    .zen_mode_keep_tabbar = true;
                ws.toggle_zen_mode(cx);
                ws.toggle_whole_sidebar(RailSide::Left, cx);
            })
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let main = cx.debug_bounds("workspace-main-content").unwrap();
        let floating = cx.debug_bounds("workspace-sidebar-overlay").unwrap();
        ws.read_with(cx, |ws, _| {
            assert_eq!(
                floating.top(),
                main.top() + px(ws.tokens.metrics.tabbar_height)
            )
        });
        let mut target = main.center();
        target.x = main.right() - px(60.);
        cx.simulate_click(target, gpui::Modifiers::default());
        ws.read_with(cx, |ws, cx| {
            assert_eq!(ws.rails.overlay(), None);
            assert_eq!(ws.active_terminal_session_id(cx), Some(id));
        });
        // The same pane in a separate window must receive its first press,
        // even when the main window has an open drawer.
        let tab = ws.update_in(cx, |ws, window, cx| {
            let tab = ws.tab_host.read(cx).active_tab_id().unwrap();
            ws.detach_tab_to_window(tab, None, window, cx);
            tab
        });
        cx.run_until_parked();
        let handle = ws.update(cx, |ws, cx| {
            ws.toggle_whole_sidebar(RailSide::Left, cx);
            ws.tab_host.read(cx).detached_window_handle(tab).unwrap()
        });
        let mut detached = gpui::VisualTestContext::from_window(handle, cx);
        detached.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.activate_window();
        });
        // The first draw mounts the pane; its viewport is delivered on the next frame.
        detached.update(|window, cx| window.draw(cx).clear(cx));
        let point = detached.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
            window.viewport_size().center()
        });
        detached.simulate_mouse_down(point, MouseButton::Right, gpui::Modifiers::default());
        detached.simulate_mouse_up(point, MouseButton::Right, gpui::Modifiers::default());
        detached.update(|window, cx| window.draw(cx).clear(cx));
        assert!(detached.debug_bounds("terminal-context-menu").is_some());
        ws.read_with(&detached, |ws, _| {
            assert_eq!(ws.rails.overlay(), Some(RailSide::Left));
        });
        foreground.lock().shutdown();
        background.lock().shutdown();
    }
}
