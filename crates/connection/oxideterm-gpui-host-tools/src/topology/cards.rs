// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::rc::Rc;

use gpui::{
    AnyElement, App, BoxShadow, CursorStyle, Div, FontWeight, MouseButton, MouseDownEvent,
    ParentElement, SharedString, Styled, Window, div, point, prelude::*, px, rgb, rgba, svg,
};
use oxideterm_connection_monitor::format_bytes;
use oxideterm_gpui_ui::{
    button::IconButtonOptions, icons::LucideIcon, modal::rounded_shell_child_radius,
    surface::theme_card_shadow,
};
use oxideterm_theme::ThemeTokens;
use oxideterm_topology::{
    CANVAS_HOST_FORWARD_ROW_HEIGHT, CANVAS_HOST_HEADER_HEIGHT,
    CANVAS_HOST_NO_FORWARDS_FOOTER_HEIGHT, CANVAS_HOST_SECTION_LABEL_HEIGHT,
    CANVAS_LOCAL_HEADER_HEIGHT, CANVAS_LOCAL_NODE_ID, CanvasForwardKind, CanvasForwardRule,
    CanvasForwardState, CanvasHostNode, CanvasLocalHub, CanvasSide, ConnectionTopologyStatus,
    NodeId,
};

use super::wires::{canvas_view_status_color, forward_wire_color};
use crate::{
    HostToolsText, HostToolsTextRole, TopologyTransform,
    helpers::host_tools_scoped_tooltip_icon_button,
};

#[derive(Clone, Copy, Default)]
pub struct LocalGatewayTelemetry {
    pub active_connections: usize,
    pub idle_connections: usize,
    pub terminals: usize,
    pub local_terminals: usize,
    pub sftp_sessions: usize,
    pub ide_projects: usize,
    pub total_bytes_sent: u64,
    pub total_bytes_received: u64,
}

#[derive(Clone, Default)]
pub struct CanvasLabels {
    pub workspace_preview: bool,
    pub local_machine: String,
    pub pool_label: String,
    pub forwards_heading: String,
    pub terminals_label: String,
    pub local_shells_label: String,
    pub sftp_label: String,
    pub ide_label: String,
    pub status_active: String,
    pub status_idle: String,
    pub status_connecting: String,
    pub status_reconnecting: String,
    pub status_link_down: String,
    pub status_error: String,
    pub fwd_active: String,
    pub fwd_starting: String,
    pub fwd_stopped: String,
    pub fwd_error: String,
    pub fwd_suspended: String,
    pub ssh_label: String,
    pub no_forwards_session: String,
    pub jump_hop_prefix: String,
    pub tip_new_terminal: String,
    pub tip_open_sftp: String,
    pub tip_open_forwards: String,
    pub tip_open_ide: String,
    pub tip_focus_session: String,
    pub tip_more_actions: String,
    pub tip_start_forward: String,
    pub tip_stop_forward: String,
}

#[derive(Clone)]
pub struct CanvasActions {
    pub on_begin_node_drag: Rc<dyn Fn(String, &MouseDownEvent, &mut Window, &mut App)>,
    pub on_select_node: Rc<dyn Fn(String, &mut App)>,
    pub on_hover_node: Rc<dyn Fn(Option<String>, &mut App)>,
    pub on_hover_forward: Rc<dyn Fn(Option<String>, &mut App)>,
    pub on_open_terminal: Rc<dyn Fn(NodeId, &MouseDownEvent, &mut Window, &mut App)>,
    pub on_open_sftp: Rc<dyn Fn(NodeId, &mut Window, &mut App)>,
    pub on_open_forwards: Rc<dyn Fn(NodeId, &mut Window, &mut App)>,
    pub on_open_ide: Rc<dyn Fn(NodeId, &mut Window, &mut App)>,
    pub on_focus_non_ssh_node: Rc<dyn Fn(String, &mut Window, &mut App)>,
    pub on_open_node_menu: Rc<dyn Fn(&str, &MouseDownEvent, &mut Window, &mut App)>,
    pub on_toggle_forward: Rc<dyn Fn(NodeId, String, String, bool, &mut Window, &mut App)>,
}

fn scaled_px(value: f32, k: f32) -> f32 {
    (value * k).max(1.0)
}

fn scaled_text(value: f32, k: f32) -> f32 {
    (value * k).clamp(8.5, 22.0)
}

fn is_light_bg(color: u32) -> bool {
    let r = (color >> 16) & 0xff;
    let g = (color >> 8) & 0xff;
    let b = color & 0xff;
    (r * 299 + g * 587 + b * 114) >= 145_000
}

