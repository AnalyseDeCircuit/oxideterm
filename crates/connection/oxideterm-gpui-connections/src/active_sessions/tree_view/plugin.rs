// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

pub(super) fn plugin_expand_key(instance_id: &str) -> String {
    format!("plugin:{instance_id}")
}

impl SessionTree<'_> {
    fn plugin_status_dot_color(&self, status: &str) -> u32 {
        match status {
            "connected" => self.tokens.ui.success,
            "degraded" => self.tokens.ui.warning,
            "connecting" | "authenticating" | "reconnecting" => self.tokens.ui.info,
            "failed" => self.tokens.ui.error,
            _ => self.tokens.ui.text_muted,
        }
    }

    pub(super) fn render_plugin_session_sidebar_row(
        &self,
        row: &ActiveSessionSidebarRow,
        ancestor_rails: &[bool],
        cx: &App,
    ) -> AnyElement {
        let Some(session) = &row.plugin_session else {
            return div().into_any_element();
        };
        let theme = self.tokens.ui;
        let node_height = self.session_tree_node_height();
        let text_size = self.tokens.metrics.ui_text_xs;
        let meta_text_size = self.tokens.metrics.ui_text_2xs;
        let node_depth = row.depth;
        let is_last = row.is_last;
        let is_live = session.is_live();
        let icon = LucideIcon::from_plugin_name(&session.icon);
        let tab_active = self.plugin_session_owns_active_tab(session);
        let in_selection = self.active_sessions.selection.selected.contains(
            &ActiveSessionSelectionTarget::Plugin(session.instance_id.clone()),
        );
        let show_bar = self.show_batch_selection_bar(in_selection);
        let expand_key = plugin_expand_key(&session.instance_id);
        let expanded = self.expanded_standalone_connections.contains(&expand_key);
        let motion_key = format!("session:{}:children", row.node_id.0);
        let modern = self.tokens.is_modern_shell();
        let menu_target = SessionContextMenuTarget::Plugin {
            instance_id: session.instance_id.clone(),
            is_live,
            supports_reconnect: session.supports_reconnect,
        };
        let mut child_ancestor_rails = ancestor_rails.to_vec();
        if node_depth > 0 {
            child_ancestor_rails.push(!is_last);
        }
        let child_depth = node_depth + 1;

        let mut children = Vec::new();
        if self.disclosure_motions.retained(&motion_key, expanded) {
            if modern {
                if let Some(terminal_id) = session.terminal {
                    children = self.render_modern_active_pages(
                        child_depth,
                        &child_ancestor_rails,
                        row.has_children,
                        &[terminal_id],
                        &[],
                        cx,
                    );
                } else if let Some(tab_id) = session.tab {
                    let close = self.active_sessions.dispatch.clone();
                    let focus = close.clone();
                    let page_row = tree::open_page(
                        self.tokens,
                        &tab_id.0.to_string(),
                        self.focus.tab == Some(tab_id),
                        self.i18n.t("sessions.tree.actions.open_session"),
                        icon,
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
                        child_depth,
                        &child_ancestor_rails,
                        !row.has_children,
                        page_row,
                    ));
                }
            } else {
                let terminal_ids: Vec<TerminalSessionId> = session.terminal.into_iter().collect();
                let tools = if session.terminal.is_none() {
                    self.plugin_tool_specs(&session.instance_id, is_live)
                } else {
                    Vec::new()
                };
                let lifecycle = self.plugin_lifecycle_specs(
                    &session.instance_id,
                    is_live,
                    session.supports_reconnect,
                );
                children = self.render_session_child_segments(
                    &row.node_id.0,
                    child_depth,
                    &child_ancestor_rails,
                    row.has_children,
                    &terminal_ids,
                    tools,
                    lifecycle,
                    cx,
                );
            }
        }

        let detached_live = is_live && session.tab.is_none() && session.terminal.is_none();
        let trailing_actions = if modern {
            let mut buttons = Vec::with_capacity(2);
            if detached_live {
                let open_id = session.instance_id.clone();
                let dispatch = self.active_sessions.dispatch.clone();
                buttons.push(tree::node_hover_action_button(
                    self.tokens,
                    SharedString::from(format!(
                        "session-plugin-{}-quick-open",
                        session.instance_id
                    )),
                    LucideIcon::AppWindow,
                    self.i18n.t("sessions.tree.actions.open_session"),
                    move |_, window, cx| {
                        dispatch(SessionRequest::OpenPluginTab(open_id.clone()), window, cx);
                        cx.stop_propagation();
                    },
                ));
            } else if !is_live && session.supports_reconnect {
                let reconnect_id = session.instance_id.clone();
                let dispatch = self.active_sessions.dispatch.clone();
                buttons.push(tree::node_hover_action_button(
                    self.tokens,
                    SharedString::from(format!(
                        "session-plugin-{}-quick-reconnect",
                        session.instance_id
                    )),
                    LucideIcon::RefreshCw,
                    self.i18n.t("sessions.actions.reconnect"),
                    move |_, window, cx| {
                        dispatch(
                            SessionRequest::Plugin(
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
                SharedString::from(format!("session-plugin-{}-quick-more", session.instance_id)),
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

        let subtitle = if let Some(error) = session.error_message.as_ref() {
            Some((error.clone(), true))
        } else {
            session
                .summary
                .as_ref()
                .map(|summary| (summary.clone(), false))
        };
        let protocol_badge = self
            .settings
            .sidebar_ui
            .show_connection_type_badges
            .then(|| session.badge.clone())
            .flatten();
        let dim_chevron = modern && session.tab.is_none() && session.terminal.is_none();
        let icon_selector = format!("session-header-icon-{}", row.node_id.0);
        let title_selector = format!("session-header-title-{}", row.node_id.0);
        let active = (tab_active && (!expanded || children.is_empty())) || show_bar;
        let dot_color = self.plugin_status_dot_color(&session.status);

        let click_handler: Box<dyn Fn(&ClickEvent, &mut Window, &mut App)> =
            if modern && detached_live {
                let target = ActiveSessionSelectionTarget::Plugin(session.instance_id.clone());
                let open_id = session.instance_id.clone();
                let dispatch = self.active_sessions.dispatch.clone();
                Box::new(move |event, window, cx| {
                    let ClickEvent::Mouse(click) = event else {
                        return;
                    };
                    let mode = ActiveSessionSelectionMode::from_modifiers(click.down.modifiers);
                    dispatch(
                        SessionRequest::Select(Some(target.clone()), mode, None),
                        window,
                        cx,
                    );
                    if mode == ActiveSessionSelectionMode::Single {
                        dispatch(SessionRequest::OpenPluginTab(open_id.clone()), window, cx);
                    }
                    cx.stop_propagation();
                })
            } else {
                Box::new(self.click(
                    Some(ActiveSessionSelectionTarget::Plugin(
                        session.instance_id.clone(),
                    )),
                    Some(Disclosure::Standalone(expand_key, motion_key.clone())),
                ))
            };

        let header = self
            .reorderable_session_row(
                self.session_sidebar_row(active, show_bar, node_height),
                row.node_id.clone(),
                row.parent_id.clone(),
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
                            SharedString::from(format!("plugin-chevron-{}", session.instance_id)),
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
                    .child(
                        svg()
                            .path(icon.path())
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
                            .min_w(px(0.0))
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .min_w(px(0.0))
                                    .truncate()
                                    .text_size(px(text_size))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .when(subtitle.is_some(), |title| {
                                        title.line_height(px(node_height / 2.0))
                                    })
                                    .text_color(rgb(theme.text))
                                    .child(if self.privacy_mode {
                                        oxideterm_gpui_ui::mask_display_name(&row.title, None)
                                    } else {
                                        row.title.clone()
                                    }),
                            )
                            .when(session.has_unsaved_changes, |row| {
                                row.child(
                                    div()
                                        .size(px(5.0))
                                        .rounded_full()
                                        .flex_none()
                                        .bg(rgb(theme.accent)),
                                )
                            }),
                    )
                    .when_some(subtitle, |label, (details, is_error)| {
                        label.child(
                            div()
                                .truncate()
                                .text_size(px(meta_text_size))
                                .line_height(px(node_height / 2.0))
                                .text_color(if is_error {
                                    rgb(theme.error)
                                } else {
                                    rgb(theme.text_muted)
                                })
                                .child(if self.privacy_mode && !is_error {
                                    oxideterm_gpui_ui::mask_endpoint(&details)
                                } else {
                                    details
                                }),
                        )
                    }),
            )
            .when_some(protocol_badge, |row, label| {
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
                            oxideterm_gpui_ui::StatusTone::Info,
                        )),
                )
            })
            .when(session.busy, |row| {
                row.child(
                    div().ml(px(4.0)).flex_none().flex().items_center().child(
                        svg()
                            .path(LucideIcon::LoaderCircle.path())
                            .size(px(11.0))
                            .text_color(rgb(theme.info)),
                    ),
                )
            })
            .child(tree::status_dot(dot_color))
            .when_some(trailing_actions, |row, actions| row.child(actions))
            .on_click(move |event, window, cx| click_handler(event, window, cx))
            .on_mouse_down(MouseButton::Right, self.menu(menu_target));

        let header = if node_depth == 0 {
            header.into_any_element()
        } else {
            self.render_session_tree_child_with_rails(
                node_depth,
                ancestor_rails,
                is_last,
                header.into_any_element(),
            )
        };

        tree::node(
            self.tokens,
            self.disclosure_motions,
            &motion_key,
            header,
            children,
        )
    }
}
