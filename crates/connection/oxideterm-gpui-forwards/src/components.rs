use gpui::prelude::*;

use super::helpers::{
    ClassifiedRemotePort, ForwardButtonVariant, ForwardRowCorners, RemotePortFilter,
    RemotePortOwnership, classify_remote_ports, format_bytes, forward_status_key, forward_type_key,
    forwards_palette_alpha, forwards_palette_color, forwards_text_has_cjk, forwards_theme_border,
    forwards_theme_border_half, forwards_theme_card_bg, forwards_theme_card_surface,
    forwards_theme_hover_bg, forwards_theme_panel_bg, forwards_theme_with_alpha,
    forwards_transparent,
};
use super::{
    AnyElement, App, ButtonOptions, ButtonRadius, ButtonSize, Context, DetectedPort,
    FORWARDS_TABLE_HEADER_H, FORWARDS_TABLE_ROW_H, FORWARDS_TW_ALPHA_05, FORWARDS_TW_ALPHA_30,
    FORWARDS_TW_ALPHA_40, FORWARDS_TW_ALPHA_50, FORWARDS_TYPE_BADGE_H, ForwardRule, ForwardStats,
    ForwardStatus, ForwardType, ForwardsView, IconButtonOptions, LucideIcon, MouseDownEvent,
    NodeId, SharedString, TabId, ToolbarButtonOptions, UiButtonVariant, Window, div, px, rgb,
    rounded_shell_child_radius,
};

impl ForwardsView {
    pub(super) fn render_forward_type_badge(&self, forward_type: ForwardType) -> AnyElement {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let (accent, icon) = match forward_type {
            ForwardType::Local => (theme.info, LucideIcon::ArrowRight),
            ForwardType::Remote => (theme.accent, LucideIcon::ArrowLeft),
            ForwardType::Dynamic => (theme.warning, LucideIcon::Network),
        };
        div()
            .flex_none()
            .h(px(FORWARDS_TYPE_BADGE_H))
            .px_2()
            .flex()
            .items_center()
            .gap(px(4.0))
            .when(modern, |badge| badge.rounded_full())
            .when(!modern, |badge| badge.rounded(px(self.tokens.radii.sm)))
            .border_1()
            .border_color(forwards_palette_alpha(accent, 0x38))
            .bg(forwards_palette_alpha(accent, 0x1a))
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(rgb(accent))
            .child(Self::render_lucide_icon(icon, 11.0, rgb(accent)))
            .child(self.render_forward_ui_text(forward_type_key(forward_type, &self.i18n)))
            .into_any_element()
    }

