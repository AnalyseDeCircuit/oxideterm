// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
impl SessionTree<'_> {
    pub(super) fn render_session_child_segments(
        &self,
        owner_key: &str,
        depth: usize,
        ancestor_continues: &[bool],
        innermost_continues_below: bool,
        terminal_ids: &[TerminalSessionId],
        tools: Vec<SessionActionSpec>,
        lifecycle: Vec<SessionActionSpec>,
        cx: &App,
    ) -> Vec<AnyElement> {
        // The active SFTP/IDE/forwards content tab lights its matching tool row
        // inside the owning node's tree, mirroring the terminal child rows.
        let (active_action_key, active_action_node) = &self.focus.tool;
        let owner_has_active_tool = active_action_node
            .as_ref()
            .is_some_and(|node| node.0 == owner_key);

        tree::segments(
            self.tokens,
            depth,
            ancestor_continues,
            innermost_continues_below,
            terminal_ids,
            tools.into_iter(),
            lifecycle.into_iter(),
            |&session_id, index| {
                let theme = self.tokens.ui;

                let active = self.focus.terminal == Some(session_id);
                let (text, icon) = self.metadata.terminal_label(session_id, index, cx);
                let activity = self.metadata.terminal_activity(session_id, cx);
                let sidebar_surface = theme.shell_bg();
                let icon_color = if active {
                    rgb(theme.accent)
                } else {
                    crate::icons::readable_unlit_icon_color(&theme, sidebar_surface)
                };
                let close = self.active_sessions.dispatch.clone();
                let focus = close.clone();
                tree::terminal(
                    self.tokens,
                    session_id,
                    active,
                    text,
                    icon.render(
                        SESSION_TREE_CHILD_ICON_SIZE,
                        icon_color,
                        active,
                        crate::icons::is_dark_surface(sidebar_surface),
                    ),
                    activity,
                    move |_, window, cx| {
                        close(SessionRequest::Close(session_id), window, cx);
                        cx.stop_propagation();
                    },
                    move |event: &MouseDownEvent, window, cx| {
                        if !event.modifiers.control && !event.modifiers.shift {
                            focus(SessionRequest::Focus(session_id), window, cx);
                        }
                        cx.stop_propagation();
                    },
                )
            },
            |action, lifecycle| {
                let active =
                    !lifecycle && owner_has_active_tool && action.debug_key == *active_action_key;
                let dispatch = self.active_sessions.dispatch.clone();
                tree::action(
                    self.tokens,
                    owner_key,
                    action.debug_key,
                    action.icon,
                    action.label,
                    action.variant,
                    active,
                    move |event: &MouseDownEvent, window, cx| {
                        if event.modifiers.control || event.modifiers.shift {
                            cx.stop_propagation();
                            return;
                        }
                        dispatch(action.request.clone(), window, cx);
                        cx.stop_propagation();
                    },
                )
            },
        )
    }

    pub(super) fn render_modern_active_pages(
        &self,
        depth: usize,
        ancestor_continues: &[bool],
        innermost_continues_below: bool,
        terminal_ids: &[TerminalSessionId],
        open_pages: &[OpenNodePage],
        cx: &App,
    ) -> Vec<AnyElement> {
        tree::active_page_segments(
            self.tokens,
            depth,
            ancestor_continues,
            innermost_continues_below,
            terminal_ids,
            open_pages,
            |&session_id, index| {
                let theme = self.tokens.ui;
                let active = self.focus.terminal == Some(session_id);
                let (text, icon) = self.metadata.terminal_label(session_id, index, cx);
                let activity = self.metadata.terminal_activity(session_id, cx);
                let sidebar_surface = theme.shell_bg();
                let icon_color = if active {
                    rgb(theme.accent)
                } else {
                    crate::icons::readable_unlit_icon_color(&theme, sidebar_surface)
                };
                let close = self.active_sessions.dispatch.clone();
                let focus = close.clone();
                tree::terminal(
                    self.tokens,
                    session_id,
                    active,
                    text,
                    icon.render(
                        SESSION_TREE_CHILD_ICON_SIZE,
                        icon_color,
                        active,
                        crate::icons::is_dark_surface(sidebar_surface),
                    ),
                    activity,
                    move |_, window, cx| {
                        close(SessionRequest::Close(session_id), window, cx);
                        cx.stop_propagation();
                    },
                    move |event: &MouseDownEvent, window, cx| {
                        if !event.modifiers.control && !event.modifiers.shift {
                            focus(SessionRequest::Focus(session_id), window, cx);
                        }
                        cx.stop_propagation();
                    },
                )
            },
            |page| {
                let tab_id = page.tab_id;
                let close = self.active_sessions.dispatch.clone();
                let focus = close.clone();
                tree::open_page(
                    self.tokens,
                    &tab_id.0.to_string(),
                    page.active,
                    page.title.clone(),
                    page.kind.icon(),
                    move |_, window, cx| {
                        close(SessionRequest::CloseTab(tab_id), window, cx);
                        cx.stop_propagation();
                    },
                    move |event: &MouseDownEvent, window, cx| {
                        if !event.modifiers.control && !event.modifiers.shift {
                            focus(SessionRequest::FocusTab(tab_id), window, cx);
                        }
                        cx.stop_propagation();
                    },
                )
            },
        )
    }

    /// Builds the grouped action items for Modern right-click and `⋯` node menus,
    /// reusing the exact same launch and lifecycle rules as Classic inline rows.
    pub(in crate::active_sessions) fn context_menu_groups(
        &self,
        target: &SessionContextMenuTarget,
        cx: &App,
    ) -> (Vec<SessionActionSpec>, Vec<SessionActionSpec>) {
        match target {
            SessionContextMenuTarget::Empty => (Vec::new(), Vec::new()),
            SessionContextMenuTarget::SshNode {
                node_id,
                saved_connection_id,
                status,
                reconnecting,
                ..
            } => {
                let tools = self.ssh_node_tool_specs(
                    node_id,
                    *status,
                    *reconnecting,
                    saved_connection_id.as_deref(),
                );
                let lifecycle = self.session_node_lifecycle_specs(node_id, *status, cx);
                (tools, lifecycle)
            }
            SessionContextMenuTarget::LocalGroup {
                profile_id,
                can_create,
            } => {
                let mut tools = Vec::new();
                if *can_create {
                    tools.push(SessionActionSpec {
                        debug_key: "new-terminal",
                        icon: LucideIcon::Plus,
                        label: self.i18n.t("sessions.tree.actions.new_terminal"),
                        variant: SessionActionVariant::Primary,
                        request: SessionRequest::OpenLocal(profile_id.clone()),
                    });
                }
                let mut lifecycle = Vec::new();
                if let Some(profile_id) = profile_id {
                    lifecycle.push(SessionActionSpec {
                        debug_key: "remove",
                        icon: LucideIcon::Trash2,
                        label: self.i18n.t("sessions.tree.actions.remove_session"),
                        variant: SessionActionVariant::Danger,
                        request: SessionRequest::RemoveLocal(profile_id.clone()),
                    });
                }
                (tools, lifecycle)
            }
            SessionContextMenuTarget::Standalone {
                connection_id,
                status,
            } => {
                let lifecycle = self.standalone_lifecycle_specs(connection_id, *status);
                (Vec::new(), lifecycle)
            }
            SessionContextMenuTarget::Plugin {
                instance_id,
                is_live,
                supports_reconnect,
            } => {
                let tools = self.plugin_tool_specs(instance_id, *is_live);
                let lifecycle =
                    self.plugin_lifecycle_specs(instance_id, *is_live, *supports_reconnect);
                (tools, lifecycle)
            }
        }
    }

    pub(super) fn plugin_tool_specs(
        &self,
        instance_id: &str,
        is_live: bool,
    ) -> Vec<SessionActionSpec> {
        if !is_live {
            return Vec::new();
        }
        vec![SessionActionSpec {
            debug_key: "open-session",
            icon: LucideIcon::AppWindow,
            label: self.i18n.t("sessions.tree.actions.open_session"),
            variant: SessionActionVariant::Primary,
            request: SessionRequest::OpenPluginTab(instance_id.to_owned()),
        }]
    }

    pub(super) fn plugin_lifecycle_specs(
        &self,
        instance_id: &str,
        is_live: bool,
        supports_reconnect: bool,
    ) -> Vec<SessionActionSpec> {
        plugin_session_actions(is_live, supports_reconnect)
            .into_iter()
            .flatten()
            .map(|action| {
                let (debug_key, icon, key, variant) = match action {
                    SessionNodeRowAction::Disconnect => (
                        "disconnect",
                        LucideIcon::WifiOff,
                        "sessions.tree.actions.disconnect",
                        SessionActionVariant::Danger,
                    ),
                    SessionNodeRowAction::DisconnectAndRemove => (
                        "disconnect-and-remove",
                        LucideIcon::Trash2,
                        "sessions.tree.actions.disconnect_and_remove",
                        SessionActionVariant::Danger,
                    ),
                    SessionNodeRowAction::Remove => (
                        "remove",
                        LucideIcon::Trash2,
                        "sessions.tree.actions.remove_session",
                        SessionActionVariant::Danger,
                    ),
                    _ => (
                        "reconnect",
                        LucideIcon::RefreshCw,
                        "sessions.actions.reconnect",
                        SessionActionVariant::Primary,
                    ),
                };
                SessionActionSpec {
                    debug_key,
                    icon,
                    label: self.i18n.t(key),
                    variant,
                    request: SessionRequest::Plugin(instance_id.to_owned(), action),
                }
            })
            .collect()
    }

    pub(super) fn standalone_lifecycle_specs(
        &self,
        connection_id: &str,
        status: ActiveSessionStatus,
    ) -> Vec<SessionActionSpec> {
        standalone_session_actions(status)
            .into_iter()
            .flatten()
            .map(|action| {
                let (debug_key, icon, key, variant) = match action {
                    SessionNodeRowAction::Disconnect => (
                        "disconnect",
                        LucideIcon::WifiOff,
                        "sessions.tree.actions.disconnect",
                        SessionActionVariant::Danger,
                    ),
                    SessionNodeRowAction::DisconnectAndRemove => (
                        "disconnect-and-remove",
                        LucideIcon::Trash2,
                        "sessions.tree.actions.disconnect_and_remove",
                        SessionActionVariant::Danger,
                    ),
                    SessionNodeRowAction::Remove => (
                        "remove",
                        LucideIcon::Trash2,
                        "sessions.tree.actions.remove_session",
                        SessionActionVariant::Danger,
                    ),
                    _ => (
                        "reconnect",
                        LucideIcon::RefreshCw,
                        "sessions.actions.reconnect",
                        SessionActionVariant::Primary,
                    ),
                };
                SessionActionSpec {
                    debug_key,
                    icon,
                    label: self.i18n.t(key),
                    variant,
                    request: SessionRequest::Standalone(connection_id.to_owned(), action),
                }
            })
            .collect()
    }

    pub(super) fn ssh_node_tool_specs(
        &self,
        node_id: &NodeId,
        status: ActiveSessionStatus,
        reconnecting: bool,
        saved_connection_id: Option<&str>,
    ) -> Vec<SessionActionSpec> {
        let mut tools = Vec::new();
        let tools_available = self.node_router.available_node_ssh_tools(node_id);
        if !reconnecting {
            if matches!(
                status,
                ActiveSessionStatus::Active | ActiveSessionStatus::Connected
            ) {
                tools.push(SessionActionSpec {
                    debug_key: "new-terminal",
                    icon: LucideIcon::Plus,
                    label: self.i18n.t("sessions.tree.actions.new_terminal"),
                    variant: SessionActionVariant::Primary,
                    request: SessionRequest::Terminal(node_id.clone()),
                });
                if tools_available.as_ref().is_some_and(|t| t.sftp) {
                    tools.push(SessionActionSpec {
                        debug_key: "sftp",
                        icon: LucideIcon::FolderOpen,
                        label: self.i18n.t("sessions.tree.actions.sftp"),
                        variant: SessionActionVariant::Primary,
                        request: SessionRequest::Sftp(node_id.clone()),
                    });
                    if self.settings.sftp.console_enabled {
                        tools.push(SessionActionSpec {
                            debug_key: "sftp-console",
                            icon: LucideIcon::FileTerminal,
                            label: self.i18n.t("sessions.tree.actions.sftp_console"),
                            variant: SessionActionVariant::Primary,
                            request: SessionRequest::Console(node_id.clone()),
                        });
                    }
                }
                if tools_available.as_ref().is_some_and(|t| t.ide) {
                    tools.push(SessionActionSpec {
                        debug_key: "ide",
                        icon: LucideIcon::Code2,
                        label: self.i18n.t("connections.monitor.ide"),
                        variant: SessionActionVariant::Primary,
                        request: SessionRequest::Ide(node_id.clone()),
                    });
                }
                if tools_available.as_ref().is_some_and(|t| t.port_forwarding) {
                    tools.push(SessionActionSpec {
                        debug_key: "port-forwarding",
                        icon: LucideIcon::ArrowLeftRight,
                        label: self.i18n.t("sessions.tree.actions.port_forwarding"),
                        variant: SessionActionVariant::Primary,
                        request: SessionRequest::Forwards(node_id.clone()),
                    });
                }
                if self.can_save_runtime_node_as_connection(node_id, saved_connection_id) {
                    tools.push(SessionActionSpec {
                        debug_key: "save-connection",
                        icon: LucideIcon::Save,
                        label: self.i18n.t("sessions.tree.actions.save_as_connection"),
                        variant: SessionActionVariant::Primary,
                        request: SessionRequest::Save(node_id.clone()),
                    });
                }
                if tools_available.as_ref().is_some_and(|t| t.drill_down) {
                    tools.push(SessionActionSpec {
                        debug_key: "drill-in",
                        icon: LucideIcon::ArrowDownRight,
                        label: self.i18n.t("sessions.tree.actions.drill_in"),
                        variant: SessionActionVariant::Primary,
                        request: SessionRequest::DrillDown(node_id.clone()),
                    });
                }
            } else if matches!(status, ActiveSessionStatus::Error)
                && self
                    .node_router
                    .runtime_store()
                    .discovery_origin(node_id)
                    .is_none()
            {
                tools.push(SessionActionSpec {
                    debug_key: "edit-reconnect",
                    icon: LucideIcon::Pencil,
                    label: self.i18n.t("sessions.tree.actions.edit_and_reconnect"),
                    variant: SessionActionVariant::Primary,
                    request: SessionRequest::Edit(
                        node_id.clone(),
                        saved_connection_id.map(str::to_owned),
                    ),
                });
            }
        }

        if saved_connection_id.is_some()
            && tools_available.as_ref().is_some_and(|t| t.port_forwarding)
            && self
                .node_router
                .runtime_store()
                .discovery_origin(node_id)
                .is_none()
            && !matches!(
                status,
                ActiveSessionStatus::Active | ActiveSessionStatus::Connected
            )
        {
            tools.push(SessionActionSpec {
                debug_key: "port-forwarding",
                icon: LucideIcon::ArrowLeftRight,
                label: self.i18n.t("sessions.tree.actions.port_forwarding"),
                variant: SessionActionVariant::Primary,
                request: SessionRequest::Forwards(node_id.clone()),
            });
        }

        tools
    }

    /// Renders the children a node shows when expanded. Host view stacks this
    /// block under a user group row, so the block must not depend on disclosure
    /// state.
    pub(super) fn session_node_option_items(
        &self,
        node_id: &NodeId,
        node_view: &ActiveSessionNode,
        saved_connection_id: Option<&str>,
        depth: usize,
        ancestor_continues: &[bool],
        innermost_continues_below: bool,
        cx: &App,
    ) -> Vec<AnyElement> {
        let reconnecting = self.metadata.reconnecting(node_id, cx);
        let status = node_view.status();
        let terminals: &[TerminalSessionId] = if !reconnecting
            && matches!(
                status,
                ActiveSessionStatus::Active | ActiveSessionStatus::Connected
            ) {
            &node_view.terminal_ids
        } else {
            &[]
        };

        if self.tokens.is_modern_shell() {
            let open_pages = self.metadata.open_node_pages(node_id, cx);
            return self.render_modern_active_pages(
                depth,
                ancestor_continues,
                innermost_continues_below,
                terminals,
                &open_pages,
                cx,
            );
        }

        let tools = self.ssh_node_tool_specs(node_id, status, reconnecting, saved_connection_id);
        let lifecycle = self.session_node_lifecycle_specs(node_id, status, cx);
        self.render_session_child_segments(
            &node_id.0,
            depth,
            ancestor_continues,
            innermost_continues_below,
            terminals,
            tools,
            lifecycle,
            cx,
        )
    }

    fn session_node_lifecycle_specs(
        &self,
        node_id: &NodeId,
        status: ActiveSessionStatus,
        cx: &App,
    ) -> Vec<SessionActionSpec> {
        let actions = session_node_row_actions(status, self.metadata.reconnecting(node_id, cx));
        actions
            .into_iter()
            .flatten()
            .map(|action| {
                let (debug_key, icon, key, danger) = match action {
                    SessionNodeRowAction::Connect
                        if self
                            .node_router
                            .runtime_store()
                            .discovery_origin(node_id)
                            .is_some() =>
                    {
                        (
                            "reconnect",
                            LucideIcon::RefreshCw,
                            "sessions.actions.reconnect",
                            false,
                        )
                    }
                    SessionNodeRowAction::Connect => (
                        "connect",
                        LucideIcon::Power,
                        "sessions.actions.connect",
                        false,
                    ),
                    SessionNodeRowAction::Reconnect => (
                        "reconnect",
                        LucideIcon::RefreshCw,
                        "sessions.actions.reconnect",
                        false,
                    ),
                    SessionNodeRowAction::Disconnect => (
                        "disconnect",
                        LucideIcon::WifiOff,
                        "sessions.tree.actions.disconnect",
                        true,
                    ),
                    SessionNodeRowAction::DisconnectAndRemove => (
                        "disconnect-and-remove",
                        LucideIcon::Trash2,
                        "sessions.tree.actions.disconnect_and_remove",
                        true,
                    ),
                    SessionNodeRowAction::CancelReconnect => (
                        "cancel-reconnect",
                        LucideIcon::X,
                        "sessions.tree.actions.cancel_reconnect",
                        false,
                    ),
                    SessionNodeRowAction::Remove => (
                        "remove",
                        LucideIcon::Trash2,
                        "sessions.tree.actions.remove_session",
                        true,
                    ),
                };
                let id = node_id.clone();
                SessionActionSpec {
                    debug_key,
                    icon,
                    label: self.i18n.t(key),
                    variant: if danger {
                        SessionActionVariant::Danger
                    } else {
                        SessionActionVariant::Primary
                    },
                    request: SessionRequest::Lifecycle(id, action),
                }
            })
            .collect()
    }

    pub(super) fn can_save_runtime_node_as_connection(
        &self,
        node_id: &NodeId,
        saved_connection_id: Option<&str>,
    ) -> bool {
        if saved_connection_id.is_some()
            || self
                .node_router
                .runtime_store()
                .discovery_origin(node_id)
                .is_some()
        {
            return false;
        }
        let Some(snapshot) = self.node_router.node_metadata(node_id) else {
            return true;
        };
        // ManualPreset/Restored are already saved-connection materializations,
        // while legacy AutoRoute nodes came from derived topology. Only live
        // drill-down nodes and genuinely unsaved direct nodes expose this action.
        matches!(
            snapshot.origin,
            NodeOrigin::DrillDown { .. } | NodeOrigin::Direct
        )
    }
}