fn card_shell_surface(
    tokens: &ThemeTokens,
    has_background: bool,
    selected: bool,
    hovered: bool,
    dimmed: bool,
    radius: f32,
) -> Div {
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    let is_light = is_light_bg(theme.bg);
    let bg_alpha = if has_background {
        0xeb
    } else if is_light {
        0xfd
    } else {
        0xf8
    };
    let border_color = if selected {
        rgba((theme.accent << 8) | 0xe8)
    } else if hovered {
        rgba((theme.accent << 8) | 0x88)
    } else if modern {
        oxideterm_gpui_ui::modern_popover_border_color(tokens)
    } else {
        rgba((theme.border << 8) | if is_light { 0xc0 } else { 0xa0 })
    };
    let shadow = if selected {
        vec![BoxShadow {
            color: rgba((theme.accent << 8) | 0x38).into(),
            offset: point(px(0.0), px(0.0)),
            blur_radius: px(10.0),
            spread_radius: px(1.0),
            inset: false,
        }]
    } else if modern {
        oxideterm_gpui_ui::modern_pill_shadow(tokens)
    } else {
        theme_card_shadow(tokens)
    };

    div()
        .bg(rgba((theme.bg_elevated << 8) | bg_alpha))
        .border_1()
        .border_color(border_color)
        .rounded(px(radius))
        .when(modern, |card| card.clip_rounded())
        .shadow(shadow)
        .when(dimmed, |card| card.opacity(0.36))
}

