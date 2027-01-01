// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashMap;

use gpui::{AnyElement, Context, Div, MouseButton, MouseDownEvent, div, prelude::*, px, rgb, rgba};
use oxideterm_gpui_ui::{
    context_menu::{
        ContextMenuActionableStyle, context_menu_action, context_menu_actionable_row,
        context_menu_backdrop, context_menu_event_boundary,
    },
    icons::LucideIcon,
    modal::rounded_shell_child_radius,
};

use super::{CanvasFrameInput, CanvasNodeTools, CanvasWindowRequest, ConnectionCanvasView};
use crate::{HostToolsTextRole, TOPOLOGY_PANEL_BORDER_ALPHA_50, TopologyNodeMenuState};

impl ConnectionCanvasView {
    pub(super) fn render_topology_menu_overlay(
        &self,
        menu: TopologyNodeMenuState,
        frame: &CanvasFrameInput,
        ssh_tools: &HashMap<String, CanvasNodeTools>,
        cx: &mut Context<Self>,
    ) -> Div {
        let dismiss = |this: &mut Self,
                       _event: &MouseDownEvent,
                       window: &mut gpui::Window,
                       cx: &mut Context<Self>| {
            this.request(CanvasWindowRequest::DismissOutsideMenu, window, cx);
            cx.stop_propagation();
        };
        context_menu_backdrop()
            .on_mouse_down(MouseButton::Left, cx.listener(dismiss))
            .on_mouse_down(MouseButton::Right, cx.listener(dismiss))
            .child(self.render_topology_node_action_menu(menu, frame, ssh_tools, cx))
    }

