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
        let serial_details = record.and_then(|record| match &record.launch {
            standalone_connections::StandaloneConnectionLaunch::Serial { config, .. }
            | standalone_connections::StandaloneConnectionLaunch::SavedSerial { config, .. } => {
                Some(format!("{} · {}", config.port_path, config.baud_rate))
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
        let active = tab_active || in_selection;
        let status = self.session_node_status(row.node_view.status());
        let expanded = self
            .expanded_standalone_connections
            .contains(&session.connection_id);
        let motion_key = format!("session:{}:children", row.node_id.0);
        let expand_id = session.connection_id.clone();
        let mut children = Vec::new();
        if self.disclosure_motions.retained(&motion_key, expanded) {
            let mut terminal_ids = Vec::new();
            let mut tools = Vec::new();
            match session.target {
                Some(standalone_connections::StandaloneConnectionSurface::Terminal(id)) => {
                    terminal_ids.push(id);
                }
                Some(standalone_connections::StandaloneConnectionSurface::RemoteDesktop(id)) => {
                    tools.push(SessionActionSpec {
                        debug_key: "open-session",
                        icon: session.kind.icon(),
                        label: self.i18n.t("sessions.tree.actions.open_session"),
                        variant: SessionActionVariant::Primary,
                        request: SessionRequest::OpenDesktop(id),
                    });
                }
                None => {}
            }
            let lifecycle = standalone_session_actions(row.node_view.status())
                .into_iter()
                .flatten()
                .map(|action| {
                    let connection_id = session.connection_id.clone();
                    let (debug_key, icon, key, variant) = match action {
                        SessionNodeRowAction::Disconnect => (
                            "disconnect",
                            LucideIcon::WifiOff,
                            "sessions.tree.actions.disconnect",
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
                        request: SessionRequest::Standalone(connection_id, action),
                    }
                })
                .collect();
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
        let icon_selector = format!("session-header-icon-{}", row.node_id.0);
        let title_selector = format!("session-header-title-{}", row.node_id.0);
        let header = self
            .reorderable_session_row(
                self.session_sidebar_row(active, in_selection, node_height),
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
                            .when(serial_details.is_some(), |title| {
                                title.line_height(px(node_height / 2.0))
                            })
                            .text_color(rgb(theme.text))
                            .child(if self.privacy_mode {
                                oxideterm_gpui_ui::mask_display_name(&row.title, None)
                            } else {
                                row.title.clone()
                            }),
                    )
                    .when_some(serial_details, |label, details| {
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
                row.child(div().ml(px(6.0)).flex_none().child(
                    oxideterm_gpui_ui::protocol_micro_badge(self.tokens, label, tone),
                ))
            })
            .child(self.render_session_status_dot(status))
            .on_click(self.click(
                Some(ActiveSessionSelectionTarget::Standalone(expand_id.clone())),
                Some(Disclosure::Standalone(expand_id, motion_key.clone())),
            ))
            .on_mouse_down(MouseButton::Right, self.menu(None));
        tree::node(
            self.tokens,
            self.disclosure_motions,
            &motion_key,
            header.into_any_element(),
            children,
        )
    }
}