#[allow(clippy::too_many_arguments)]
pub fn render_local_hub_card(
    tokens: &ThemeTokens,
    has_background: bool,
    transform: TopologyTransform,
    local: &CanvasLocalHub,
    telemetry: LocalGatewayTelemetry,
    selected: bool,
    hovered: bool,
    mono_font: &str,
    labels: &CanvasLabels,
    selectable_text: &HostToolsText,
    actions: &CanvasActions,
    cx: &mut App,
) -> AnyElement {
    let theme = tokens.ui;
    let k = transform.k;
    let x = local.x * k + transform.x;
    let y = local.y * k + transform.y;
    let w = local.width * k;
    let h = local.height * k;
    let radius = (tokens.radii.lg * k).max(6.0);
    let mono_family: SharedString = mono_font.to_owned().into();
    let has_left_ports = !local.left_handles.is_empty();
    let has_right_ports = !local.right_handles.is_empty();

    let on_begin_drag = actions.on_begin_node_drag.clone();
    let on_select = actions.on_select_node.clone();
    let on_hover = actions.on_hover_node.clone();

    let mut card = card_shell_surface(tokens, has_background, selected, hovered, false, radius)
        .id("runtime-canvas-local-hub")
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(w))
        .h(px(h))
        .overflow_hidden()
        .cursor(CursorStyle::PointingHand)
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            on_select(CANVAS_LOCAL_NODE_ID.to_string(), cx);
            on_begin_drag(CANVAS_LOCAL_NODE_ID.to_string(), event, window, cx);
            cx.stop_propagation();
        })
        .on_hover(move |hovering, _window, cx| {
            if *hovering {
                on_hover(Some(CANVAS_LOCAL_NODE_ID.to_string()), cx);
            } else {
                on_hover(None, cx);
            }
        });

    // Docked header band with subtle icon badge and contextual status pill.
    let header = div()
        .h(px(CANVAS_LOCAL_HEADER_HEIGHT * k))
        .w_full()
        .px(px(scaled_px(10.0, k)))
        .when(!tokens.is_modern_shell(), |header| {
            header.rounded_t(px(rounded_shell_child_radius(radius)))
        })
        .bg(rgba((theme.bg_panel << 8) | 0xe4))
        .border_b_1()
        .border_color(rgba((theme.border << 8) | 0x70))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(scaled_px(8.0, k)))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(scaled_px(7.0, k)))
                .child(
                    div()
                        .w(px(scaled_px(22.0, k)))
                        .h(px(scaled_px(22.0, k)))
                        .rounded(px(scaled_px(tokens.radii.sm, k)))
                        .bg(rgba((theme.accent << 8) | 0x1a))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            svg()
                                .path(LucideIcon::Monitor.path())
                                .size(px(scaled_px(13.0, k)))
                                .text_color(rgb(theme.accent)),
                        ),
                )
                .child(
                    div()
                        .text_size(px(scaled_text(12.5, k)))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme.text_heading))
                        .child(selectable_text.render_label(
                            HostToolsTextRole::NonSelectable,
                            "runtime-canvas-local",
                            "title",
                            labels.local_machine.clone(),
                            theme.text_heading,
                            cx,
                        )),
                ),
        )
        .when(local.total_forward_count > 0, |hdr| {
            hdr.child(
                div()
                    .px(px(scaled_px(6.0, k)))
                    .py(px(scaled_px(1.5, k)))
                    .rounded(px(scaled_px(tokens.radii.sm, k)))
                    .bg(rgba((theme.accent << 8) | 0x1c))
                    .border_1()
                    .border_color(rgba((theme.accent << 8) | 0x55))
                    .font_family(mono_family.clone())
                    .text_size(px(scaled_text(9.5, k)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(theme.accent))
                    .child(format!(
                        "{}/{}",
                        local.active_forward_count, local.total_forward_count
                    )),
            )
        });

    card = card.child(header);

    // Compact 2x2 telemetry tiles inside Local Gateway so card space is balanced
    // without awkward trailing dead space.
    let left_pad = if has_left_ports {
        scaled_px(54.0, k)
    } else {
        scaled_px(10.0, k)
    };
    let right_pad = if has_right_ports {
        scaled_px(54.0, k)
    } else {
        scaled_px(10.0, k)
    };

    let metric_tile = |label: String, value: String, value_color: u32| {
        div()
            .flex_1()
            .min_w_0()
            .px(px(scaled_px(8.0, k)))
            .py(px(scaled_px(5.5, k)))
            .rounded(px(scaled_px(tokens.radii.sm, k)))
            .bg(rgba((theme.bg_sunken << 8) | 0x99))
            .border_1()
            .border_color(rgba((theme.border << 8) | 0x45))
            .flex()
            .flex_col()
            .gap(px(scaled_px(2.0, k)))
            .child(
                div()
                    .truncate()
                    .text_size(px(scaled_text(9.0, k)))
                    .text_color(rgb(theme.text_muted))
                    .child(label),
            )
            .child(
                div()
                    .truncate()
                    .font_family(mono_family.clone())
                    .text_size(px(scaled_text(12.0, k)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(value_color))
                    .child(value),
            )
    };

    let pool_value = if telemetry.idle_connections > 0 {
        format!(
            "{} / {}",
            telemetry.active_connections, telemetry.idle_connections
        )
    } else {
        telemetry.active_connections.to_string()
    };
    let terminal_value = if telemetry.local_terminals > 0 {
        format!("{}+{}", telemetry.terminals, telemetry.local_terminals)
    } else {
        telemetry.terminals.to_string()
    };
    let fourth_tile = if labels.workspace_preview
        || (telemetry.ide_projects > 0 && local.total_forward_count == 0)
    {
        metric_tile(
            labels.ide_label.clone(),
            telemetry.ide_projects.to_string(),
            theme.accent,
        )
    } else {
        metric_tile(
            labels.forwards_heading.clone(),
            if local.total_forward_count > 0 {
                format!(
                    "{}/{}",
                    local.active_forward_count, local.total_forward_count
                )
            } else {
                "0".to_string()
            },
            if local.active_forward_count > 0 {
                theme.accent
            } else {
                theme.text_muted
            },
        )
    };

    let mut telemetry_body = div()
        .flex_1()
        .w_full()
        .pl(px(left_pad))
        .pr(px(right_pad))
        .py(px(scaled_px(8.0, k)))
        .flex()
        .flex_col()
        .justify_between()
        .gap(px(scaled_px(6.0, k)))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(scaled_px(6.0, k)))
                .child(
                    div()
                        .flex()
                        .gap(px(scaled_px(6.0, k)))
                        .child(metric_tile(
                            labels.pool_label.clone(),
                            pool_value,
                            if telemetry.active_connections > 0 {
                                theme.success
                            } else {
                                theme.text_heading
                            },
                        ))
                        .child(metric_tile(
                            labels.terminals_label.clone(),
                            terminal_value,
                            theme.text_heading,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(scaled_px(6.0, k)))
                        .child(metric_tile(
                            labels.sftp_label.clone(),
                            telemetry.sftp_sessions.to_string(),
                            if telemetry.sftp_sessions > 0 {
                                theme.text_heading
                            } else {
                                theme.text_muted
                            },
                        ))
                        .child(fourth_tile),
                ),
        );

    if telemetry.total_bytes_sent > 0 || telemetry.total_bytes_received > 0 {
        telemetry_body = telemetry_body.child(
            div()
                .pt(px(scaled_px(4.0, k)))
                .border_t_1()
                .border_color(rgba((theme.border << 8) | 0x45))
                .font_family(mono_family.clone())
                .text_size(px(scaled_text(9.0, k)))
                .text_color(rgb(theme.text_muted))
                .child(format!(
                    "↑ {}  ↓ {}",
                    format_bytes(telemetry.total_bytes_sent),
                    format_bytes(telemetry.total_bytes_received)
                )),
        );
    }

    card = card.child(telemetry_body);

    // Edge port anchor tabs aligned with wire Y positions
    let render_port_tab = |side: CanvasSide,
                           anchor_y: f32,
                           port: u16,
                           kind: CanvasForwardKind,
                           state: CanvasForwardState| {
        let color = forward_wire_color(kind, state, &theme);
        let live = state.is_live();
        let tab = div()
            .absolute()
            .top(px((anchor_y - 10.0) * k))
            .h(px(scaled_px(20.0, k)))
            .px(px(scaled_px(5.5, k)))
            .rounded(px(scaled_px(tokens.radii.sm, k)))
            .border_1()
            .border_color(rgba((color << 8) | if live { 0x80 } else { 0x55 }))
            .bg(rgba(
                (if live { color } else { theme.bg_sunken } << 8) | if live { 0x1a } else { 0xcc },
            ))
            .flex()
            .items_center()
            .justify_center()
            .font_family(mono_family.clone())
            .text_size(px(scaled_text(9.5, k)))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(if live { color } else { theme.text_muted }))
            .child(port.to_string());
        match side {
            CanvasSide::Left => tab.left(px(scaled_px(4.0, k))),
            CanvasSide::Right | CanvasSide::Top | CanvasSide::Bottom => {
                tab.right(px(scaled_px(4.0, k)))
            }
        }
    };

    for handle in &local.left_handles {
        card = card.child(render_port_tab(
            CanvasSide::Left,
            handle.anchor_y,
            handle.port,
            handle.kind,
            handle.state,
        ));
    }
    for handle in &local.right_handles {
        card = card.child(render_port_tab(
            CanvasSide::Right,
            handle.anchor_y,
            handle.port,
            handle.kind,
            handle.state,
        ));
    }

    card.into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub fn render_host_matrix_card(
    tokens: &ThemeTokens,
    has_background: bool,
    transform: TopologyTransform,
    host: &CanvasHostNode,
    selected: bool,
    hovered: bool,
    hovered_forward_id: Option<&str>,
    dimmed: bool,
    node_tools: crate::CanvasNodeTools,
    ssh_tools: &std::collections::HashMap<String, crate::CanvasNodeTools>,
    mono_font: &str,
    labels: &CanvasLabels,
    selectable_text: &HostToolsText,
    actions: &CanvasActions,
    cx: &mut App,
) -> AnyElement {
    let theme = tokens.ui;
    let k = transform.k;
    let x = host.x * k + transform.x;
    let y = host.y * k + transform.y;
    let w = host.width * k;
    let h = host.height * k;
    let radius = (tokens.radii.lg * k).max(6.0);
    let mono_family: SharedString = mono_font.to_owned().into();
    let status_color = canvas_view_status_color(host.view_status, &theme);
    let conn_id = host.connection_id.clone();

    let on_begin_drag = actions.on_begin_node_drag.clone();
    let on_select = actions.on_select_node.clone();
    let on_hover = actions.on_hover_node.clone();

    let mut card = card_shell_surface(tokens, has_background, selected, hovered, dimmed, radius)
        .id(gpui::ElementId::from((
            gpui::ElementId::from("runtime-canvas-host"),
            conn_id.clone(),
        )))
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(w))
        .h(px(h))
        .overflow_hidden()
        .cursor(CursorStyle::PointingHand)
        .flex()
        .flex_col()
        .on_mouse_down(MouseButton::Left, {
            let conn_id = conn_id.clone();
            let on_select = on_select.clone();
            move |event, window, cx| {
                on_select(conn_id.clone(), cx);
                on_begin_drag(conn_id.clone(), event, window, cx);
                cx.stop_propagation();
            }
        })
        .on_mouse_down(MouseButton::Right, {
            let conn_id = conn_id.clone();
            let on_open_node_menu = actions.on_open_node_menu.clone();
            move |event, window, cx| {
                on_select(conn_id.clone(), cx);
                on_open_node_menu(&conn_id, event, window, cx);
                cx.stop_propagation();
            }
        })
        .on_hover({
            let conn_id = conn_id.clone();
            move |hovering, _window, cx| {
                if *hovering {
                    on_hover(Some(conn_id.clone()), cx);
                } else {
                    on_hover(None, cx);
                }
            }
        });

    // OxideTerm header band with subtle status accent bar on top
    let header_icon = if host.depth > 0 {
        LucideIcon::Server.path()
    } else {
        LucideIcon::Network.path()
    };
    let host_addr = host.detail_subtitle.clone().unwrap_or_else(|| {
        if host.host.is_empty() {
            host.protocol_badge.clone().unwrap_or_default()
        } else if host.username.is_empty() && host.port == 0 {
            host.host.clone()
        } else if host.username.is_empty() {
            format!("{}:{}", host.host, host.port)
        } else {
            format!("{}@{}:{}", host.username, host.host, host.port)
        }
    });

    let mut action_strip = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(scaled_px(2.0, k)));

    if let Some(node_id) = host.node_id.clone().map(NodeId::new) {
        let connected = host.view_status.is_connected();
        let btn_size = scaled_px(22.0, k);
        let icon_size = scaled_px(12.5, k);

        action_strip = action_strip.child(render_card_action_button(
            tokens,
            LucideIcon::Terminal.path(),
            icon_size,
            btn_size,
            rgb(if connected {
                theme.success
            } else {
                theme.text_muted
            }),
            !connected,
            labels.tip_new_terminal.clone(),
            gpui::ElementId::from((gpui::ElementId::from("canvas-term"), conn_id.clone())),
            host.consumers.terminals,
            mono_family.clone(),
            k,
            {
                let node_id = node_id.clone();
                let on_open_terminal = actions.on_open_terminal.clone();
                move |event, window, cx| {
                    on_open_terminal(node_id.clone(), event, window, cx);
                }
            },
        ));

        if node_tools.sftp {
            action_strip = action_strip.child(render_card_action_button(
                tokens,
                LucideIcon::FolderOpen.path(),
                icon_size,
                btn_size,
                rgb(if connected {
                    theme.warning
                } else {
                    theme.text_muted
                }),
                !connected,
                labels.tip_open_sftp.clone(),
                gpui::ElementId::from((gpui::ElementId::from("canvas-sftp"), conn_id.clone())),
                host.consumers.sftp,
                mono_family.clone(),
                k,
                {
                    let node_id = node_id.clone();
                    let on_open_sftp = actions.on_open_sftp.clone();
                    move |_event, window, cx| {
                        on_open_sftp(node_id.clone(), window, cx);
                    }
                },
            ));
        }

        if node_tools.port_forwarding {
            action_strip = action_strip.child(render_card_action_button(
                tokens,
                LucideIcon::ArrowLeftRight.path(),
                icon_size,
                btn_size,
                rgb(theme.info),
                false,
                labels.tip_open_forwards.clone(),
                gpui::ElementId::from((gpui::ElementId::from("canvas-fwd"), conn_id.clone())),
                host.forwards.iter().filter(|f| f.state.is_live()).count(),
                mono_family.clone(),
                k,
                {
                    let node_id = node_id.clone();
                    let on_open_forwards = actions.on_open_forwards.clone();
                    move |_event, window, cx| {
                        on_open_forwards(node_id.clone(), window, cx);
                    }
                },
            ));
        }

        if node_tools.ide && host.ide_count > 0 {
            action_strip = action_strip.child(render_card_action_button(
                tokens,
                LucideIcon::Code2.path(),
                icon_size,
                btn_size,
                rgb(theme.accent),
                !connected,
                labels.tip_open_ide.clone(),
                gpui::ElementId::from((gpui::ElementId::from("canvas-ide"), conn_id.clone())),
                host.ide_count,
                mono_family.clone(),
                k,
                {
                    let on_open_ide = actions.on_open_ide.clone();
                    move |_event, window, cx| {
                        on_open_ide(node_id.clone(), window, cx);
                    }
                },
            ));
        }
    } else if let Some(non_ssh_id) = host.non_ssh_id.clone() {
        let btn_size = scaled_px(22.0, k);
        let icon_size = scaled_px(12.5, k);
        let on_focus_non_ssh = actions.on_focus_non_ssh_node.clone();
        action_strip = action_strip.child(host_tools_scoped_tooltip_icon_button(
            tokens,
            LucideIcon::ExternalLink.path(),
            icon_size,
            rgb(theme.accent),
            IconButtonOptions::compact(btn_size),
            labels.tip_focus_session.clone(),
            gpui::ElementId::from((gpui::ElementId::from("canvas-focus"), conn_id.clone())),
            true,
            move |_event, window, cx| {
                on_focus_non_ssh(non_ssh_id.clone(), window, cx);
                cx.stop_propagation();
            },
        ));
    }

    action_strip = action_strip.child(host_tools_scoped_tooltip_icon_button(
        tokens,
        LucideIcon::MoreVertical.path(),
        scaled_px(13.0, k),
        rgb(theme.text_muted),
        IconButtonOptions::compact(scaled_px(22.0, k)),
        labels.tip_more_actions.clone(),
        gpui::ElementId::from((gpui::ElementId::from("canvas-menu"), conn_id.clone())),
        true,
        {
            let conn_id = conn_id.clone();
            let on_open_node_menu = actions.on_open_node_menu.clone();
            move |event, window, cx| {
                on_open_node_menu(&conn_id, event, window, cx);
                cx.stop_propagation();
            }
        },
    ));

    let display_name = if oxideterm_gpui_ui::privacy_mask_dashboard_names() {
        oxideterm_gpui_ui::MASKED_PLACEHOLDER.to_string()
    } else if oxideterm_gpui_ui::privacy_mode_enabled() {
        oxideterm_gpui_ui::mask_display_name(
            &host.display_name,
            (!host.host.is_empty()).then_some(host.host.as_str()),
        )
    } else {
        host.display_name.clone()
    };
    let display_host_addr = oxideterm_gpui_ui::mask_if_privacy_endpoint(&host_addr);
    let show_subtitle = !host_addr.is_empty() && host_addr != host.display_name;
    let status_bar_h = 2.0_f32;
    let header = div()
        .h(px(CANVAS_HOST_HEADER_HEIGHT * k))
        .w_full()
        .when(!tokens.is_modern_shell(), |header| {
            header.rounded_t(px(rounded_shell_child_radius(radius)))
        })
        .bg(rgba((theme.bg_panel << 8) | 0xdc))
        // Draw the top status accent via GPUI's rounded quad border rather than
        // a flat child strip because GPUI's `overflow_hidden` clips rectangularly.
        .border_t(px((status_bar_h * k).max(1.5)))
        .border_color(rgba((status_color << 8) | 0xd8))
        .flex()
        .flex_col()
        .child(
            div()
                .flex_1()
                .w_full()
                .px(px(scaled_px(10.0, k)))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(scaled_px(8.0, k)))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap(px(scaled_px(8.0, k)))
                        .child(
                            div()
                                .flex_none()
                                .w(px(scaled_px(24.0, k)))
                                .h(px(scaled_px(24.0, k)))
                                .rounded(px(scaled_px(tokens.radii.sm, k)))
                                .bg(rgba((status_color << 8) | 0x1a))
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(
                                    svg()
                                        .path(header_icon)
                                        .size(px(scaled_px(13.5, k)))
                                        .text_color(rgb(status_color)),
                                ),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(scaled_px(1.5, k)))
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(scaled_px(5.0, k)))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(scaled_text(12.5, k)))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(rgb(theme.text_heading))
                                                .child(selectable_text.render_label(
                                                    HostToolsTextRole::NonSelectable,
                                                    "runtime-canvas-host-title",
                                                    conn_id.clone(),
                                                    display_name,
                                                    theme.text_heading,
                                                    cx,
                                                )),
                                        )
                                        .when_some(
                                            host.protocol_badge.clone(),
                                            |title_row, badge| {
                                                title_row.child(
                                                    div()
                                                        .flex_none()
                                                        .px(px(scaled_px(4.5, k)))
                                                        .py(px(scaled_px(1.0, k)))
                                                        .rounded(px(scaled_px(tokens.radii.sm, k)))
                                                        .bg(rgba((theme.bg_sunken << 8) | 0xe6))
                                                        .text_size(px(scaled_text(8.5, k)))
                                                        .font_family(mono_family.clone())
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(rgb(theme.text_muted))
                                                        .child(badge),
                                                )
                                            },
                                        )
                                        .when(host.depth > 0, |title_row| {
                                            title_row.child(
                                                div()
                                                    .flex_none()
                                                    .px(px(scaled_px(4.5, k)))
                                                    .py(px(scaled_px(1.0, k)))
                                                    .rounded(px(scaled_px(tokens.radii.sm, k)))
                                                    .bg(rgba((theme.accent << 8) | 0x1c))
                                                    .text_size(px(scaled_text(8.5, k)))
                                                    .font_family(mono_family.clone())
                                                    .text_color(rgb(theme.accent))
                                                    .child(format!(
                                                        "{}{}",
                                                        labels.jump_hop_prefix, host.depth
                                                    )),
                                            )
                                        }),
                                )
                                .when(show_subtitle, |col| {
                                    col.child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .font_family(mono_family.clone())
                                            .text_size(px(scaled_text(10.0, k)))
                                            .text_color(rgb(theme.text_muted))
                                            .child(selectable_text.render_label(
                                                HostToolsTextRole::NonSelectable,
                                                "runtime-canvas-host-addr",
                                                conn_id.clone(),
                                                display_host_addr,
                                                theme.text_muted,
                                                cx,
                                            )),
                                    )
                                }),
                        ),
                )
                .child(action_strip),
        )
        .child(
            div()
                .h(px(1.0))
                .w_full()
                .bg(rgba((theme.border << 8) | 0x66)),
        );

    card = card.child(header);

    if host.forwards.is_empty() {
        let is_ssh_node = host.node_id.is_some();
        let status_label = host_status_text(host.status, labels);
        let consumer_chip = |icon: &'static str, count: usize, color: u32| {
            div()
                .flex_none()
                .px(px(scaled_px(5.0, k)))
                .py(px(scaled_px(1.5, k)))
                .rounded(px(scaled_px(tokens.radii.sm, k)))
                .bg(rgba((theme.bg_sunken << 8) | 0xb8))
                .flex()
                .items_center()
                .gap(px(scaled_px(3.5, k)))
                .child(
                    svg()
                        .path(icon)
                        .size(px(scaled_px(10.0, k)))
                        .text_color(rgb(color)),
                )
                .child(
                    div()
                        .font_family(mono_family.clone())
                        .text_size(px(scaled_text(9.5, k)))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(theme.text))
                        .child(count.to_string()),
                )
        };
        let mut consumer_chips = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(scaled_px(4.0, k)));
        if is_ssh_node {
            if host.consumers.terminals > 0 {
                consumer_chips = consumer_chips.child(consumer_chip(
                    LucideIcon::Terminal.path(),
                    host.consumers.terminals,
                    theme.success,
                ));
            }
            if host.consumers.sftp > 0 {
                consumer_chips = consumer_chips.child(consumer_chip(
                    LucideIcon::FolderOpen.path(),
                    host.consumers.sftp,
                    theme.warning,
                ));
            }
            if host.ide_count > 0 {
                consumer_chips = consumer_chips.child(consumer_chip(
                    LucideIcon::Code2.path(),
                    host.ide_count,
                    theme.accent,
                ));
            }
        }
        let footer = div()
            .h(px(CANVAS_HOST_NO_FORWARDS_FOOTER_HEIGHT * k))
            .w_full()
            .px(px(scaled_px(10.0, k)))
            .border_t_1()
            .border_color(rgba((theme.border << 8) | 0x45))
            .when(!tokens.is_modern_shell(), |footer| {
                footer.rounded_b(px(rounded_shell_child_radius(radius)))
            })
            .flex()
            .items_center()
            .justify_between()
            .gap(px(scaled_px(8.0, k)))
            .child(
                div()
                    .px(px(scaled_px(6.0, k)))
                    .py(px(scaled_px(2.0, k)))
                    .rounded(px(scaled_px(tokens.radii.sm, k)))
                    .bg(rgba((status_color << 8) | 0x16))
                    .flex()
                    .items_center()
                    .gap(px(scaled_px(5.0, k)))
                    .child(
                        div()
                            .w(px(scaled_px(5.5, k)))
                            .h(px(scaled_px(5.5, k)))
                            .rounded_full()
                            .bg(rgb(status_color)),
                    )
                    .child(
                        div()
                            .text_size(px(scaled_text(10.0, k)))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(status_color))
                            .child(status_label.to_string()),
                    ),
            )
            .child(consumer_chips);
        card = card.child(footer);
    } else {
        let active_cnt = host.forwards.iter().filter(|f| f.state.is_live()).count();
        let section_header = div()
            .h(px(CANVAS_HOST_SECTION_LABEL_HEIGHT * k))
            .w_full()
            .px(px(scaled_px(12.0, k)))
            .bg(rgba((theme.bg_sunken << 8) | 0x66))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(px(scaled_text(10.0, k)))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(theme.text_muted))
                    .child(labels.forwards_heading.clone()),
            )
            .child(
                div()
                    .font_family(mono_family.clone())
                    .text_size(px(scaled_text(10.0, k)))
                    .text_color(rgb(theme.text_muted))
                    .child(format!("{}/{}", active_cnt, host.forwards.len())),
            );
        card = card.child(section_header);

        for fwd in &host.forwards {
            // Multiple logical nodes can share one physical card, so resolve
            // start availability against the forward row's owning node first.
            let can_start_forward = (!fwd.session_id.is_empty())
                .then(|| ssh_tools.get(&fwd.session_id))
                .flatten()
                .map_or(node_tools.port_forwarding, |tools| tools.port_forwarding);
            let row = render_forward_row(
                tokens,
                k,
                host,
                fwd,
                hovered_forward_id == Some(fwd.id.as_str()),
                can_start_forward,
                &mono_family,
                labels,
                actions,
            );
            card = card.child(row);
        }
    }

    card.into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_card_action_button(
    tokens: &ThemeTokens,
    icon_path: &'static str,
    icon_size: f32,
    button_size: f32,
    icon_color: gpui::Rgba,
    disabled: bool,
    tooltip: String,
    element_id: gpui::ElementId,
    count: usize,
    mono_font: SharedString,
    k: f32,
    on_press: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    // Counts now live in the clean consumer chips in the footer rather than
    // cluttered bordered boxes beside header action buttons.
    let _ = (count, mono_font, k);
    host_tools_scoped_tooltip_icon_button(
        tokens,
        icon_path,
        icon_size,
        icon_color,
        IconButtonOptions {
            disabled,
            ..IconButtonOptions::compact(button_size)
        },
        tooltip,
        element_id,
        true,
        move |event, window, cx| {
            on_press(event, window, cx);
            cx.stop_propagation();
        },
    )
}

