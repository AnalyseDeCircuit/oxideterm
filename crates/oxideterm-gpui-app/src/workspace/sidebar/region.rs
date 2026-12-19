use super::*;

const EMBEDDED_SFTP_SPLIT_HANDLE_SIZE: f32 = 7.0;
const EMBEDDED_SFTP_SPLIT_LINE_SIZE: f32 = 1.0;
const EMBEDDED_SFTP_SPLIT_HOVER_ALPHA: u32 = 0x1f;

pub(in crate::workspace) fn context_sidebar_frame_chrome(
    total_width: f32,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id("context-right-sidebar-frame")
        .relative()
        .flex_none()
        .w(px(total_width))
        .h_full()
        .min_w_0()
        .flex()
        .flex_row()
}

pub(in crate::workspace) fn context_sidebar_region_chrome() -> gpui::Div {
    div().relative().flex_1().min_w(px(0.0)).h_full().min_h_0()
}

impl WorkspaceApp {
    pub(in crate::workspace) fn render_sidebar_region(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .relative()
            .w(px(self.sidebar_panel_width()))
            .h_full()
            .child(self.render_sidebar(window, cx))
            .into_any_element()
    }

    pub(in crate::workspace) fn render_context_right_sidebar_frame(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        context_sidebar_frame_chrome(self.rails.right.width())
            .child(self.render_context_right_sidebar_region(cx))
            .into_any_element()
    }

    pub(in crate::workspace) fn render_context_right_sidebar_region(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let (title_key, title_role, icon) = match self.rails.context_panel {
            ContextSidebarPanel::Assistant => {
                ("sidebar.panels.ai", "assistant", LucideIcon::Sparkles)
            }
            ContextSidebarPanel::HostTools => {
                let tool = self.host_tools.read(cx).active_tool();
                (tool.label_key(), "host-tools", tool.icon())
            }
        };
        let region = context_sidebar_region_chrome()
            .child(
                div()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .when_some(
                        oxideterm_gpui_ui::in_app_frosted_glass_blur(16.0),
                        |region, radius| region.backdrop_blur(radius),
                    )
                    .child(
                        self.sidebar_placement_menu_target(cx)
                            .w_full()
                            .min_w_0()
                            // The context sidebar header sits beside the main
                            // tabbar, so keep both chrome rows exactly aligned.
                            .h(px(self.tokens.metrics.tabbar_height))
                            .flex()
                            .flex_row()
                            .items_center()
                            .px_3()
                            // Match the center tab bar's chrome opacity instead
                            // of inheriting the more transparent sidebar body.
                            .bg(self.workspace_chrome_background(theme.shell_bg()))
                            // The context-sidebar titlebar is fixed chrome.
                            // Give it its own hitbox so wheel/drag events
                            // cannot fall through to a scrollable tool body.
                            .occlude()
                            .border_b_1()
                            .border_color(self.workspace_chrome_divider())
                            .child(self.render_context_sidebar_panel_title(
                                title_key, title_role, icon, cx,
                            ))
                            .when(
                                self.rails.context_panel == ContextSidebarPanel::HostTools,
                                |header| {
                                    header.children(oxideterm_gpui_host_tools::render_host_tool_monitoring_toggle(
                                        self.host_tools.read(cx).active_tool(),
                                        &self.settings_store.settings().host_tools,
                                        &self.tokens,
                                    ))
                                },
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            // Keep the sidebar tint below the titlebar so the
                            // translucent chrome is composited exactly once.
                            .bg(self.workspace_sidebar_background(theme.shell_bg()))
                            .child({
                                let content = match self.rails.context_panel {
                                    ContextSidebarPanel::Assistant => {
                                        self.ai.transcript.clone().into_any_element()
                                    }
                                    ContextSidebarPanel::HostTools => {
                                        self.host_tools_panel.clone().into_any_element()
                                    }
                                };
                                // Content refreshes and virtual-list remounts are not panel
                                // entrances. The frame owns explicit open/close motion.
                                div().size_full().child(content)
                            }),
                    ),
            )
            .into_any_element();
        if self.window_background_preferences().is_some()
            || oxideterm_gpui_ui::in_app_frosted_glass_enabled()
        {
            oxideterm_gpui_ui::surface::tab_surface(&self.tokens, region)
        } else {
            region
        }
    }

    pub(in crate::workspace) fn render_context_sidebar_panel_title(
        &self,
        title_key: &'static str,
        title_role: &'static str,
        icon: LucideIcon,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        self.render_window_drag_content_region(
            "context-sidebar-titlebar-title",
            div()
                .w_full()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .items_center()
                .gap(px(self.tokens.spacing.two))
                .child(Self::render_lucide_icon(
                    icon,
                    self.tokens.metrics.tab_icon_size,
                    rgb(theme.text_secondary),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(self.tokens.metrics.titlebar_label_font_size))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(theme.text))
                        .child(self.render_display_text_with_role(
                            SelectableTextRole::NonSelectable,
                            "context-sidebar-title",
                            title_role,
                            self.i18n.t(title_key),
                            theme.text,
                            cx,
                        )),
                )
                .into_any_element(),
            cx,
        )
    }

