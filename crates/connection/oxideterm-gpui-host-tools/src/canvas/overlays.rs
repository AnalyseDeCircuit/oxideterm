// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::{
    AnyElement, Context, CursorStyle, FontWeight, MouseButton, div, prelude::*, px, rgb, rgba,
};
use oxideterm_connection_monitor::{ConnectionPoolEntryState, format_bytes};
use oxideterm_gpui_ui::{
    button::IconButtonOptions,
    icons::LucideIcon,
    surface::{SurfaceKind, SurfaceOptions, SurfacePadding, semantic_surface},
};
use oxideterm_topology::ConnectionCanvasLayout;

use super::{CanvasFrameInput, CanvasPoolEntry, CanvasWindowRequest, ConnectionCanvasView};
use crate::RuntimeCanvasFilter;

impl ConnectionCanvasView {
    pub(super) fn render_canvas_attention_popover(
        &self,
        frame: &CanvasFrameInput,
        attention_connections: &[&CanvasPoolEntry],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = frame.tokens.ui;
        let mono_family = frame.mono_font.clone();
        let mut panel = semantic_surface(
            &frame.tokens,
            SurfaceOptions::new(SurfaceKind::ElevatedPopover).padding(SurfacePadding::Normal),
        )
        .absolute()
        .top(px(10.0))
        .left(px(16.0))
        .w(px(368.0))
        .max_h(px(320.0))
        .overflow_hidden()
        .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
            cx.stop_propagation();
        })
        .on_scroll(|_event, _window, cx| {
            cx.stop_propagation();
        })
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(Self::render_lucide_icon(
                            LucideIcon::ShieldAlert,
                            14.0,
                            rgb(if attention_connections.is_empty() {
                                theme.success
                            } else {
                                theme.warning
                            }),
                        ))
                        .child(
                            div()
                                .text_size(px(frame.tokens.metrics.ui_text_xs))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme.text_heading))
                                .child(frame.i18n.t("topology.canvas.attention_title")),
                        ),
                )
                .child(self.canvas_tooltip_icon_button(
                    &frame.tokens,
                    LucideIcon::X,
                    13.0,
                    rgb(theme.text_muted),
                    IconButtonOptions::compact(22.0),
                    frame.i18n.t("window_controls.close"),
                    "canvas-attention-close",
                    true,
                    cx.listener(|this, _event, _window, cx| {
                        this.host_tools.update(cx, |host_tools, cx| {
                            host_tools.dismiss_canvas_overlays(cx);
                        });
                        cx.stop_propagation();
                    }),
                )),
        );

        if attention_connections.is_empty() {
            panel = panel.child(
                div()
                    .py(px(8.0))
                    .text_size(px(frame.tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(frame.i18n.t("connections.monitor.overview_healthy")),
            );
            return panel.into_any_element();
        }

        let mut list = div().flex().flex_col().gap(px(6.0));
        for entry in attention_connections {
            let summary = &entry.summary;
            let (state_label, state_color) = match &summary.state {
                ConnectionPoolEntryState::Reconnecting => (
                    frame.i18n.t("connections.monitor.reconnecting"),
                    theme.warning,
                ),
                ConnectionPoolEntryState::LinkDown => {
                    (frame.i18n.t("connections.monitor.link_down"), theme.error)
                }
                ConnectionPoolEntryState::Error(_) => (
                    frame.i18n.t("connections.monitor.overview_error"),
                    theme.error,
                ),
                _ => (frame.i18n.t("connections.monitor.active"), theme.info),
            };
            let node_id = entry.node_id.clone();
            let endpoint = format!("{}@{}:{}", summary.username, summary.host, summary.port);
            list = list.child(
                div()
                    .p(px(8.0))
                    .rounded(px(frame.tokens.radii.md))
                    .border_1()
                    .border_color(rgba((state_color << 8) | 0x45))
                    .bg(rgba((theme.bg_sunken << 8) | 0xaa))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .w(px(6.5))
                                            .h(px(6.5))
                                            .rounded_full()
                                            .bg(rgb(state_color)),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(frame.tokens.metrics.ui_text_xs))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(theme.text_heading))
                                            .child(endpoint),
                                    ),
                            )
                            .child(
                                div()
                                    .font_family(mono_family.clone())
                                    .text_size(px(frame.tokens.metrics.ui_text_2xs))
                                    .text_color(rgb(state_color))
                                    .child(state_label),
                            ),
                    )
                    .when_some(node_id, |row, node_id| {
                        row.child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(self.canvas_tooltip_icon_button(
                                    &frame.tokens,
                                    LucideIcon::ExternalLink,
                                    13.0,
                                    rgb(theme.accent),
                                    IconButtonOptions::compact(24.0),
                                    frame.i18n.t("topology.menu.navigate_session"),
                                    "canvas-attn-nav",
                                    true,
                                    {
                                        let node_id = node_id.clone();
                                        cx.listener(move |this, _event, window, cx| {
                                            this.request(
                                                CanvasWindowRequest::NavigateSession(
                                                    node_id.clone(),
                                                ),
                                                window,
                                                cx,
                                            );
                                            this.host_tools.update(cx, |host_tools, cx| {
                                                host_tools.dismiss_canvas_overlays(cx);
                                            });
                                        })
                                    },
                                ))
                                .child(self.canvas_tooltip_icon_button(
                                    &frame.tokens,
                                    LucideIcon::Power,
                                    13.0,
                                    rgb(theme.error),
                                    IconButtonOptions::compact(24.0),
                                    frame.i18n.t("topology.menu.disconnect"),
                                    "canvas-attn-disconnect",
                                    true,
                                    cx.listener(move |this, _event, window, cx| {
                                        this.host_tools.update(cx, |host_tools, cx| {
                                            host_tools.dismiss_canvas_overlays(cx);
                                        });
                                        this.request(
                                            CanvasWindowRequest::DisconnectSsh(node_id.clone()),
                                            window,
                                            cx,
                                        );
                                    }),
                                )),
                        )
                    }),
            );
        }

        panel.child(list).into_any_element()
    }

    pub(super) fn render_canvas_bottom_status(
        &self,
        full_layout: &ConnectionCanvasLayout,
        frame: &CanvasFrameInput,
        total_bytes_sent: u64,
        total_bytes_received: u64,
    ) -> AnyElement {
        let theme = frame.tokens.ui;
        let mono_family = frame.mono_font.clone();
        let mut summary_text = if self.workspace_preview {
            frame.i18n.t("topology.demo_workspace")
        } else {
            frame
                .i18n
                .t("topology.canvas.forwards_running")
                .replace("{{active}}", &full_layout.active_forward_count.to_string())
                .replace("{{nodes}}", &full_layout.hosts.len().to_string())
        };
        if total_bytes_sent > 0 || total_bytes_received > 0 {
            summary_text.push_str(&format!(
                " · ↑ {} ↓ {}",
                format_bytes(total_bytes_sent),
                format_bytes(total_bytes_received)
            ));
        }

        let modern = frame.tokens.is_modern_shell();
        div()
            .absolute()
            .bottom(px(14.0))
            .left(px(16.0))
            .px(px(10.0))
            .py(px(5.0))
            .rounded(px(if modern {
                frame.tokens.radii.modern_toast()
            } else {
                frame.tokens.radii.md
            }))
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::surface::modern_popover_border_color(&frame.tokens)
            } else {
                rgba((theme.border << 8) | 0xb0)
            })
            .bg(rgba(
                ((if modern {
                    theme.bg_elevated
                } else {
                    theme.bg_panel
                }) << 8)
                    | if frame.has_background {
                        oxideterm_gpui_ui::theme_glass_card_background_alpha(&frame.tokens)
                    } else {
                        0xee
                    },
            ))
            .when(modern, |el| {
                el.shadow(oxideterm_gpui_ui::surface::modern_pill_shadow(
                    &frame.tokens,
                ))
            })
            .when(!modern, |el| el.shadow_sm())
            .flex()
            .items_center()
            .gap(px(6.0))
            .font_family(mono_family)
            .text_size(px(frame.tokens.metrics.ui_text_2xs))
            .text_color(rgb(theme.text_muted))
            .child(Self::render_lucide_icon(
                LucideIcon::Network,
                12.0,
                rgb(theme.text_muted),
            ))
            .child(summary_text)
            .into_any_element()
    }

    pub(super) fn render_canvas_zoom_bar(
        &self,
        zoom_k: f32,
        full_layout: &std::rc::Rc<ConnectionCanvasLayout>,
        frame: &CanvasFrameInput,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = frame.tokens.ui;
        let mono_family = frame.mono_font.clone();
        let fit_layout = full_layout.clone();
        let zoom_pct = format!("{}%", (zoom_k * 100.0).round() as i32);

        let modern = frame.tokens.is_modern_shell();
        div()
            .absolute()
            .bottom(px(14.0))
            .right(px(16.0))
            .px(px(6.0))
            .py(px(3.0))
            .rounded(px(if modern {
                frame.tokens.radii.modern_toast()
            } else {
                frame.tokens.radii.md
            }))
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::surface::modern_popover_border_color(&frame.tokens)
            } else {
                rgba((theme.border << 8) | 0xb0)
            })
            .bg(rgba(
                ((if modern {
                    theme.bg_elevated
                } else {
                    theme.bg_panel
                }) << 8)
                    | if frame.has_background {
                        oxideterm_gpui_ui::theme_glass_card_background_alpha(&frame.tokens)
                    } else {
                        0xee
                    },
            ))
            .when(modern, |el| {
                el.shadow(oxideterm_gpui_ui::surface::modern_pill_shadow(
                    &frame.tokens,
                ))
            })
            .when(!modern, |el| el.shadow_sm())
            .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            })
            .on_scroll(|_event, _window, cx| {
                cx.stop_propagation();
            })
            .flex()
            .items_center()
            .gap(px(3.0))
            .child(
                div()
                    .id("canvas-zoom-out")
                    .w(px(24.0))
                    .h(px(24.0))
                    .rounded(px(if modern {
                        frame.tokens.radii.modern_row()
                    } else {
                        frame.tokens.radii.sm
                    }))
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(rgba((theme.text_muted << 8) | 0x20)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event, _window, cx| {
                            this.update_camera(cx, |host_tools, cx| {
                                host_tools.step_canvas_zoom(1.0 / 1.15, cx);
                            });
                            cx.stop_propagation();
                        }),
                    )
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(frame.tokens.metrics.ui_text_sm))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(theme.text))
                    .child("−"),
            )
            .child(self.canvas_tooltip_icon_button(
                &frame.tokens,
                LucideIcon::RotateCcw,
                12.5,
                rgb(theme.text),
                IconButtonOptions::compact(24.0),
                frame.i18n.t("topology.canvas.fit_view"),
                "canvas-zoom-fit",
                true,
                cx.listener(move |this, _event, _window, cx| {
                    this.update_camera(cx, |host_tools, cx| {
                        host_tools.fit_canvas_to_view(&fit_layout, cx);
                    });
                    cx.stop_propagation();
                }),
            ))
            .child(self.canvas_tooltip_icon_button(
                &frame.tokens,
                LucideIcon::Plus,
                13.0,
                rgb(theme.text),
                IconButtonOptions::compact(24.0),
                frame.i18n.t("topology.canvas.zoom_in"),
                "canvas-zoom-in",
                true,
                cx.listener(|this, _event, _window, cx| {
                    this.update_camera(cx, |host_tools, cx| {
                        host_tools.step_canvas_zoom(1.15, cx);
                    });
                    cx.stop_propagation();
                }),
            ))
            .child(
                div()
                    .w(px(1.0))
                    .h(px(13.0))
                    .mx(px(2.0))
                    .bg(rgba((theme.border << 8) | 0x80)),
            )
            .child(
                div()
                    .px(px(5.0))
                    .font_family(mono_family)
                    .text_size(px(frame.tokens.metrics.ui_text_2xs))
                    .text_color(rgb(theme.text_muted))
                    .child(zoom_pct),
            )
            .into_any_element()
    }

    pub(super) fn render_canvas_empty_hint(
        &self,
        filter: RuntimeCanvasFilter,
        frame: &CanvasFrameInput,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = frame.tokens.ui;
        let (title, hint) = if filter == RuntimeCanvasFilter::All {
            (
                frame.i18n.t("topology.page.no_connections"),
                frame.i18n.t("topology.page.connect_hint"),
            )
        } else {
            (
                frame.i18n.t("topology.view.no_matrix"),
                frame.i18n.t("connections.monitor.overview_healthy"),
            )
        };

        let modern = frame.tokens.is_modern_shell();
        div()
            .absolute()
            .bottom(px(64.0))
            .left(px(0.0))
            .right(px(0.0))
            .flex()
            .justify_center()
            .child(
                div()
                    .px(px(14.0))
                    .py(px(10.0))
                    .rounded(px(if modern {
                        frame.tokens.radii.modern_toast()
                    } else {
                        frame.tokens.radii.lg
                    }))
                    .border_1()
                    .border_color(if modern {
                        oxideterm_gpui_ui::surface::modern_popover_border_color(&frame.tokens)
                    } else {
                        rgba((theme.border << 8) | 0xc0)
                    })
                    .bg(rgba(
                        ((if modern {
                            theme.bg_elevated
                        } else {
                            theme.bg_panel
                        }) << 8)
                            | if frame.has_background {
                                oxideterm_gpui_ui::theme_glass_card_background_alpha(&frame.tokens)
                            } else {
                                0xf4
                            },
                    ))
                    .when(modern, |el| {
                        el.shadow(oxideterm_gpui_ui::surface::modern_sheet_shadow(
                            &frame.tokens,
                        ))
                    })
                    .when(!modern, |el| el.shadow_sm())
                    .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                        cx.stop_propagation();
                    })
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(frame.tokens.metrics.ui_text_xs))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme.text))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(px(frame.tokens.metrics.ui_text_2xs))
                                    .text_color(rgb(theme.text_muted))
                                    .child(hint),
                            ),
                    )
                    .when(filter == RuntimeCanvasFilter::All, |box_div| {
                        box_div.child(
                            div()
                                .id("canvas-empty-new-connection")
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(if modern {
                                    frame.tokens.radii.modern_row()
                                } else {
                                    frame.tokens.radii.md
                                }))
                                .cursor(CursorStyle::PointingHand)
                                .bg(rgba((theme.accent << 8) | 0x20))
                                .border_1()
                                .border_color(rgba((theme.accent << 8) | 0x80))
                                .hover(|s| s.bg(rgba((theme.accent << 8) | 0x32)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _event, window, cx| {
                                        this.request(
                                            CanvasWindowRequest::NewConnection,
                                            window,
                                            cx,
                                        );
                                        cx.stop_propagation();
                                    }),
                                )
                                .text_size(px(frame.tokens.metrics.ui_text_2xs))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(theme.accent))
                                .child(frame.i18n.t("topology.canvas.new_connection")),
                        )
                    }),
            )
            .into_any_element()
    }
}
