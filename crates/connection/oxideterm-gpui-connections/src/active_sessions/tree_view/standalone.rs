// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
impl SessionTree<'_> {
    pub(super) fn render_standalone_session_sidebar_row(
        &self,
        row: &ActiveSessionSidebarRow,
        cx: &App,
    ) -> AnyElement {
        let Some(session) = &row.standalone_session else {
            return div().into_any_element();
        };
        let record = self.standalone_connections.record(&session.connection_id);
        let subtitle_details = record.and_then(|record| match &record.launch {
            standalone_connections::StandaloneConnectionLaunch::Serial { config, .. }
            | standalone_connections::StandaloneConnectionLaunch::SavedSerial { config, .. } => {
                Some(format!("{} · {}", config.port_path, config.baud_rate))
            }
            standalone_connections::StandaloneConnectionLaunch::Sqlite {
                remote_source_label: Some(label),
                ..
            } => Some(label.clone()),
            standalone_connections::StandaloneConnectionLaunch::Sqlite { path, .. }
            | standalone_connections::StandaloneConnectionLaunch::SavedSqlite { path, .. } => {
                Some(path.display().to_string())
            }
            _ => None,
        });
        let protocol_badge = self
            .settings
            .sidebar_ui
            .show_connection_type_badges
            .then(|| session.kind.protocol_badge(record));
        let theme = self.tokens.ui;
        let node_height = self.session_tree_node_height();
        let text_size = self.tokens.metrics.ui_text_xs;
        let meta_text_size = self.tokens.metrics.ui_text_2xs;
        // The accent bar marks row selection; tab ownership shows in the
        // record icon and keeps the selected background.
        let tab_active = self.standalone_session_owns_active_tab(session);
        let in_selection = self.active_sessions.selection.selected.contains(
            &ActiveSessionSelectionTarget::Standalone(session.connection_id.clone()),
        );
        let show_bar = self.show_batch_selection_bar(in_selection);
        let status = self.session_node_status(row.node_view.status());
        let expanded = self
            .expanded_standalone_connections
            .contains(&session.connection_id);
        let motion_key = format!("session:{}:children", row.node_id.0);
        let expand_id = session.connection_id.clone();
        let modern = self.tokens.is_modern_shell();
        let node_status = row.node_view.status();
        let menu_target = SessionContextMenuTarget::Standalone {
            connection_id: session.connection_id.clone(),
            status: node_status,
        };
        let mut children = Vec::new();
        if self.disclosure_motions.retained(&motion_key, expanded) {
            if modern {
                let mut terminal_ids = Vec::new();
                let mut desktop_tab = None;
                match session.target {
                    Some(standalone_connections::StandaloneConnectionSurface::Terminal(id)) => {
                        terminal_ids.push(id);
                    }
                    Some(standalone_connections::StandaloneConnectionSurface::RemoteDesktop(
                        id,
                    ))
                    | Some(standalone_connections::StandaloneConnectionSurface::Sqlite(id)) => {
                        desktop_tab = Some(id);
                    }
                    None => {}
                }
                if !terminal_ids.is_empty() {
                    children =
                        self.render_modern_active_pages(1, &[], false, &terminal_ids, &[], cx);
                } else if let Some(tab_id) = desktop_tab {
                    let close = self.active_sessions.dispatch.clone();
                    let focus = close.clone();
                    let page_row = tree::open_page(
                        self.tokens,
                        &tab_id.0.to_string(),
                        self.focus.tab == Some(tab_id),
                        self.i18n.t("sessions.tree.actions.open_session"),
                        session.kind.icon(),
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
                    );
                    children.push(self.render_session_tree_child_with_rails(
                        1,
                        &[],
                        true,
                        page_row,
                    ));
                }
            } else {
                let mut terminal_ids = Vec::new();
                let mut tools = Vec::new();
                match session.target {
                    Some(standalone_connections::StandaloneConnectionSurface::Terminal(id)) => {
                        terminal_ids.push(id);
                    }
                    Some(standalone_connections::StandaloneConnectionSurface::RemoteDesktop(
                        id,
                    )) => {
                        tools.push(SessionActionSpec {
                            debug_key: "open-session",
                            icon: session.kind.icon(),
                            label: self.i18n.t("sessions.tree.actions.open_session"),
                            variant: SessionActionVariant::Primary,
                            request: SessionRequest::OpenDesktop(id),
                        });
                    }
                    Some(standalone_connections::StandaloneConnectionSurface::Sqlite(id)) => {
                        tools.push(SessionActionSpec {
                            debug_key: "open-session",
                            icon: session.kind.icon(),
                            label: self.i18n.t("sessions.tree.actions.open_session"),
                            variant: SessionActionVariant::Primary,
                            request: SessionRequest::FocusTab(id),
                        });
                    }
                    None => {}
                }
                let lifecycle =
                    self.standalone_lifecycle_specs(&session.connection_id, node_status);
                children = self.render_session_child_segments(
                    &row.node_id.0,
                    1,
                    &[],
                    false,
                    &terminal_ids,
                    tools,
                    lifecycle,
                    cx,
                );
            }
        }
        let trailing_actions = if modern {
            let mut buttons = Vec::with_capacity(2);
            if matches!(
                node_status,
                ActiveSessionStatus::Idle | ActiveSessionStatus::Error
            ) {
                let reconnect_id = session.connection_id.clone();
                let dispatch = self.active_sessions.dispatch.clone();
                buttons.push(tree::node_hover_action_button(
                    self.tokens,
                    SharedString::from(format!(
                        "session-standalone-{}-quick-reconnect",
                        session.connection_id
                    )),
                    LucideIcon::RefreshCw,
                    self.i18n.t("sessions.actions.reconnect"),
                    move |_, window, cx| {
                        dispatch(
                            SessionRequest::Standalone(
                                reconnect_id.clone(),
                                SessionNodeRowAction::Reconnect,
                            ),
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    },
                ));
            }
            let more_target = menu_target.clone();
            let dispatch = self.active_sessions.dispatch.clone();
            buttons.push(tree::node_hover_action_button(
                self.tokens,
                SharedString::from(format!(
                    "session-standalone-{}-quick-more",
                    session.connection_id
                )),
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
            None
        };
        let dim_chevron = modern && session.target.is_none();
        let icon_selector = format!("session-header-icon-{}", row.node_id.0);
        let title_selector = format!("session-header-title-{}", row.node_id.0);
        let active = (tab_active && (!expanded || children.is_empty())) || show_bar;
        let header = self
            .reorderable_session_row(
                self.session_sidebar_row(active, show_bar, node_height),
                row.node_id.clone(),
                None,
                row.title.clone(),
            )
            .child(
                div()
                    .w(px(12.0))
                    .h(px(20.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(dim_chevron, |el| el.opacity(0.35))
                    .child(oxideterm_gpui_ui::motion::animated_chevron(
                        self.tokens,
                        (
                            SharedString::from(format!(
                                "standalone-chevron-{}",
                                session.connection_id
                            )),
                            expanded as usize,
                        ),
                        svg()
                            .path(LucideIcon::ChevronRight.path())
                            .size(px(12.0))
                            .text_color(rgb(theme.text_muted)),
                        expanded,
                    )),
            )
            .child(
                div()
                    .ml(px(6.0))
                    .w(px(14.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .debug_selector(move || icon_selector)
                    // Tab ownership lights the standalone record's icon too.
                    .child(
                        svg()
                            .path(session.kind.icon().path())
                            .size(px(SESSION_TREE_ICON_SIZE))
                            .text_color(if tab_active {
                                rgb(theme.accent)
                            } else {
                                rgb(theme.text_muted)
                            }),
                    ),
            )
            .child(
                div()
                    .ml(px(6.0))
                    .min_w(px(0.0))
                    .flex_1()
                    .flex()
                    .flex_col()
                    .debug_selector(move || title_selector)
                    .child(
                        div()
                            .truncate()
                            .text_size(px(text_size))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .when(subtitle_details.is_some(), |title| {
                                title.line_height(px(node_height / 2.0))
                            })
                            .text_color(rgb(theme.text))
                            .child(if self.privacy_mode {
                                oxideterm_gpui_ui::mask_display_name(&row.title, None)
                            } else {
                                row.title.clone()
                            }),
                    )
                    .when_some(subtitle_details, |label, details| {
                        label.child(
                            div()
                                .truncate()
                                .text_size(px(meta_text_size))
                                .line_height(px(node_height / 2.0))
                                .text_color(rgb(theme.text_muted))
                                .child(if self.privacy_mode {
                                    oxideterm_gpui_ui::mask_endpoint(&details)
                                } else {
                                    details
                                }),
                        )
                    }),
            )
            .when_some(protocol_badge, |row, (label, tone)| {
                row.child(
                    div()
                        .ml(px(6.0))
                        .flex_none()
                        .when(trailing_actions.is_some(), |el| {
                            el.group_hover("session-node-row", |el| el.opacity(0.0))
                        })
                        .child(oxideterm_gpui_ui::protocol_micro_badge(
                            self.tokens,
                            label,
                            tone,
                        )),
                )
            })
            .child(self.render_session_status_dot(status))
            .when_some(trailing_actions, |row, actions| row.child(actions))
            .on_click(self.click(
                Some(ActiveSessionSelectionTarget::Standalone(expand_id.clone())),
                Some(Disclosure::Standalone(expand_id, motion_key.clone())),
            ))
            .on_mouse_down(MouseButton::Right, self.menu(menu_target));
        tree::node(
            self.tokens,
            self.disclosure_motions,
            &motion_key,
            header.into_any_element(),
            children,
        )
    }
}