    pub(in crate::workspace) fn render_sidebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let panel_section = self.effective_sidebar_panel_section();
        let transition_gen = self.rails.section_transition(panel_section);
        let sidebar_content = self.render_sidebar_content(window, cx);
        let header = self.render_sidebar_header(cx);
        let search = match panel_section {
            SidebarSection::Sessions
                if self
                    .disclosure_motions
                    .retained("session-search", self.session_search_open) =>
            {
                Some(session_view::search(
                    &self.tokens,
                    &self.disclosure_motions,
                    "session-search",
                    self.render_session_search_input(cx),
                ))
            }
            SidebarSection::Connections
                if self.disclosure_motions.retained(
                    "session-manager-search",
                    self.connections
                        .session_manager
                        .read(cx)
                        .sidebar_search_open,
                ) =>
            {
                Some(session_view::search(
                    &self.tokens,
                    &self.disclosure_motions,
                    "session-manager-search",
                    self.render_session_manager_search_input(cx),
                ))
            }
            _ => None,
        };
        let footer = (panel_section == SidebarSection::Sessions)
            .then(|| self.render_active_sessions_footer(cx));
        let sidebar = session_view::panel(
            &self.tokens,
            transition_gen,
            self.workspace_sidebar_background(theme.shell_bg()),
            oxideterm_gpui_ui::in_app_frosted_glass_blur(16.0),
            header,
            search,
            sidebar_content,
            footer,
        );
        if self.window_background_preferences().is_some()
            || oxideterm_gpui_ui::in_app_frosted_glass_enabled()
        {
            oxideterm_gpui_ui::surface::tab_surface(&self.tokens, sidebar)
        } else {
            sidebar
        }
    }

    pub(in crate::workspace) fn render_sidebar_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.tokens.ui;
        let panel_section = self.effective_sidebar_panel_section();
        let plugin_panel_title = (panel_section == SidebarSection::Extensions)
            .then(|| {
                self.plugin_manager_state(cx)
                    .active_sidebar_panel
                    .as_ref()
                    .and_then(|selection| {
                        self.plugin_entity
                            .read(cx)
                            .registry()
                            .contributions()
                            .runtime_sidebar_panels()
                            .into_iter()
                            .find(|panel| {
                                panel.plugin_id == selection.plugin_id
                                    && panel.panel_id == selection.panel_id
                            })
                            .map(|panel| panel.title)
                    })
            })
            .flatten();
        let title_key = match panel_section {
            SidebarSection::Forwards => "forwards.table.title",
            SidebarSection::Extensions => "sidebar.panels.plugins",
            SidebarSection::CloudSync => "plugin.cloud_sync.panel_title",
            SidebarSection::Notifications => "sidebar.panels.event_log",
            SidebarSection::Connections => "sidebar.panels.connections_header",
            _ => "sidebar.panels.sessions_header",
        };
        let title = plugin_panel_title.unwrap_or_else(|| self.i18n.t(title_key));
        let transition_gen = self.rails.section_transition(panel_section);
        // Native title text must not start a selection inside the window drag region.
        let title = self.render_display_text_with_role(
            SelectableTextRole::NonSelectable,
            "sidebar-header-title",
            title_key,
            title,
            theme.text_muted,
            cx,
        );
        let title_element = session_view::header_title(&self.tokens, transition_gen, title);
        let title_region = self.render_window_drag_content_region(
            "sidebar-header-title-drag-region",
            title_element,
            cx,
        );
        let mut header = session_view::header(
            &self.tokens,
            self.sidebar_placement_menu_target(cx),
            title_region,
            self.workspace_chrome_background(theme.shell_bg()),
            self.workspace_chrome_divider(),
        )
        .when(
            matches!(
                panel_section,
                SidebarSection::Sessions | SidebarSection::Connections
            ),
            |header| {
                header.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(
                        move |this, event: &MouseDownEvent, _, cx| match panel_section {
                            SidebarSection::Sessions => {
                                this.open_active_session_context_menu(event.position, cx);
                            }
                            SidebarSection::Connections => {
                                this.connections.session_manager.update(cx, |manager, cx| {
                                    manager.open_root_context_menu(
                                        f32::from(event.position.x),
                                        f32::from(event.position.y),
                                        cx,
                                    );
                                });
                                cx.stop_propagation();
                            }
                            _ => {}
                        },
                    ),
                )
            },
        );
        if panel_section == SidebarSection::Sessions {
            use session_view::HeaderAction::*;
            let workspace = cx.entity();
            header = header.child(
                session_view::HeaderActions {
                    search_open: self.session_search_open,
                    sort_open: self.session_sort_menu_open,
                    host_view: self.active_session_sidebar_view_mode
                        == ActiveSessionSidebarViewMode::Host,
                    can_create: true,
                }
                .render(
                    &self.tokens,
                    transition_gen,
                    |button| {
                        let action = button.action;
                        self.workspace_tooltip_icon_button(
                            button.icon,
                            button.size,
                            button.color,
                            button.options,
                            self.i18n.t(button.label_key),
                            match action {
                                Search => "session-search",
                                Sort => "session-sort",
                                View | New => "sidebar-action",
                            },
                            false,
                            cx.listener(move |this, _, window, cx| {
                                match action {
                                    Search => {
                                        this.prepare_modal_interaction_boundary(cx);
                                        this.session_search_open = !this.session_search_open;
                                        this.begin_disclosure_motion(
                                            "session-search".into(),
                                            this.session_search_open,
                                            cx,
                                        );
                                        this.clear_ime_selection();
                                        if this.session_search_open {
                                            this.selected_ime_target =
                                                Some(ime::WorkspaceImeTarget::ActiveSessionSearch);
                                            window.focus(&this.focus_handle, cx);
                                            this.show_active_input_caret(cx);
                                        } else {
                                            this.session_search_query.clear();
                                        }
                                        cx.notify();
                                    }
                                    Sort => {
                                        let open = !this.session_sort_menu_open;
                                        this.prepare_modal_interaction_boundary(cx);
                                        this.session_sort_menu_open = open;
                                        window.focus(&this.focus_handle, cx);
                                        cx.notify();
                                    }
                                    View => this.toggle_active_session_sidebar_view(cx),
                                    New => this.open_new_connection_form(window, cx),
                                }
                                cx.stop_propagation();
                            }),
                            cx.entity(),
                        )
                    },
                    move |anchor, window, cx| {
                        window.defer(cx, move |_, cx| {
                            workspace.update(cx, |this, cx| this.update_select_anchor(anchor, cx));
                        })
                    },
                ),
            );
        }
        if panel_section == SidebarSection::Connections {
            let workspace = cx.entity();
            // Match the tab form's sort trigger, which reflects the current
            // sort direction instead of a static glyph.
            let sort_direction = self.connections.session_manager.read(cx).sort_direction;
            let sort_action = self.render_sidebar_action(
                sort_direction.icon(),
                SidebarActionKind::ToggleSessionSort,
                cx,
            );
            let actions = div()
                .flex()
                .items_center()
                .child(self.connections.session_manager_sidebar_search_button())
                .child(
                    div()
                        .id("sidebar-session-manager-sort")
                        .child(select_anchor_probe(
                            SelectAnchorId::SessionManagerSidebarSort,
                            sort_action,
                            move |anchor, _window, cx| {
                                let _ = workspace.update(cx, |this, cx| {
                                    this.update_select_anchor(anchor, cx);
                                });
                            },
                        )),
                )
                .child(self.render_sidebar_action(
                    LucideIcon::ListChecks,
                    SidebarActionKind::ToggleSessionMultiSelect,
                    cx,
                ))
                .child(self.render_sidebar_action(
                    LucideIcon::ExternalLink,
                    SidebarActionKind::OpenSessionManagerTab,
                    cx,
                ))
                .child(self.render_sidebar_action(
                    LucideIcon::Plus,
                    SidebarActionKind::NewConnection,
                    cx,
                ));
            header = header.child(if let Some(transition_gen) = transition_gen {
                oxideterm_gpui_ui::motion::fade_in(
                    &self.tokens,
                    ("sidebar-header-actions", transition_gen as usize),
                    actions,
                    oxideterm_gpui_ui::motion::MotionDuration::Micro,
                )
            } else {
                actions.into_any_element()
            });
        }
        header.into_any_element()
    }

    pub(in crate::workspace) fn render_sidebar_action(
        &self,
        icon: LucideIcon,
        action: SidebarActionKind,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let label = match action {
            SidebarActionKind::NewConnection => self.i18n.t("sidebar.tooltips.new_connection"),
            SidebarActionKind::OpenSessionManagerTab => self.i18n.t("sidebar.tooltips.open_in_tab"),
            SidebarActionKind::ToggleSessionSort => self.i18n.t("sidebar.tooltips.sort"),
            SidebarActionKind::ToggleSessionMultiSelect => {
                if self
                    .connections
                    .session_manager
                    .read(cx)
                    .is_multi_select_active()
                {
                    self.i18n.t("sessionManager.batch.done")
                } else {
                    self.i18n.t("sessionManager.batch.select")
                }
            }
        };

        let sort_active = action == SidebarActionKind::ToggleSessionSort
            && self.connections.session_manager.read(cx).sidebar_sort_open;
        let multi_select_active = action == SidebarActionKind::ToggleSessionMultiSelect
            && self
                .connections
                .session_manager
                .read(cx)
                .is_multi_select_active();
        let active = sort_active || multi_select_active;
        let icon_color = if active {
            rgb(theme.text)
        } else {
            rgb(theme.text_muted)
        };

        div()
            .ml(px(2.0))
            .child(self.workspace_tooltip_icon_button(
                icon,
                self.tokens.metrics.sidebar_action_icon_size,
                icon_color,
                IconButtonOptions {
                    has_background: active,
                    background: active.then_some(rgb(theme.bg_active)),
                    hover_background: Some(rgb(theme.bg_hover)),
                    ..IconButtonOptions::opaque_toolbar(
                        self.tokens.metrics.sidebar_action_size,
                        ButtonRadius::Md,
                    )
                },
                label,
                "sidebar-action",
                false,
                cx.listener(move |this, _event, window, cx| {
                    match action {
                        SidebarActionKind::NewConnection => {
                            this.open_new_connection_form(window, cx)
                        }
                        SidebarActionKind::OpenSessionManagerTab => {
                            // Jump to the tab form: move the sidebar body off the
                            // session manager so the two views stay mutually exclusive.
                            this.set_sidebar_section(SidebarSection::Sessions, cx);
                            this.open_session_manager_tab(window, cx);
                        }
                        SidebarActionKind::ToggleSessionSort => {
                            this.connections.session_manager.update(cx, |manager, cx| {
                                manager.set_sidebar_sort_open(!manager.sidebar_sort_open, cx);
                            });
                            cx.notify();
                        }
                        SidebarActionKind::ToggleSessionMultiSelect => {
                            this.connections
                                .session_manager
                                .update(cx, |manager, cx| manager.toggle_multi_select_mode(cx));
                            cx.notify();
                        }
                    }
                    cx.stop_propagation();
                }),
                cx.entity(),
            ))
            .into_any_element()
    }

    pub(in crate::workspace) fn render_session_manager_search_input(
        &self,
        _cx: &mut Context<Self>,
    ) -> AnyElement {
        self.connections.session_manager_sidebar_search()
    }

    pub(in crate::workspace) fn render_sidebar_content(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let panel_section = self.effective_sidebar_panel_section();
        if matches!(
            panel_section,
            SidebarSection::Sessions | SidebarSection::Connections
        ) {
            let navigator = if panel_section == SidebarSection::Sessions {
                self.render_active_sessions_sidebar_content(cx)
            } else {
                self.render_session_manager_sidebar_surface(window, cx)
            };
            if self.embedded_sftp_node_id.is_none() {
                return navigator;
            }
            let sftp = self.render_sftp_sidebar_surface(window, cx);
            let session_fraction = self
                .settings_store
                .settings()
                .sftp
                .sidebar_session_fraction
                .clamp(
                    EMBEDDED_SFTP_MIN_SESSION_FRACTION,
                    EMBEDDED_SFTP_MAX_SESSION_FRACTION,
                );
            let file_fraction = 1.0 - session_fraction;
            let split_line_top =
                (EMBEDDED_SFTP_SPLIT_HANDLE_SIZE - EMBEDDED_SFTP_SPLIT_LINE_SIZE) / 2.0;
            let split_line_color = if self.embedded_sftp_sidebar_resizing {
                rgb(self.tokens.ui.accent)
            } else {
                rgb(self.tokens.ui.border)
            };
            let split_hover_bg =
                rgba((self.tokens.ui.accent << 8) | EMBEDDED_SFTP_SPLIT_HOVER_ALPHA);
            // Embedded SFTP is a subordinate surface of the visible navigator
            // panel (Active Sessions or the Session Manager sidebar form). The
            // upper navigator and lower file browser scroll independently,
            // while the divider keeps them visually in one sidebar shell.
            return div()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    div()
                        .flex_grow_0()
                        .flex_shrink_1()
                        .flex_basis(relative(session_fraction))
                        .min_h(px(0.0))
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(navigator),
                )
                .child(
                    div()
                        .id("embedded-sftp-sidebar-splitter")
                        .flex_none()
                        .relative()
                        .h(px(EMBEDDED_SFTP_SPLIT_HANDLE_SIZE))
                        .w_full()
                        .cursor(CursorStyle::ResizeRow)
                        .hover(move |handle| handle.bg(split_hover_bg))
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .top(px(split_line_top))
                                .h(px(EMBEDDED_SFTP_SPLIT_LINE_SIZE))
                                .bg(split_line_color),
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, event: &MouseDownEvent, window, cx| {
                                this.start_embedded_sftp_sidebar_resize(event, window, cx);
                                window.prevent_default();
                                cx.stop_propagation();
                            }),
                        ),
                )
                .child(
                    div()
                        .flex_grow_0()
                        .flex_shrink_1()
                        .flex_basis(relative(file_fraction))
                        .min_h(px(0.0))
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(sftp),
                )
                .into_any_element();
        }
        if panel_section == SidebarSection::Extensions {
            return self.render_native_plugin_sidebar_content(cx);
        }
        if panel_section == SidebarSection::CloudSync {
            return self.render_cloud_sync_sidebar_content(cx);
        }
        if panel_section == SidebarSection::Forwards {
            // Tauri only persists these command-palette section keys here; it
            // does not reuse the Sessions empty state for their sidebar body.
            return self.render_blank_sidebar_content();
        }
        self.render_empty_sessions_sidebar_content(cx)
    }

    pub(in crate::workspace) fn render_blank_sidebar_content(&self) -> AnyElement {
        div().flex_1().w_full().into_any_element()
    }

    pub(in crate::workspace) fn render_empty_sessions_sidebar_content(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let color = self.tokens.ui.text_muted;
        let title = self.render_display_text_with_role(
            SelectableTextRole::NonSelectable,
            "sessions-sidebar-empty-title",
            (),
            self.i18n.t("sessions.tree.no_sessions"),
            color,
            cx,
        );
        let subtitle = self.render_display_text_with_role(
            SelectableTextRole::NonSelectable,
            "sessions-sidebar-empty-subtitle",
            (),
            self.i18n.t("sessions.tree.click_to_add"),
            color,
            cx,
        );
        session_view::empty(&self.tokens, title, Some(subtitle))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::workspace) enum SidebarActionKind {
    NewConnection,
    OpenSessionManagerTab,
    ToggleSessionSort,
    ToggleSessionMultiSelect,
}