    pub(super) fn render_forward_status(
        &self,
        status: &ForwardStatus,
        stats: Option<ForwardStats>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let (dot, text_color) = match status {
            ForwardStatus::Active => (theme.success, theme.success),
            ForwardStatus::Stopped => (theme.text_muted, theme.text_muted),
            ForwardStatus::Suspended => (theme.warning, theme.warning),
            ForwardStatus::Starting => (theme.info, theme.info),
            ForwardStatus::Error => (theme.error, theme.error),
        };
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .min_w_0()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(text_color))
                    .child(
                        div()
                            .size(px(7.0))
                            .rounded_full()
                            .bg(forwards_palette_color(dot)),
                    )
                    .child(self.render_forward_ui_text(self.i18n.t(forward_status_key(status)))),
            )
            .when_some(stats, |row, stats| {
                row.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(self.tokens.radii.sm))
                        .bg(forwards_theme_with_alpha(theme.bg_hover, 0x73))
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .text_size(px(11.0))
                        .font_features(oxideterm_gpui_ui::tabular_nums_features())
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(Self::render_lucide_icon(
                            LucideIcon::Activity,
                            11.0,
                            rgb(self.tokens.ui.text_muted),
                        ))
                        .child(format!(
                            "{}/{} · ↑{} ↓{}",
                            stats.active_connections,
                            stats.connection_count,
                            format_bytes(stats.bytes_sent),
                            format_bytes(stats.bytes_received)
                        )),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_forward_button(
        &self,
        label: String,
        icon: Option<LucideIcon>,
        variant: ForwardButtonVariant,
        enabled: bool,
        has_background: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::Div {
        let theme = self.tokens.ui;
        let (bg, border, text, hover_bg) = match variant {
            ForwardButtonVariant::Primary => (
                rgb(theme.text),
                forwards_transparent(),
                theme.bg,
                forwards_theme_with_alpha(theme.text, 0xe6),
            ),
            ForwardButtonVariant::Secondary => (
                forwards_theme_panel_bg(theme.bg_panel, has_background),
                forwards_theme_border(theme.border, has_background),
                theme.text,
                forwards_theme_hover_bg(theme.bg_hover, has_background),
            ),
            ForwardButtonVariant::Ghost => (
                forwards_transparent(),
                forwards_transparent(),
                theme.text,
                forwards_theme_hover_bg(theme.bg_hover, has_background),
            ),
        };
        let icon = icon.map(|icon| Self::render_lucide_icon(icon, 14.0, rgb(text)));
        self.workspace_toolbar_action_button(
            String::new(),
            icon,
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: UiButtonVariant::Ghost,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: !enabled,
                },
                show_label: false,
                background: Some(bg),
                border: Some(border),
                text_color: Some(rgb(text)),
                hover_background: Some(hover_bg),
                height: Some(36.0),
                padding_x: Some(16.0),
                font_size: Some(self.tokens.metrics.ui_text_sm),
                ..ToolbarButtonOptions::default()
            },
            listener,
        )
        // Forwards labels need the same CJK font fallback as the Tauri UI.
        // Keep that text element outside the shared primitive's plain label.
        .child(self.render_forward_ui_text(label))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_forward_icon_button(
        &self,
        id: impl Into<gpui::ElementId>,
        icon: LucideIcon,
        color: u32,
        tooltip: String,
        hover_background: Option<gpui::Rgba>,
        has_background: bool,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tooltip_tokens = self.tokens;
        let tooltip_label = tooltip.clone();
        // Forwards table actions are Tauri icon Buttons. Use the workspace
        // wrapper so disabled/loading action semantics stay shared with other
        // toolbar-style controls.
        self.workspace_icon_action_button(
            icon,
            13.0,
            forwards_palette_color(color),
            IconButtonOptions {
                has_background,
                hover_background,
                ..IconButtonOptions::opaque_toolbar(28.0, ButtonRadius::Md)
            },
            listener,
            cx,
        )
        .id(id)
        .aria_label(tooltip)
        .tooltip(move |_window, cx| {
            oxideterm_gpui_ui::tooltip::tooltip_view(
                tooltip_tokens,
                tooltip_label.clone(),
                None,
                cx,
            )
        })
        .debug_selector(|| format!("forward-icon-{}", icon.path()))
        .into_any_element()
    }

    pub(super) fn render_forward_ui_text(&self, text: String) -> gpui::Div {
        let has_cjk = forwards_text_has_cjk(&text);
        div()
            .when(has_cjk, |label| {
                label.font_family(self.frame().cjk_font.clone())
            })
            .child(text)
    }

    pub(super) fn forward_mono_font(&self) -> SharedString {
        self.frame().mono_font.clone()
    }

    pub(super) fn render_forwards_section_title(&self, label: String) -> AnyElement {
        div()
            .when(forwards_text_has_cjk(&label), |title| {
                title.font_family(self.frame().cjk_font.clone())
            })
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(label.to_uppercase())
            .into_any_element()
    }

    pub(super) fn render_forwards_separator(&self, has_background: bool) -> AnyElement {
        div()
            .h(px(1.0))
            .w_full()
            .bg(forwards_theme_border(self.tokens.ui.border, has_background))
            .into_any_element()
    }

    pub(super) fn render_forwards_error(&self, error: &str) -> AnyElement {
        #[cfg(not(target_family = "wasm"))]
        let message = match oxideterm_forwarding::ForwardingError::bind_permission_details(error) {
            Some((address, true)) => self.i18n.t_with(
                "forwards.toast.bind_denied_low_port",
                &[("address", address)],
            ),
            Some((address, false)) => self
                .i18n
                .t_with("forwards.toast.bind_denied", &[("address", address)]),
            None => error.to_string(),
        };
        #[cfg(target_family = "wasm")]
        let message = error.to_string();
        let error_color = self.tokens.ui.error;
        div()
            .rounded(px(self.tokens.radii.xs))
            .border_1()
            .border_color(forwards_palette_alpha(error_color, FORWARDS_TW_ALPHA_40))
            .bg(forwards_palette_alpha(error_color, 0x1a))
            .p_3()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(error_color))
                    .child(format!("⚠ {}", self.i18n.t("forwards.toast.error_title"))),
            )
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_family(self.forward_mono_font())
                    .text_color(rgb(self.tokens.ui.text))
                    .child(message),
            )
            .into_any_element()
    }

    pub(super) fn render_port_detection_banner(
        &self,
        node_id: NodeId,
        tab_id: TabId,
        new_ports: &[DetectedPort],
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(new_ports.iter().map(|port| {
                let dismiss_port = port.port;
                let forward_port = port.clone();
                let forward_node_id = node_id.clone();
                let info_color = self.tokens.ui.info;
                div()
                    .min_h(px(36.0))
                    .w_full()
                    .px_3()
                    .py_2()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(forwards_palette_alpha(info_color, FORWARDS_TW_ALPHA_30))
                    .bg(forwards_palette_alpha(info_color, FORWARDS_TW_ALPHA_05))
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .child(
                        div()
                            .min_w(px(0.0))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .text_color(rgb(self.tokens.ui.text))
                            .child(Self::render_lucide_icon(
                                LucideIcon::Radio,
                                14.0,
                                rgb(info_color),
                            ))
                            .child(
                                div()
                                    .truncate()
                                    .flex()
                                    .items_center()
                                    .child(self.render_forward_ui_text(
                                        self.i18n.t("forwards.detection.detected"),
                                    ))
                                    .child(" ")
                                    .child(
                                        div()
                                            .font_family(self.forward_mono_font())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(info_color))
                                            .child(format!(":{}", port.port)),
                                    )
                                    .when_some(port.process_name.as_ref(), |text, process| {
                                        text.child(
                                            div()
                                                .ml_1()
                                                .text_color(rgb(self.tokens.ui.text_muted))
                                                .child(format!(
                                                    "({process}{})",
                                                    port.pid
                                                        .map(|pid| format!(" #{pid}"))
                                                        .unwrap_or_default()
                                                )),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                self.render_forward_button(
                                    self.i18n.t("forwards.detection.forward"),
                                    Some(LucideIcon::ArrowRight),
                                    ForwardButtonVariant::Ghost,
                                    true,
                                    has_background,
                                    cx.listener(move |this, _event, _window, cx| {
                                        this.create_local_forward_for_detected_port(
                                            tab_id,
                                            forward_node_id.clone(),
                                            forward_port.clone(),
                                            cx,
                                        );
                                        cx.stop_propagation();
                                    }),
                                )
                                .h(px(24.0))
                                .px_2()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(info_color)),
                            )
                            .child(self.render_forward_icon_button(
                                ("forward-dismiss-port", dismiss_port as usize),
                                LucideIcon::X,
                                self.tokens.ui.text_muted,
                                self.i18n.t("sftp.preview.close"),
                                None,
                                has_background,
                                move |this, _event, _window, cx| {
                                    this.dismiss_detected_port(dismiss_port, cx);
                                    cx.notify();
                                    cx.stop_propagation();
                                },
                                cx,
                            )),
                    )
            }))
            .into_any_element()
    }

    pub(super) fn render_remote_ports_section(
        &self,
        node_id: NodeId,
        tab_id: TabId,
        forwards: &[ForwardRule],
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let forwarding_view = &self.frame().ports;
        let classified_ports = classify_remote_ports(&forwarding_view.detected_ports, forwards);
        let total_count = classified_ports.len();
        let mine_count = classified_ports
            .iter()
            .filter(|item| item.is_mine())
            .count();
        let other_ssh_count = classified_ports
            .iter()
            .filter(|item| item.ownership == RemotePortOwnership::OtherSshTunnel)
            .count();
        let service_count = classified_ports
            .iter()
            .filter(|item| item.ownership == RemotePortOwnership::Service)
            .count();
        // Only show ownership filter chips when there is something beyond plain services
        // to distinguish, keeping ordinary hosts uncluttered.
        let show_filters = mine_count > 0 || other_ssh_count > 0;
        let active_filter = match self.remote_ports_filter {
            RemotePortFilter::Mine if mine_count == 0 => RemotePortFilter::All,
            RemotePortFilter::OtherSsh if other_ssh_count == 0 => RemotePortFilter::All,
            RemotePortFilter::Services if service_count == 0 => RemotePortFilter::All,
            filter if !show_filters => {
                let _ = filter;
                RemotePortFilter::All
            }
            filter => filter,
        };
        let visible_ports: Vec<ClassifiedRemotePort> = classified_ports
            .into_iter()
            .filter(|item| item.matches_filter(active_filter))
            .collect();
        let visible_port_count = visible_ports.len();
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(Self::render_lucide_icon(
                                LucideIcon::Radio,
                                16.0,
                                rgb(theme.success),
                            ))
                            .child(self.render_forwards_section_title(
                                self.i18n.t("forwards.detection.remotePorts"),
                            ))
                            .when(!forwarding_view.detected_ports.is_empty(), |header| {
                                header.child(
                                    div()
                                        .text_size(px(self.tokens.metrics.ui_text_xs))
                                        .font_features(oxideterm_gpui_ui::tabular_nums_features())
                                        .text_color(rgb(theme.text_muted))
                                        .child(format!("({visible_port_count})")),
                                )
                            }),
                    )
                    .when(show_filters, |header| {
                        header.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.0))
                                .child(self.render_remote_port_filter_chip(
                                    RemotePortFilter::All,
                                    active_filter,
                                    self.i18n.t("forwards.detection.filterAll"),
                                    total_count,
                                    None,
                                    has_background,
                                    cx,
                                ))
                                .when(mine_count > 0, |row| {
                                    row.child(self.render_remote_port_filter_chip(
                                        RemotePortFilter::Mine,
                                        active_filter,
                                        self.i18n.t("forwards.detection.filterMine"),
                                        mine_count,
                                        Some(theme.accent),
                                        has_background,
                                        cx,
                                    ))
                                })
                                .when(other_ssh_count > 0, |row| {
                                    row.child(self.render_remote_port_filter_chip(
                                        RemotePortFilter::OtherSsh,
                                        active_filter,
                                        self.i18n.t("forwards.detection.otherSsh"),
                                        other_ssh_count,
                                        Some(theme.warning),
                                        has_background,
                                        cx,
                                    ))
                                })
                                .when(service_count > 0, |row| {
                                    row.child(self.render_remote_port_filter_chip(
                                        RemotePortFilter::Services,
                                        active_filter,
                                        self.i18n.t("forwards.detection.filterServices"),
                                        service_count,
                                        None,
                                        has_background,
                                        cx,
                                    ))
                                }),
                        )
                    }),
            )
            .child({
                let modern = self.tokens.is_modern_shell();
                let header_bg = if modern && !has_background && theme.is_light() {
                    rgb(theme.bg_secondary)
                } else {
                    forwards_theme_panel_bg(theme.bg_panel, has_background)
                };
                let card = div()
                    .rounded(px(self.tokens.radii.lg))
                    .overflow_hidden()
                    .clip_rounded()
                    .border_1()
                    .border_color(if modern {
                        oxideterm_gpui_ui::control_border_color(&self.tokens)
                    } else {
                        forwards_theme_border(theme.border, has_background)
                    })
                    .bg(forwards_theme_card_bg(theme.bg_card, has_background));
                let card = if modern {
                    card
                } else {
                    forwards_theme_card_surface(card, theme.bg_card)
                };
                card.child(
                    self.forward_row_base(
                        FORWARDS_TABLE_HEADER_H,
                        header_bg,
                        ForwardRowCorners::Top,
                    )
                    .border_b_1()
                    .border_color(if modern {
                        oxideterm_gpui_ui::hairline_divider_color(&self.tokens, has_background)
                    } else {
                        forwards_theme_border(theme.border, has_background)
                    })
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(theme.text_muted))
                    .child(self.forward_cell(1.0, self.i18n.t("forwards.detection.port")))
                    .child(self.forward_cell(1.4, self.i18n.t("forwards.detection.bindAddr")))
                    .child(self.forward_cell(1.4, self.i18n.t("forwards.detection.process")))
                    .child(
                        div()
                            .w(px(128.0))
                            .flex_none()
                            .pr(px(16.0))
                            .text_align(gpui::TextAlign::Right)
                            .child(
                                self.render_forward_ui_text(
                                    self.i18n.t("forwards.detection.action"),
                                ),
                            ),
                    ),
                )
                .when_some(forwarding_view.scan_unavailable, |table, reason| {
                    table.child(
                        div()
                            .flex()
                            .justify_center()
                            .py_2()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t(reason.message())),
                    )
                })
                .when(
                    forwarding_view
                        .scan_unavailable
                        .map_or(forwarding_view.port_scan_failed, |reason| {
                            reason == crate::PortScanBlock::SystemDetectionFailed
                        }),
                    |table| {
                        table.child(div().flex().justify_center().py_2().child(
                            self.render_forward_button(
                                self.i18n.t("forwards.detection.retryScan"),
                                Some(LucideIcon::RefreshCcw),
                                ForwardButtonVariant::Ghost,
                                true,
                                has_background,
                                cx.listener(|this, _, _, cx| {
                                    this.request(crate::ForwardsRequest::ScanPorts, None, cx);
                                    cx.stop_propagation();
                                }),
                            ),
                        ))
                    },
                )
                .when(
                    visible_ports.is_empty()
                        && forwarding_view.scan_unavailable.is_none()
                        && !forwarding_view.port_scan_failed,
                    |table| {
                        table.child(
                            div()
                                .h(px(72.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(!self.tokens.is_modern_shell(), |el| {
                                    el.rounded_b(px(rounded_shell_child_radius(
                                        self.tokens.radii.lg,
                                    )))
                                })
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child(if forwarding_view.port_scan_pending {
                                    self.i18n.t("forwards.detection.scanning")
                                } else if forwarding_view.has_scanned_ports {
                                    self.i18n.t("forwards.detection.noPorts")
                                } else {
                                    self.i18n.t("forwards.detection.scanning")
                                }),
                        )
                    },
                )
                .children(visible_ports.into_iter().enumerate().map(|(index, item)| {
                    self.render_detected_port_row(
                        node_id.clone(),
                        tab_id,
                        item,
                        index + 1 == visible_port_count,
                        has_background,
                        cx,
                    )
                }))
            })
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_remote_port_filter_chip(
        &self,
        filter: RemotePortFilter,
        active_filter: RemotePortFilter,
        label: String,
        count: usize,
        accent: Option<u32>,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let selected = filter == active_filter;
        let (bg, border, text_color) = if selected {
            match accent {
                Some(accent_color) => (
                    forwards_palette_alpha(accent_color, 0x24),
                    forwards_palette_alpha(accent_color, FORWARDS_TW_ALPHA_50),
                    rgb(accent_color),
                ),
                None => (
                    forwards_theme_panel_bg(theme.bg_panel, has_background),
                    forwards_theme_border(theme.border, has_background),
                    rgb(theme.text),
                ),
            }
        } else {
            let fg = match accent {
                Some(accent_color) if filter == RemotePortFilter::OtherSsh => rgb(accent_color),
                _ => rgb(theme.text_muted),
            };
            (
                forwards_transparent(),
                forwards_theme_border_half(theme.border, has_background),
                fg,
            )
        };
        div()
            .h(px(22.0))
            .px_2()
            .flex()
            .items_center()
            .gap(px(4.0))
            .rounded(px(self.tokens.radii.sm))
            .border_1()
            .border_color(border)
            .bg(bg)
            .cursor_pointer()
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .font_weight(if selected {
                gpui::FontWeight::MEDIUM
            } else {
                gpui::FontWeight::NORMAL
            })
            .text_color(text_color)
            .hover(move |chip| chip.bg(forwards_theme_hover_bg(theme.bg_hover, has_background)))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    this.remote_ports_filter = filter;
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
            .child(self.render_forward_ui_text(label))
            .child(
                div()
                    .font_features(oxideterm_gpui_ui::tabular_nums_features())
                    .child(count.to_string()),
            )
            .into_any_element()
    }

    fn render_detected_port_row(
        &self,
        node_id: NodeId,
        tab_id: TabId,
        item: ClassifiedRemotePort,
        rounded_bottom: bool,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let port = item.port;
        let ownership = item.ownership;
        let already_forwarded = item.locally_forwarded;
        let forward_port = port.clone();
        let row_bg = if ownership == RemotePortOwnership::OtherSshTunnel {
            forwards_palette_alpha(theme.warning, 0x12)
        } else {
            forwards_transparent()
        };
        let port_color = match ownership {
            RemotePortOwnership::MyRemoteForward => rgb(theme.accent),
            RemotePortOwnership::OtherSshTunnel => rgb(theme.warning),
            RemotePortOwnership::Service => rgb(theme.success),
        };
        let modern = self.tokens.is_modern_shell();
        let hover_bg = if has_background {
            forwards_theme_hover_bg(theme.bg_hover, true)
        } else {
            forwards_theme_with_alpha(theme.bg_hover, if theme.is_light() { 0x80 } else { 0x99 })
        };
        self.forward_row_base(
            FORWARDS_TABLE_ROW_H,
            row_bg,
            if rounded_bottom {
                ForwardRowCorners::Bottom
            } else {
                ForwardRowCorners::None
            },
        )
        .when(!rounded_bottom, |row| {
            row.border_b_1().border_color(if modern {
                oxideterm_gpui_ui::hairline_divider_color(&self.tokens, has_background)
            } else {
                forwards_theme_border_half(theme.border, has_background)
            })
        })
        .hover(move |row| row.bg(hover_bg))
        .text_size(px(self.tokens.metrics.ui_text_sm))
        .child(
            self.forward_cell_element(
                1.0,
                div()
                    .font_family(self.forward_mono_font())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(port_color)
                    .child(port.port.to_string())
                    .into_any_element(),
            ),
        )
        .child(
            self.forward_cell_element(
                1.4,
                div()
                    .truncate()
                    .font_family(self.forward_mono_font())
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(if port.bind_addr.is_empty() {
                        "0.0.0.0".to_string()
                    } else {
                        port.bind_addr.clone()
                    })
                    .into_any_element(),
            ),
        )
        .child(
            self.forward_cell_element(
                1.4,
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child(match (port.process_name.clone(), port.pid) {
                                (Some(process), Some(pid)) => format!("{process} ({pid})"),
                                (Some(process), None) => process,
                                (None, _) => "—".to_string(),
                            }),
                    )
                    .when(ownership == RemotePortOwnership::OtherSshTunnel, |cell| {
                        cell.child(
                            div()
                                .flex_shrink_0()
                                .h(px(20.0))
                                .px_1p5()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .rounded(px(self.tokens.radii.sm))
                                .border_1()
                                .border_color(forwards_palette_alpha(
                                    theme.warning,
                                    FORWARDS_TW_ALPHA_40,
                                ))
                                .bg(forwards_palette_alpha(theme.warning, 0x1f))
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(theme.warning))
                                .child(Self::render_lucide_icon(
                                    LucideIcon::ShieldAlert,
                                    11.0,
                                    rgb(theme.warning),
                                ))
                                .child(self.render_forward_ui_text(
                                    self.i18n.t("forwards.detection.otherSsh"),
                                )),
                        )
                    })
                    .into_any_element(),
            ),
        )
        .child(div().w(px(128.0)).pr(px(16.0)).flex().justify_end().child(
            if ownership == RemotePortOwnership::MyRemoteForward {
                div()
                    .h(px(22.0))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .rounded(px(self.tokens.radii.sm))
                    .border_1()
                    .border_color(forwards_palette_alpha(theme.accent, FORWARDS_TW_ALPHA_40))
                    .bg(forwards_palette_alpha(theme.accent, 0x1f))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(theme.accent))
                    .child(Self::render_lucide_icon(
                        LucideIcon::Radio,
                        12.0,
                        rgb(theme.accent),
                    ))
                    .child(self.render_forward_ui_text(self.i18n.t("forwards.detection.myTunnel")))
                    .into_any_element()
            } else if already_forwarded {
                div()
                    .h(px(22.0))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .rounded(px(self.tokens.radii.sm))
                    .border_1()
                    .border_color(forwards_palette_alpha(theme.success, FORWARDS_TW_ALPHA_40))
                    .bg(forwards_palette_alpha(theme.success, 0x1f))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(theme.success))
                    .child(Self::render_lucide_icon(
                        LucideIcon::Activity,
                        12.0,
                        rgb(theme.success),
                    ))
                    .child(
                        self.render_forward_ui_text(
                            self.i18n.t("forwards.detection.alreadyForwarded"),
                        ),
                    )
                    .into_any_element()
            } else {
                self.render_forward_button(
                    self.i18n.t("forwards.detection.forward"),
                    Some(LucideIcon::Play),
                    ForwardButtonVariant::Ghost,
                    true,
                    has_background,
                    cx.listener(move |this, _event, _window, cx| {
                        this.create_local_forward_for_detected_port(
                            tab_id,
                            node_id.clone(),
                            forward_port.clone(),
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                )
                .h(px(24.0))
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .into_any_element()
            },
        ))
        .into_any_element()
    }

    pub(super) fn forward_row_base(
        &self,
        height: f32,
        bg: gpui::Rgba,
        corners: ForwardRowCorners,
    ) -> gpui::Div {
        let modern = self.tokens.is_modern_shell();
        div()
            .h(px(height))
            .w_full()
            .flex()
            .items_center()
            .bg(bg)
            .when(
                !modern && matches!(corners, ForwardRowCorners::Top),
                |row| row.rounded_t(px(rounded_shell_child_radius(self.tokens.radii.lg))),
            )
            .when(
                !modern && matches!(corners, ForwardRowCorners::Bottom),
                |row| row.rounded_b(px(rounded_shell_child_radius(self.tokens.radii.lg))),
            )
    }

    pub(super) fn forward_cell(&self, flex: f32, text: String) -> AnyElement {
        self.forward_cell_element(
            flex,
            self.render_forward_ui_text(text)
                .truncate()
                .into_any_element(),
        )
    }

    pub(super) fn forward_mono_cell(&self, flex: f32, text: String) -> AnyElement {
        self.forward_cell_element(
            flex,
            div()
                .truncate()
                .font_family(self.forward_mono_font())
                .font_features(oxideterm_gpui_ui::tabular_nums_features())
                .child(text)
                .into_any_element(),
        )
    }

    pub(super) fn forward_cell_element(&self, flex: f32, child: AnyElement) -> AnyElement {
        div()
            .flex_grow(flex)
            .flex_basis(px(0.0))
            .min_w(px(0.0))
            .flex()
            .items_center()
            .px_4()
            .child(child)
            .into_any_element()
    }
}
