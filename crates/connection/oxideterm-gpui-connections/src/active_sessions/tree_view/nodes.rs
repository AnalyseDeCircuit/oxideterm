// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
impl SessionTree<'_> {
    pub(super) fn render_local_session_sidebar_row(
        &self,
        row: &ActiveSessionSidebarRow,
        cx: &App,
    ) -> AnyElement {
        let expanded = if !matches!(row.terminal_group, Some(TerminalGroup::Local)) {
            self.expanded_ssh_nodes.contains(&row.node_id)
        } else {
            self.active_sessions.local_expanded
        };
        let owns_active_tab = self
            .focus
            .terminal
            .is_some_and(|id| row.node_view.terminal_ids.contains(&id));
        let in_selection = self
            .active_sessions
            .selection
            .selected
            .contains(&ActiveSessionSelectionTarget::Node(row.node_id.clone()));
        let show_bar = self.show_batch_selection_bar(in_selection);
        let status = self.session_node_status(row.node_view.status());
        let motion_key = format!("session:{}:children", row.node_id.0);
        let mut children = Vec::new();
        if self.disclosure_motions.retained(&motion_key, expanded) {
            if self.tokens.is_modern_shell() {
                children = self.render_modern_active_pages(
                    1,
                    &[],
                    false,
                    &row.node_view.terminal_ids,
                    &[],
                    cx,
                );
            } else {
                let mut tools = Vec::new();
                if !matches!(row.terminal_group, Some(TerminalGroup::Discovery(_))) {
                    let profile_id = match &row.terminal_group {
                        Some(TerminalGroup::Profile(id)) => Some(id.clone()),
                        _ => None,
                    };
                    tools.push(SessionActionSpec {
                        debug_key: "new-terminal",
                        icon: LucideIcon::Plus,
                        label: self.i18n.t("sessions.tree.actions.new_terminal"),
                        variant: SessionActionVariant::Primary,
                        request: SessionRequest::OpenLocal(profile_id),
                    });
                }
                let mut lifecycle = Vec::new();
                if let Some(TerminalGroup::Profile(profile_id)) = row.terminal_group.clone() {
                    lifecycle.push(SessionActionSpec {
                        debug_key: "remove",
                        icon: LucideIcon::Trash2,
                        label: self.i18n.t("sessions.tree.actions.remove_session"),
                        variant: SessionActionVariant::Danger,
                        request: SessionRequest::RemoveLocal(profile_id),
                    });
                }
                children = self.render_session_child_segments(
                    &row.node_id.0,
                    1,
                    &[],
                    false,
                    &row.node_view.terminal_ids,
                    tools,
                    lifecycle,
                    cx,
                );
            }
        }
        // Only fill the parent row when collapsed (or empty) or multi-selected;
        // while expanded, the active child terminal row owns the highlight.
        let selected = (owns_active_tab && (!expanded || children.is_empty())) || show_bar;
        let header = self.render_session_node_header(
            row.node_id.clone(),
            &row.node_view,
            None,
            false,
            0,
            expanded,
            selected,
            show_bar,
            status,
            row.terminal_group.clone(),
            cx,
        );

        tree::node(
            self.tokens,
            self.disclosure_motions,
            &motion_key,
            header,
            children,
        )
    }

    pub(super) fn render_ssh(
        &self,
        row: &ActiveSessionSidebarRow,
        ancestor_rails: &[bool],
        cx: &App,
    ) -> AnyElement {
        let node_id = row.node_id.clone();
        let node_view = &row.node_view;
        let node_depth = row.depth;
        let is_last = row.is_last;
        let has_children = row.has_children;
        let expanded = self.expanded_ssh_nodes.contains(&node_id);
        let motion_key = format!("session:{}:children", node_id.0);
        // The accent bar marks row selection; tab ownership shows in the
        // header icon and keeps the selected background. Node ownership of
        // the visible surface is derived at render time via
        // the frame's focus snapshot, so a tab switch puts the accent out
        // immediately even when the activation flow skipped
        // `sync_active_tab_surface`.
        let focused = self.focus.owns(&node_id);
        let in_selection = self
            .active_sessions
            .selection
            .selected
            .contains(&ActiveSessionSelectionTarget::Node(node_id.clone()));
        let show_bar = self.show_batch_selection_bar(in_selection);
        let status = self.session_node_status(node_view.status());
        let mut children = Vec::new();

        if self.disclosure_motions.retained(&motion_key, expanded) {
            let mut child_ancestor_rails = ancestor_rails.to_vec();
            if node_depth > 0 {
                child_ancestor_rails.push(!is_last);
            }
            // Host view stacks the same option block under a user row, so the
            // block is shared instead of duplicated per view mode.
            children.extend(self.session_node_option_items(
                &node_id,
                node_view,
                row.saved_connection_id.as_deref(),
                node_depth + 1,
                &child_ancestor_rails,
                has_children,
                cx,
            ));
        }
        let selected = (focused && (!expanded || children.is_empty())) || show_bar;

        let open_pages_count = if self.tokens.is_modern_shell() {
            self.metadata.open_node_pages(&node_id, cx).len()
        } else {
            0
        };
        let header = self.render_session_node_header(
            node_id,
            node_view,
            row.saved_connection_id.as_deref(),
            has_children,
            open_pages_count,
            expanded,
            selected,
            show_bar,
            status,
            None,
            cx,
        );
        let header = if node_depth == 0 {
            header
        } else {
            self.render_session_tree_child_with_rails(node_depth, ancestor_rails, is_last, header)
        };

        tree::node(
            self.tokens,
            self.disclosure_motions,
            &motion_key,
            header,
            children,
        )
    }

    pub(super) fn ssh_node_menu_target(
        &self,
        node_id: &NodeId,
        saved_connection_id: Option<&str>,
        status: ActiveSessionStatus,
        cx: &App,
    ) -> SessionContextMenuTarget {
        let deploy_ready = self
            .node_router
            .node_state(node_id)
            .is_ok_and(|s| s.state.readiness == oxideterm_ssh::NodeReadiness::Ready);
        SessionContextMenuTarget::SshNode {
            node_id: node_id.clone(),
            saved_connection_id: saved_connection_id.map(str::to_owned),
            status,
            reconnecting: self.metadata.reconnecting(node_id, cx),
            deploy_ready,
        }
    }

    pub(super) fn render_ssh_hover_actions(
        &self,
        id_prefix: &str,
        target: SessionContextMenuTarget,
    ) -> Option<AnyElement> {
        if !self.tokens.is_modern_shell() {
            return None;
        }
        let SessionContextMenuTarget::SshNode {
            node_id,
            status,
            reconnecting,
            ..
        } = &target
        else {
            return None;
        };
        let mut buttons = Vec::with_capacity(2);
        let dispatch = self.active_sessions.dispatch.clone();
        if *reconnecting {
            let cancel_id = node_id.clone();
            buttons.push(tree::node_hover_action_button(
                self.tokens,
                SharedString::from(format!("{id_prefix}-quick-cancel")),
                LucideIcon::X,
                self.i18n.t("sessions.tree.actions.cancel_reconnect"),
                move |_, window, cx| {
                    dispatch(
                        SessionRequest::Lifecycle(
                            cancel_id.clone(),
                            SessionNodeRowAction::CancelReconnect,
                        ),
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                },
            ));
        } else if matches!(
            status,
            ActiveSessionStatus::Active | ActiveSessionStatus::Connected
        ) {
            let term_id = node_id.clone();
            buttons.push(tree::node_hover_action_button(
                self.tokens,
                SharedString::from(format!("{id_prefix}-quick-new")),
                LucideIcon::Plus,
                self.i18n.t("sessions.tree.actions.new_terminal"),
                move |_, window, cx| {
                    dispatch(SessionRequest::Terminal(term_id.clone()), window, cx);
                    cx.stop_propagation();
                },
            ));
        } else if matches!(
            status,
            ActiveSessionStatus::Idle | ActiveSessionStatus::Error
        ) {
            let reconnect_id = node_id.clone();
            let action = if matches!(status, ActiveSessionStatus::Error) {
                SessionNodeRowAction::Reconnect
            } else {
                SessionNodeRowAction::Connect
            };
            buttons.push(tree::node_hover_action_button(
                self.tokens,
                SharedString::from(format!("{id_prefix}-quick-reconnect")),
                LucideIcon::RefreshCw,
                self.i18n.t("sessions.actions.reconnect"),
                move |_, window, cx| {
                    dispatch(
                        SessionRequest::Lifecycle(reconnect_id.clone(), action),
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                },
            ));
        }

        let menu_dispatch = self.active_sessions.dispatch.clone();
        let menu_target = target;
        buttons.push(tree::node_hover_action_button(
            self.tokens,
            SharedString::from(format!("{id_prefix}-quick-more")),
            LucideIcon::MoreVertical,
            self.i18n.t("sftp.toolbar.more_actions"),
            move |event, window, cx| {
                menu_dispatch(
                    SessionRequest::Menu(event.position, menu_target.clone()),
                    window,
                    cx,
                );
                cx.stop_propagation();
            },
        ));
        Some(tree::node_hover_actions(self.tokens, buttons))
    }

    #[allow(clippy::too_many_arguments)]
    fn render_session_node_header(
        &self,
        node_id: NodeId,
        node: &ActiveSessionNode,
        saved_connection_id: Option<&str>,
        has_jump_children: bool,
        open_pages_count: usize,
        expanded: bool,
        selected: bool,
        accent_bar: bool,
        status: SessionStatusStyle,
        terminal_group: Option<TerminalGroup>,
        cx: &App,
    ) -> AnyElement {
        let local_group = terminal_group.is_some();
        let local_profile_id = match &terminal_group {
            Some(TerminalGroup::Profile(id)) => Some(id.as_str()),
            _ => None,
        };
        let theme = self.tokens.ui;
        let mono_font_family = settings_mono_font_family(self.settings);
        let row_text = rgb(theme.text);
        // Tab ownership lights the header icon regardless of the accent bar,
        // which now marks row selection. Local rows derive ownership from the
        // active terminal session; SSH nodes reuse the focused-node lookup.
        let owns_active_tab = if local_group {
            self.focus
                .terminal
                .is_some_and(|id| node.terminal_ids.contains(&id))
        } else {
            self.focus.owns(&node_id)
        };
        let sidebar_surface = theme.shell_bg();
        let sidebar_dark_surface = crate::icons::is_dark_surface(sidebar_surface);
        let owned_tab_icon_color = if owns_active_tab {
            rgb(theme.accent)
        } else {
            crate::icons::readable_unlit_icon_color(&theme, sidebar_surface)
        };
        let port_text = format!(":{}", node.port);
        let terminal_count = if self.tokens.is_modern_shell() {
            node.terminal_ids.len() + open_pages_count
        } else {
            node.terminal_ids.len()
        };
        let dim_chevron = self.tokens.is_modern_shell()
            && node.terminal_ids.is_empty()
            && open_pages_count == 0
            && !has_jump_children;
        let chevron_node_id = node_id.clone();
        let chevron_is_unsaved_local_group = matches!(terminal_group, Some(TerminalGroup::Local));
        let chevron_label = self.i18n.t(if expanded {
            "settings_view.tool_use_collapse"
        } else {
            "settings_view.tool_use_expand"
        });
        let leading_icon = if matches!(status.icon, LucideIcon::LoaderCircle) {
            let icon = svg()
                .path(LucideIcon::LoaderCircle.path())
                .size(px(SESSION_TREE_ICON_SIZE))
                .text_color(row_text);
            // Pending authentication must not keep requesting spinner frames.
            if self.auth_prompt {
                icon.into_any_element()
            } else {
                oxideterm_gpui_ui::motion::animated_spinner(
                    self.tokens,
                    (
                        SharedString::from(format!("session-connecting-{node_id:?}")),
                        0usize,
                    ),
                    icon,
                )
            }
        } else if local_group {
            self.local_profile_session_icon(local_profile_id).render(
                SESSION_TREE_ICON_SIZE,
                owned_tab_icon_color,
                owns_active_tab,
                sidebar_dark_surface,
            )
        } else {
            self.metadata.icon(&node_id).render(
                SESSION_TREE_ICON_SIZE,
                owned_tab_icon_color,
                owns_active_tab,
                sidebar_dark_surface,
            )
        };
        let show_ssh_badge = !local_group && self.settings.sidebar_ui.show_connection_type_badges;
        let display_node_title = if !local_group && self.privacy_mode {
            let host = self
                .node_router
                .node_metadata(&node_id)
                .map(|meta| meta.host);
            oxideterm_gpui_ui::mask_display_name(&node.title, host.as_deref())
        } else {
            node.title.clone()
        };
        let display_port_text = if self.privacy_mode {
            ":••••".to_string()
        } else {
            port_text
        };
        let menu_target = if local_group {
            let can_create = !matches!(terminal_group, Some(TerminalGroup::Discovery(_)));
            SessionContextMenuTarget::LocalGroup {
                profile_id: local_profile_id.map(str::to_owned),
                can_create,
            }
        } else {
            self.ssh_node_menu_target(&node_id, saved_connection_id, node.status(), cx)
        };
        let trailing_actions = if !self.tokens.is_modern_shell() {
            None
        } else if local_group {
            let mut buttons = Vec::with_capacity(2);
            if !matches!(terminal_group, Some(TerminalGroup::Discovery(_))) {
                let profile = local_profile_id.map(str::to_owned);
                let dispatch = self.active_sessions.dispatch.clone();
                buttons.push(tree::node_hover_action_button(
                    self.tokens,
                    SharedString::from(format!("session-local-{}-quick-new", node_id.0)),
                    LucideIcon::Plus,
                    self.i18n.t("sessions.tree.actions.new_terminal"),
                    move |_, window, cx| {
                        dispatch(SessionRequest::OpenLocal(profile.clone()), window, cx);
                        cx.stop_propagation();
                    },
                ));
            }
            let more_target = menu_target.clone();
            let dispatch = self.active_sessions.dispatch.clone();
            buttons.push(tree::node_hover_action_button(
                self.tokens,
                SharedString::from(format!("session-local-{}-quick-more", node_id.0)),
                LucideIcon::MoreVertical,
                self.i18n.t("sftp.toolbar.more_actions"),
                move |event, window, cx| {
                    dispatch(
                        SessionRequest::Menu(event.position, more_target.clone()),
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                },
            ));
            Some(tree::node_hover_actions(self.tokens, buttons))
        } else {
            self.render_ssh_hover_actions(
                &format!("session-node-{}", node_id.0),
                menu_target.clone(),
            )
        };
        let row = self.reorderable_session_row(
            self.session_sidebar_row(selected, accent_bar, self.session_tree_node_height()),
            node_id.clone(),
            self.node_router
                .node_metadata(&node_id)
                .and_then(|node| node.parent_id),
            display_node_title.clone(),
        );
        let dispatch = self.active_sessions.dispatch.clone();
        tree::NodeHeader {
            id: &node_id.0,
            title: display_node_title,
            port: (!local_group && node.port != 22).then_some(display_port_text),
            leading_icon,
            expanded,
            chevron_label,
            mono_font_family,
            terminal_count,
            local_group,
            show_ssh_badge,
            dot_color: status.dot_color,
            reorder_hint: local_profile_id.is_some(),
            dim_chevron,
            trailing_actions,
        }
        .render(self.tokens, row, move |_, window, cx| {
            if !cx.has_active_drag() {
                dispatch(
                    SessionRequest::Expand(Disclosure::Node(
                        chevron_node_id.clone(),
                        chevron_is_unsaved_local_group,
                    )),
                    window,
                    cx,
                );
            }
            cx.stop_propagation();
        })
        .on_click(self.click(
            Some(ActiveSessionSelectionTarget::Node(node_id.clone())),
            Some(Disclosure::Node(
                node_id.clone(),
                chevron_is_unsaved_local_group,
            )),
        ))
        .on_mouse_down(MouseButton::Right, self.menu(menu_target))
        .into_any_element()
    }
}