#[allow(clippy::too_many_arguments)]
fn render_forward_row(
    tokens: &ThemeTokens,
    k: f32,
    host: &CanvasHostNode,
    fwd: &CanvasForwardRule,
    hovered: bool,
    can_start_forward: bool,
    mono_family: &SharedString,
    labels: &CanvasLabels,
    actions: &CanvasActions,
) -> AnyElement {
    let theme = tokens.ui;
    let accent = forward_wire_color(fwd.kind, fwd.state, &theme);
    let live = fwd.state.is_live();

    let title = if !fwd.description.trim().is_empty() {
        fwd.description.clone()
    } else {
        match fwd.kind {
            CanvasForwardKind::Dynamic => format!("SOCKS5 :{}", fwd.bind_port),
            CanvasForwardKind::Local | CanvasForwardKind::Remote => {
                format!("{}:{}", fwd.target_host, fwd.target_port)
            }
        }
    };

    let (kind_tag, endpoint_mapping) = match fwd.kind {
        CanvasForwardKind::Local => (
            "L",
            format!(
                "{}:{} → {}:{}",
                fwd.bind_address, fwd.bind_port, fwd.target_host, fwd.target_port
            ),
        ),
        CanvasForwardKind::Remote => (
            "R",
            format!(
                "{}:{} ← {}:{}",
                fwd.target_host, fwd.target_port, fwd.bind_address, fwd.bind_port
            ),
        ),
        CanvasForwardKind::Dynamic => (
            "D",
            format!(
                "{}:{} → {} :{}",
                fwd.bind_address, fwd.bind_port, labels.ssh_label, host.port
            ),
        ),
    };

    let (status_label, status_color) = match fwd.state {
        CanvasForwardState::Active => (&labels.fwd_active, accent),
        CanvasForwardState::Starting => (&labels.fwd_starting, accent),
        CanvasForwardState::Stopped => (&labels.fwd_stopped, theme.text_muted),
        CanvasForwardState::Error => (&labels.fwd_error, theme.error),
        CanvasForwardState::Suspended => (&labels.fwd_suspended, theme.warning),
    };

    let traffic = format!(
        "↑{} ↓{}",
        format_bytes(fwd.bytes_sent),
        format_bytes(fwd.bytes_received)
    );

    let on_hover_fwd = actions.on_hover_forward.clone();
    let on_toggle_fwd = actions.on_toggle_forward.clone();
    let fwd_id = fwd.id.clone();

    let (toggle_icon, toggle_color, toggle_tip) = if live {
        (
            LucideIcon::Square.path(),
            rgb(theme.error),
            labels.tip_stop_forward.clone(),
        )
    } else {
        (
            LucideIcon::Play.path(),
            rgb(theme.success),
            labels.tip_start_forward.clone(),
        )
    };

    let toggle_disabled = !live && !can_start_forward;
    let node_id = host
        .node_id
        .clone()
        .or_else(|| (!fwd.session_id.is_empty()).then(|| fwd.session_id.clone()))
        .map(NodeId::new);
    let connection_id = host.connection_id.clone();
    let toggle_id = fwd.id.clone();
    let toggle_btn = host_tools_scoped_tooltip_icon_button(
        tokens,
        toggle_icon,
        scaled_px(11.0, k),
        toggle_color,
        IconButtonOptions {
            disabled: toggle_disabled,
            ..IconButtonOptions::compact(scaled_px(22.0, k))
        },
        toggle_tip,
        gpui::ElementId::from((gpui::ElementId::from("canvas-fwd-toggle"), fwd.id.clone())),
        true,
        move |_event, window, cx| {
            if !toggle_disabled && let Some(node) = &node_id {
                on_toggle_fwd(
                    node.clone(),
                    connection_id.clone(),
                    toggle_id.clone(),
                    live,
                    window,
                    cx,
                );
            }
            cx.stop_propagation();
        },
    );

    div()
        .id(gpui::ElementId::from((
            gpui::ElementId::from("runtime-canvas-fwd-row"),
            fwd.id.clone(),
        )))
        .h(px(CANVAS_HOST_FORWARD_ROW_HEIGHT * k))
        .w_full()
        .px(px(scaled_px(12.0, k)))
        .border_t_1()
        .border_color(rgba((theme.border << 8) | 0x45))
        .when(hovered, |row| row.bg(rgba((accent << 8) | 0x10)))
        .on_hover(move |hovering, _window, cx| {
            if *hovering {
                on_hover_fwd(Some(fwd_id.clone()), cx);
            } else {
                on_hover_fwd(None, cx);
            }
        })
        .flex()
        .items_center()
        .justify_between()
        .gap(px(scaled_px(8.0, k)))
        // Left: L/R/D badge + 2-line rule name & endpoint
        .child(
            div()
                .min_w_0()
                .flex_1()
                .flex()
                .items_center()
                .gap(px(scaled_px(8.0, k)))
                .child(
                    div()
                        .flex_none()
                        .w(px(scaled_px(20.0, k)))
                        .h(px(scaled_px(20.0, k)))
                        .rounded(px(scaled_px(tokens.radii.sm, k)))
                        .border_1()
                        .border_color(rgba((accent << 8) | if live { 0x70 } else { 0x45 }))
                        .bg(rgba((accent << 8) | if live { 0x1a } else { 0x0d }))
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(mono_family.clone())
                        .text_size(px(scaled_text(10.0, k)))
                        .font_weight(FontWeight::BOLD)
                        .text_color(rgb(if live { accent } else { status_color }))
                        .child(kind_tag),
                )
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(scaled_px(2.0, k)))
                        .child(
                            div()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(scaled_px(6.0, k)))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(scaled_text(11.5, k)))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(rgb(theme.text_heading))
                                        .child(title),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .text_size(px(scaled_text(9.5, k)))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(status_color))
                                        .child(format!("· {}", status_label)),
                                ),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_family(mono_family.clone())
                                .text_size(px(scaled_text(10.0, k)))
                                .text_color(rgb(theme.text_muted))
                                .child(endpoint_mapping),
                        ),
                ),
        )
        // Right: traffic telemetry + action toggle
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(scaled_px(6.0, k)))
                .child(
                    div()
                        .font_family(mono_family.clone())
                        .text_size(px(scaled_text(9.5, k)))
                        .text_color(rgb(theme.text_muted))
                        .child(traffic),
                )
                .child(toggle_btn),
        )
        .into_any_element()
}

fn host_status_text(status: ConnectionTopologyStatus, labels: &CanvasLabels) -> &str {
    match status {
        ConnectionTopologyStatus::Active => &labels.status_active,
        ConnectionTopologyStatus::Idle => &labels.status_idle,
        ConnectionTopologyStatus::Connecting => &labels.status_connecting,
        ConnectionTopologyStatus::Reconnecting => &labels.status_reconnecting,
        ConnectionTopologyStatus::LinkDown => &labels.status_link_down,
        ConnectionTopologyStatus::Error => &labels.status_error,
        ConnectionTopologyStatus::Disconnected | ConnectionTopologyStatus::Disconnecting => {
            &labels.fwd_stopped
        }
        ConnectionTopologyStatus::Unknown => &labels.status_idle,
    }
}