    fn render_topology_node_action_menu(
        &self,
        menu: TopologyNodeMenuState,
        frame: &CanvasFrameInput,
        ssh_tools: &HashMap<String, CanvasNodeTools>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = frame.tokens.ui;
        let is_connected = menu.view_status.is_connected();
        let node_id = menu.node_id.clone();
        let non_ssh_id = menu.non_ssh_id.clone();
        let menu_key = menu
            .node_id
            .as_ref()
            .map(|node_id| node_id.0.as_str())
            .or(menu.non_ssh_id.as_deref())
            .unwrap_or("unknown")
            .to_string();

        let navigate = node_id
            .clone()
            .map(CanvasWindowRequest::NavigateSession)
            .or_else(|| non_ssh_id.clone().map(CanvasWindowRequest::FocusNonSsh));
        let mut actions = div().py(px(4.0));
        if let Some(navigate) = navigate {
            actions = actions.child(self.render_topology_menu_action(
                LucideIcon::ExternalLink,
                theme.accent,
                frame.i18n.t("topology.menu.navigate_session"),
                frame,
                move |_| Some(navigate.clone()),
                cx,
            ));
        }

        if let Some(node_id) = node_id.as_ref().filter(|_| is_connected) {
            actions = actions.child(self.render_topology_menu_action(
                LucideIcon::Terminal,
                theme.success,
                frame.i18n.t("topology.menu.new_terminal"),
                frame,
                {
                    let node_id = node_id.clone();
                    move |event| {
                        Some(CanvasWindowRequest::OpenTerminal {
                            node_id: node_id.clone(),
                            split: event.modifiers.control,
                        })
                    }
                },
                cx,
            ));
            let tools = ssh_tools.get(&node_id.0).copied().unwrap_or_default();
            for (allowed, icon, color, label, request) in [
                (
                    tools.sftp,
                    LucideIcon::FolderOpen,
                    theme.warning,
                    frame.i18n.t("topology.menu.open_sftp"),
                    CanvasWindowRequest::OpenSftp(node_id.clone()),
                ),
                (
                    tools.port_forwarding,
                    LucideIcon::ArrowLeftRight,
                    theme.info,
                    frame.i18n.t("topology.menu.open_forwards"),
                    CanvasWindowRequest::OpenForwards(node_id.clone()),
                ),
                (
                    tools.ide,
                    LucideIcon::Code2,
                    theme.accent,
                    frame.i18n.t("topology.menu.open_ide"),
                    CanvasWindowRequest::OpenIde(node_id.clone()),
                ),
                (
                    tools.sftp && !self.workspace_preview,
                    LucideIcon::KeyRound,
                    theme.accent,
                    frame.i18n.t("topology.menu.deploy_public_key"),
                    CanvasWindowRequest::DeployPublicKey(node_id.clone()),
                ),
            ] {
                if !allowed {
                    continue;
                }
                actions = actions.child(self.render_topology_menu_action(
                    icon,
                    color,
                    label,
                    frame,
                    move |_| Some(request.clone()),
                    cx,
                ));
            }
        }

        if !self.workspace_preview
            && let Some(request) = node_id
                .map(CanvasWindowRequest::DisconnectSsh)
                .or_else(|| non_ssh_id.map(CanvasWindowRequest::DisconnectNonSsh))
        {
            actions = actions.child(self.render_topology_menu_action(
                LucideIcon::Power,
                theme.error,
                frame.i18n.t("topology.menu.disconnect"),
                frame,
                move |_| Some(request.clone()),
                cx,
            ));
        }

        let modern = frame.tokens.is_modern_shell();
        let menu_radius = if modern {
            frame.tokens.radii.modern_menu()
        } else {
            frame.tokens.radii.lg
        };
        let menu_border = if modern {
            oxideterm_gpui_ui::surface::modern_popover_border_color(&frame.tokens)
        } else {
            rgb(theme.border)
        };
        let menu_body = context_menu_event_boundary(
            div()
                .absolute()
                .left(px(menu.x))
                .top(px(menu.y))
                .w(px(228.0))
                .overflow_hidden()
                .rounded(px(menu_radius))
                .when(modern, |menu| menu.clip_rounded())
                .border_1()
                .border_color(menu_border)
                .bg(rgba((theme.bg_elevated << 8) | 0xf2))
                .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(
                    &frame.tokens,
                )),
        )
        .child(
            div()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(rgba((theme.border << 8) | TOPOLOGY_PANEL_BORDER_ALPHA_50))
                // Modern menu clips via `.clip_rounded()`; keep manual top rounding
                // only for classic mode.
                .when(!modern, |header| {
                    header.rounded_t(px(rounded_shell_child_radius(menu_radius)))
                })
                .bg(rgba((theme.bg << 8) | 0x80))
                .child(
                    div()
                        .w_full()
                        .truncate()
                        .text_size(px(frame.tokens.metrics.ui_text_xs))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(theme.text))
                        .child(frame.selectable_text.render_label(
                            HostToolsTextRole::PlainDocument,
                            "topology-menu-title",
                            menu_key.as_str(),
                            menu.name,
                            theme.text,
                            cx,
                        )),
                )
                .child(
                    div()
                        .w_full()
                        .truncate()
                        .font_family(frame.mono_font.clone())
                        .text_size(px(frame.tokens.metrics.ui_text_2xs))
                        .text_color(rgb(theme.text_muted))
                        .child(frame.selectable_text.render_label(
                            HostToolsTextRole::PlainDocument,
                            "topology-menu-host",
                            menu_key.as_str(),
                            menu.host,
                            theme.text_muted,
                            cx,
                        )),
                ),
        )
        .child(actions)
        .child(
            div()
                .px_3()
                .py(px(6.0))
                .border_t_1()
                .border_color(rgba((theme.border << 8) | TOPOLOGY_PANEL_BORDER_ALPHA_50))
                // Modern menu clips via `.clip_rounded()`; keep manual bottom rounding
                // only for classic mode.
                .when(!modern, |footer| {
                    footer.rounded_b(px(rounded_shell_child_radius(frame.tokens.radii.lg)))
                })
                .bg(rgba((theme.bg << 8) | 0x4d))
                .text_align(gpui::TextAlign::Center)
                .text_size(px(frame.tokens.metrics.ui_text_2xs))
                .text_color(rgb(theme.text_muted))
                .child(frame.selectable_text.render_label(
                    HostToolsTextRole::PlainDocument,
                    "topology-menu-close-hint",
                    "label",
                    frame.i18n.t("topology.menu.close_hint"),
                    theme.text_muted,
                    cx,
                )),
        )
        .into_any_element();

        div().child(menu_body).into_any_element()
    }

    fn render_topology_menu_action(
        &self,
        icon: LucideIcon,
        icon_color: u32,
        label: String,
        frame: &CanvasFrameInput,
        request: impl Fn(&MouseDownEvent) -> Option<CanvasWindowRequest> + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = frame.tokens.ui;
        let label_key = label.clone();
        let item = div()
            .w_full()
            .px_3()
            .py_2()
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(frame.tokens.metrics.ui_text_sm))
            .text_color(rgb(theme.text_muted))
            .child(Self::render_lucide_icon(icon, 16.0, rgb(icon_color)))
            .child(frame.selectable_text.render_label(
                HostToolsTextRole::NonSelectable,
                "topology-menu-action-label",
                label_key,
                label,
                theme.text_muted,
                cx,
            ));
        let item = context_menu_actionable_row(
            item,
            false,
            false,
            ContextMenuActionableStyle {
                hover_background: Some(rgba((theme.accent << 8) | 0x1a)),
                hover_text_color: Some(rgb(theme.text)),
            },
        );
        context_menu_action(
            item,
            false,
            false,
            cx.listener(move |this, event, window, cx| {
                this.host_tools.update(cx, |host_tools, cx| {
                    host_tools.dismiss_topology_menu(cx);
                });
                if let Some(request) = request(event) {
                    this.request(request, window, cx);
                }
                cx.stop_propagation();
            }),
        )
        .into_any_element()
    }
}
