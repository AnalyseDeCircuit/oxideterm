// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::{
    AnyElement, App, Context, CursorStyle, ElementId, FontWeight, MouseButton, MouseDownEvent,
    Rgba, Window, div, prelude::*, px, rgb, rgba,
};
use oxideterm_connection_monitor::ConnectionPoolEntryState;
use oxideterm_gpui_ui::{
    button::{IconButtonOptions, icon_button},
    icons::LucideIcon,
};
use oxideterm_theme::ThemeTokens;
use oxideterm_topology::ConnectionCanvasLayout;

use super::{CanvasFrameInput, CanvasPoolEntry, CanvasWindowRequest, ConnectionCanvasView};
use crate::{LocalGatewayTelemetry, RuntimeCanvasFilter};

impl ConnectionCanvasView {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_canvas_workbench_bar(
        &self,
        frame: &CanvasFrameInput,
        telemetry: LocalGatewayTelemetry,
        layout: &std::rc::Rc<ConnectionCanvasLayout>,
        attention_connections: &[CanvasPoolEntry],
        attention_open: bool,
        filter: RuntimeCanvasFilter,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = frame.tokens.ui;
        let has_background = frame.has_background;
        let mono_family = frame.mono_font.clone();
        let active = telemetry.active_connections;
        let idle = telemetry.idle_connections;
        let terminals = telemetry.terminals;
        let sftp = telemetry.sftp_sessions;
        let ide = telemetry.ide_projects;
        let attention_count = attention_connections.len();

        let attention_color = if attention_count > 0 {
            if attention_connections.iter().any(|c| {
                matches!(
                    c.summary.state,
                    ConnectionPoolEntryState::LinkDown | ConnectionPoolEntryState::Error(_)
                )
            }) {
                theme.error
            } else {
                theme.warning
            }
        } else {
            theme.success
        };

        let r = (theme.bg >> 16) & 0xff;
        let g = (theme.bg >> 8) & 0xff;
        let b = theme.bg & 0xff;
        let is_light = (r * 299 + g * 587 + b * 114) >= 145_000;
        let chip_hover_alpha = if is_light { 0x16 } else { 0x26 };

        let modern = frame.tokens.is_modern_shell();
        let segmented_outer_radius = if modern {
            frame.tokens.radii.lg
        } else {
            frame.tokens.radii.md
        };
        let segmented_tab_radius = if modern {
            oxideterm_theme::UiRadii::modern_concentric(segmented_outer_radius, 2.0)
        } else {
            frame.tokens.radii.sm
        };
        let toolbar_divider = if modern {
            oxideterm_gpui_ui::hairline_divider_color(&frame.tokens, false)
        } else {
            rgba((theme.border << 8) | 0x80)
        };

        let filter_tab = |id: &'static str, mode: RuntimeCanvasFilter, label: String| {
            let selected = filter == mode;
            div()
                .id(id)
                .px(px(10.0))
                .py(px(3.5))
                .rounded(px(segmented_tab_radius))
                .cursor(CursorStyle::PointingHand)
                .when(selected, |tab| {
                    tab.bg(rgb(theme.bg_elevated))
                        .border_1()
                        .border_color(if modern {
                            oxideterm_gpui_ui::control_border_color(&frame.tokens)
                        } else {
                            rgba((theme.border << 8) | 0xb0)
                        })
                        .when(modern, |tab| {
                            tab.shadow(oxideterm_gpui_ui::modern_pill_shadow(&frame.tokens))
                        })
                })
                .when(!selected, |tab| {
                    tab.hover(|s| {
                        s.bg(if modern {
                            oxideterm_gpui_ui::control_soft_hover_color(&frame.tokens)
                        } else {
                            rgba((theme.text_muted << 8) | chip_hover_alpha)
                        })
                    })
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, _window, cx| {
                        this.host_tools.update(cx, |host_tools, cx| {
                            host_tools.set_canvas_filter(mode, cx);
                        });
                        cx.stop_propagation();
                    }),
                )
                .text_size(px(frame.tokens.metrics.ui_text_2xs))
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(rgb(if selected {
                    theme.text_heading
                } else {
                    theme.text_muted
                }))
                .child(label)
        };

        let attn_filter_label = if attention_count > 0 {
            format!(
                "{} ({})",
                frame.i18n.t("topology.canvas.filter_attention"),
                attention_count
            )
        } else {
            frame.i18n.t("topology.canvas.filter_attention")
        };

        let fit_layout = layout.clone();

