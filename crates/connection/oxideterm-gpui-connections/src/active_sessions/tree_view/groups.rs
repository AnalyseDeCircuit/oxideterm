// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
impl SessionTree<'_> {
    pub(super) fn render_session_group_row(
        &self,
        row: &ActiveSessionSidebarRow,

        cx: &App,
    ) -> AnyElement {
        let Some(group) = row.group.as_ref() else {
            return div().into_any_element();
        };
        let expanded = self.active_sessions.group_expanded(row);
        let node_id = row.node_id.clone();
        // Group rows carry no selection target of their own. A folded
        // single-member user row is the record row's Host-view surface, so it
        // mirrors its member's selection; ownership keeps the selected
        // background while the accent bar marks row selection only.
        let focused = self.focus.groups.contains(&row.node_id);
        let member_target = if group.user_level && group.members.len() == 1 {
            Some(ActiveSessionSelectionTarget::Node(
                group.members[0].node_id.clone(),
            ))
        } else {
            None
        };
        let in_selection = member_target
            .as_ref()
            .is_some_and(|target| self.active_sessions.selection.selected.contains(target));
        let show_bar = self.show_batch_selection_bar(in_selection);
        let default_expanded = !group.user_level;

        let expand = Disclosure::Group {
            id: node_id.clone(),
            expanded: !expanded,
            default_expanded,
        };
        let chevron = expand.clone();
        let dispatch = self.active_sessions.dispatch.clone();
        let header = GroupHeader {
            id: &node_id.0,
            user_level: group.user_level,
            label: &group.label,
            connection_name: group.connection_name.as_deref(),
            expanded,
            focused,
            selected: show_bar,
            privacy_mode: self.privacy_mode,
        }
        .render(self.tokens, self.i18n, move |_, window, cx| {
            dispatch(SessionRequest::Expand(chevron.clone()), window, cx);
            cx.stop_propagation();
        });
        let single_member_menu = (group.user_level && group.members.len() == 1).then(|| {
            let member = &group.members[0];
            self.ssh_node_menu_target(
                &member.node_id,
                member.saved_connection_id.as_deref(),
                member.node_view.status(),
                cx,
            )
        });
        let single_member_actions = single_member_menu.as_ref().and_then(|target| {
            self.render_ssh_hover_actions(&format!("session-group-{}", node_id.0), target.clone())
        });
        let header = header
            .when_some(single_member_actions, |header, actions| {
                header.child(actions)
            })
            .on_click(self.click(member_target, Some(expand)))
            .on_mouse_down(
                MouseButton::Right,
                self.menu(single_member_menu.unwrap_or(SessionContextMenuTarget::Empty)),
            )
            .into_any_element();

        if !group.user_level {
            return header;
        }

        group::rows::user_row(
            self.tokens,
            self.disclosure_motions,
            &row.node_id.0,
            expanded,
            row.depth,
            row.is_last,
            header,
            &group.members,
            |member, depth, rails| {
                let label = (group.members.len() > 1)
                    .then(|| self.render_session_group_member_label(member, cx));
                let options = self.session_node_option_items(
                    &member.node_id,
                    &member.node_view,
                    member.saved_connection_id.as_deref(),
                    depth,
                    rails,
                    false,
                    cx,
                );
                (label, options)
            },
        )
    }

    pub(super) fn session_group_member_route(
        &self,
        member: &ActiveSessionSidebarRow,
    ) -> Option<String> {
        member.parent_id.as_ref()?;
        // Use the complete node-owned route, not a terminal pane or secret-bearing config.
        // Two routes can share the same final jump host in different private networks.
        let path = self.node_router.path_to_node(&member.node_id).ok()?;
        let endpoints = path
            .iter()
            .map(|id| {
                let node = self.node_router.node_metadata(id)?;
                Some(session_endpoint_label(
                    &node.username,
                    &node.host,
                    node.port,
                ))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(endpoints.join(" → "))
    }

    fn render_session_group_member_label(
        &self,
        member: &ActiveSessionSidebarRow,
        cx: &App,
    ) -> AnyElement {
        let mono_font_family = settings_mono_font_family(self.settings);
        let route = self.session_group_member_route(member).map(|r| {
            if self.privacy_mode {
                oxideterm_gpui_ui::mask_endpoint(&r)
            } else {
                r
            }
        });
        let endpoint = {
            let raw = session_endpoint_label(&member.username, &member.host, member.port);
            if self.privacy_mode {
                oxideterm_gpui_ui::mask_endpoint(&raw)
            } else {
                raw
            }
        };
        let member_title = if self.privacy_mode {
            oxideterm_gpui_ui::mask_display_name(&member.title, Some(&member.host))
        } else {
            member.title.clone()
        };
        let member_port_text = if self.privacy_mode {
            ":••••".to_string()
        } else {
            format!(":{}", member.port)
        };
        let tooltip = format!(
            "{}\n{}",
            member_title,
            route.as_deref().unwrap_or(&endpoint)
        );
        let tooltip_id = format!("session-group-member-{}", member.node_id.0);
        let leave_id = tooltip_id.clone();
        let member_target = ActiveSessionSelectionTarget::Node(member.node_id.clone());
        let in_selection = self
            .active_sessions
            .selection
            .selected
            .contains(&member_target);
        let show_bar = self.show_batch_selection_bar(in_selection);
        let owns_active_tab = self.focus.owns(&member.node_id);
        let enter = self.active_sessions.dispatch.clone();
        let leave = enter.clone();
        let menu_target = self.ssh_node_menu_target(
            &member.node_id,
            member.saved_connection_id.as_deref(),
            member.node_view.status(),
            cx,
        );
        let trailing_actions = self.render_ssh_hover_actions(
            &format!("session-member-{}", member.node_id.0),
            menu_target.clone(),
        );
        MemberLabel {
            id: &member.node_id.0,
            member_title,
            member_port_text,
            route,
            mono_font_family,
            in_selection: show_bar,
            owns_active_tab,
            dot_color: self
                .session_node_status(member.node_view.status())
                .dot_color,
        }
        .render(self.tokens)
        .when_some(trailing_actions, |row, actions| row.child(actions))
        .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
            enter(
                SessionRequest::Tooltip(tooltip_id.clone(), tooltip.clone(), event.position),
                window,
                cx,
            );
        })
        .on_hover(move |hovered: &bool, window, cx| {
            if !*hovered {
                leave(SessionRequest::Leave(leave_id.clone()), window, cx);
            }
        })
        .on_click(self.click(Some(member_target), None))
        .on_mouse_down(MouseButton::Right, self.menu(menu_target))
        .into_any_element()
    }
}