        div()
            .flex_none()
            .h(px(44.0))
            .w_full()
            .px(px(16.0))
            .border_b_1()
            .border_color(if modern {
                oxideterm_gpui_ui::hairline_divider_color(&frame.tokens, false)
            } else {
                rgb(theme.border)
            })
            .bg(rgba(
                ((if modern { theme.bg } else { theme.bg_panel }) << 8)
                    | if has_background { 0xd0 } else { 0xff },
            ))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .min_w_0()
                    .when(self.workspace_preview, |group| group.overflow_hidden())
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(rgb(
                                if layout.hosts.is_empty() {
                                    theme.text_muted
                                } else {
                                    theme.success
                                },
                            )))
                            .child(
                                div()
                                    .text_size(px(frame.tokens.metrics.ui_text_xs))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme.text_heading))
                                    .child(frame.i18n.t("sidebar.panels.runtime")),
                            ),
                    )
                    .child(div().w(px(1.0)).h(px(14.0)).bg(toolbar_divider))
                    .child(
                        div()
                            .font_family(mono_family.clone())
                            .text_size(px(frame.tokens.metrics.ui_text_2xs))
                            .text_color(rgb(theme.text_muted))
                            .child(if self.workspace_preview {
                                format!("{} {}", active, frame.i18n.t("connections.monitor.active"))
                            } else {
                                format!(
                                    "{} {} · {} {}",
                                    active,
                                    frame.i18n.t("connections.monitor.active"),
                                    idle,
                                    frame.i18n.t("connections.monitor.idle"),
                                )
                            }),
                    )
                    .child(div().w(px(1.0)).h(px(14.0)).bg(toolbar_divider))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .font_family(mono_family.clone())
                            .text_size(px(frame.tokens.metrics.ui_text_2xs))
                            .text_color(rgb(theme.text_muted))
                            .child(format!("T:{}", terminals))
                            .child(format!("SFTP:{}", sftp))
                            .when(!self.workspace_preview, |row| {
                                row.child(format!("FWD:{}", layout.active_forward_count))
                            })
                            .when(ide > 0, |row| row.child(format!("IDE:{}", ide))),
                    )
                    .when(!self.workspace_preview, |group| {
                        group.child(
                            div()
                                .id("canvas-attention-pill")
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(frame.tokens.radii.md))
                                .cursor(CursorStyle::PointingHand)
                                .border_1()
                                .border_color(rgba(
                                    (attention_color << 8)
                                        | if attention_open { 0xbb } else { 0x55 },
                                ))
                                .bg(rgba(
                                    (attention_color << 8)
                                        | if attention_count > 0 { 0x20 } else { 0x10 },
                                ))
                                .hover(|s| s.bg(rgba((attention_color << 8) | 0x2c)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _event, _window, cx| {
                                        this.host_tools.update(cx, |host_tools, cx| {
                                            host_tools.toggle_canvas_attention(cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(Self::render_lucide_icon(
                                    if attention_count > 0 {
                                        LucideIcon::AlertTriangle
                                    } else {
                                        LucideIcon::CheckCircle
                                    },
                                    12.0,
                                    rgb(attention_color),
                                ))
                                .child(
                                    div()
                                        .font_family(mono_family)
                                        .text_size(px(frame.tokens.metrics.ui_text_2xs))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(rgb(attention_color))
                                        .child(if attention_count > 0 {
                                            format!(
                                                "{} {}",
                                                attention_count,
                                                frame
                                                    .i18n
                                                    .t("connections.monitor.overview_attention")
                                            )
                                        } else {
                                            frame.i18n.t("connections.monitor.live")
                                        }),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .p(px(2.0))
                            .rounded(px(segmented_outer_radius))
                            .bg(if modern {
                                oxideterm_gpui_ui::control_soft_fill_color(&frame.tokens)
                            } else {
                                rgba((theme.bg_sunken << 8) | 0xc8)
                            })
                            .border_1()
                            .border_color(if modern {
                                oxideterm_gpui_ui::control_border_color(&frame.tokens)
                            } else {
                                rgba((theme.border << 8) | 0x70)
                            })
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .child(filter_tab(
                                "canvas-filter-all",
                                RuntimeCanvasFilter::All,
                                frame.i18n.t("topology.canvas.filter_all"),
                            ))
                            .when(!self.workspace_preview, |filters| {
                                filters.child(filter_tab(
                                    "canvas-filter-forwards",
                                    RuntimeCanvasFilter::ActiveForwards,
                                    frame.i18n.t("topology.canvas.filter_forwards"),
                                ))
                            })
                            .child(filter_tab(
                                "canvas-filter-attention",
                                RuntimeCanvasFilter::Attention,
                                attn_filter_label,
                            )),
                    )
                    .child(div().w(px(1.0)).h(px(14.0)).bg(toolbar_divider))
                    .child(self.canvas_tooltip_icon_button(
                        &frame.tokens,
                        LucideIcon::RefreshCw,
                        14.0,
                        rgb(theme.text_muted),
                        IconButtonOptions::compact(26.0),
                        frame.i18n.t("connections.panel.refresh"),
                        "canvas-tool-refresh",
                        true,
                        cx.listener(|this, _event, window, cx| {
                            this.request(CanvasWindowRequest::Refresh, window, cx);
                            cx.stop_propagation();
                        }),
                    ))
                    .child(self.canvas_tooltip_icon_button(
                        &frame.tokens,
                        LucideIcon::RotateCcw,
                        14.0,
                        rgb(theme.text_muted),
                        IconButtonOptions::compact(26.0),
                        frame.i18n.t("topology.canvas.reset_layout"),
                        "canvas-tool-reset",
                        true,
                        cx.listener(|this, _event, _window, cx| {
                            this.host_tools.update(cx, |host_tools, cx| {
                                host_tools.reset_canvas_layout(cx);
                            });
                            cx.stop_propagation();
                        }),
                    ))
                    .child(self.canvas_tooltip_icon_button(
                        &frame.tokens,
                        LucideIcon::AppWindow,
                        14.0,
                        rgb(theme.text_muted),
                        IconButtonOptions::compact(26.0),
                        frame.i18n.t("topology.canvas.fit_view"),
                        "canvas-tool-fit",
                        true,
                        cx.listener(move |this, _event, _window, cx| {
                            this.update_camera(cx, |host_tools, cx| {
                                host_tools.fit_canvas_to_view(&fit_layout, cx);
                            });
                            cx.stop_propagation();
                        }),
                    ))
                    .child(
                        div()
                            .id("canvas-tool-new-conn")
                            .px(px(9.0))
                            .py(px(4.0))
                            .rounded(px(if modern {
                                frame.tokens.radii.modern_row()
                            } else {
                                frame.tokens.radii.md
                            }))
                            .cursor(CursorStyle::PointingHand)
                            .bg(rgba((theme.accent << 8) | 0x20))
                            .border_1()
                            .border_color(rgba((theme.accent << 8) | 0x70))
                            .hover(|s| s.bg(rgba((theme.accent << 8) | 0x30)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, window, cx| {
                                    this.request(CanvasWindowRequest::NewConnection, window, cx);
                                    cx.stop_propagation();
                                }),
                            )
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .child(Self::render_lucide_icon(
                                LucideIcon::Plus,
                                13.0,
                                rgb(theme.accent),
                            ))
                            .child(
                                div()
                                    .text_size(px(frame.tokens.metrics.ui_text_2xs))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(theme.accent))
                                    .child(frame.i18n.t("topology.canvas.new_connection")),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_lucide_icon(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
        crate::window_text::render_lucide_icon(icon.path(), size, color)
    }

    pub(super) fn canvas_tooltip_icon_button(
        &self,
        tokens: &ThemeTokens,
        icon: LucideIcon,
        icon_size: f32,
        icon_color: Rgba,
        options: IconButtonOptions,
        tooltip: String,
        id_prefix: &'static str,
        flex_none: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let actionable = !(options.disabled || options.loading);
        let dispatch_show = self.bindings.dispatch.clone();
        let dispatch_clear = self.bindings.dispatch.clone();
        let tooltip_for_move = tooltip.clone();

        // The native window owns tooltip timing and placement above either tab mount.
        icon_button(
            tokens,
            Self::render_lucide_icon(icon, icon_size, icon_color),
            options,
        )
        .id((ElementId::from(id_prefix), tooltip.clone()))
        .on_mouse_move(move |event, window, cx| {
            dispatch_show(
                CanvasWindowRequest::ShowTooltip {
                    label: tooltip_for_move.clone(),
                    x: f32::from(event.position.x) + 12.0,
                    y: f32::from(event.position.y) + 16.0,
                },
                window,
                cx,
            );
        })
        .on_hover(move |hovered, window, cx| {
            if !*hovered {
                dispatch_clear(
                    CanvasWindowRequest::ClearTooltip(tooltip.clone()),
                    window,
                    cx,
                );
            }
        })
        .when(actionable, |button| {
            button.on_mouse_down(MouseButton::Left, listener)
        })
        .when(!actionable, |button| {
            button.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        })
        .when(flex_none, |button| button.flex_none())
        .into_any_element()
    }
}
