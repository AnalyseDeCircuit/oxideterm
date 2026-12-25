use gpui::prelude::*;

use super::helpers::{
    ClassifiedRemotePort, ForwardButtonVariant, ForwardRowCorners, RemotePortFilter,
    RemotePortOwnership, classify_remote_ports, format_bytes, forward_status_key, forward_type_key,
    forwards_palette_alpha, forwards_palette_color, forwards_text_has_cjk, forwards_theme_border,
    forwards_theme_border_half, forwards_theme_card_bg, forwards_theme_card_surface,
    forwards_theme_hover_bg, forwards_theme_panel_bg, forwards_theme_sunken_bg,
    forwards_theme_with_alpha, forwards_transparent,
};
use super::{
    AnyElement, App, ButtonOptions, ButtonRadius, ButtonSize, Context, DetectedPort,
    FORWARDS_TABLE_HEADER_H, FORWARDS_TABLE_ROW_H, FORWARDS_TW_ALPHA_05, FORWARDS_TW_ALPHA_30,
    FORWARDS_TW_ALPHA_40, FORWARDS_TW_ALPHA_50, FORWARDS_TYPE_BADGE_H, ForwardRule, ForwardStats,
    ForwardStatus, ForwardType, ForwardsView, IconButtonOptions, LucideIcon, MouseDownEvent,
    NodeId, SharedString, TW_BLUE_300, TW_BLUE_400, TW_BLUE_500, TW_BLUE_900, TW_EMERALD_400,
    TW_EMERALD_800, TW_EMERALD_900, TW_GREEN_500, TW_ORANGE_400, TW_ORANGE_500, TW_PURPLE_400,
    TW_PURPLE_900, TW_RED_400, TW_RED_500, TW_RED_900, TW_RED_950, TW_YELLOW_400, TW_YELLOW_900,
    TabId, ToolbarButtonOptions, UiButtonVariant, Window, div, px, rgb, rounded_shell_child_radius,
};

impl ForwardsView {
    pub(super) fn render_forward_type_badge(&self, forward_type: ForwardType) -> AnyElement {
        let (bg, text) = match forward_type {
            ForwardType::Local => (TW_BLUE_900, TW_BLUE_400),
            ForwardType::Remote => (TW_PURPLE_900, TW_PURPLE_400),
            ForwardType::Dynamic => (TW_YELLOW_900, TW_YELLOW_400),
        };
        div()
            .h(px(FORWARDS_TYPE_BADGE_H))
            .px_2()
            .flex()
            .items_center()
            .rounded(px(self.tokens.radii.sm))
            .bg(forwards_palette_alpha(bg, FORWARDS_TW_ALPHA_30))
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(forwards_palette_color(text))
            .child(self.render_forward_ui_text(forward_type_key(forward_type, &self.i18n)))
            .into_any_element()
    }

    pub(super) fn render_forward_status(
        &self,
        status: &ForwardStatus,
        stats: Option<ForwardStats>,
    ) -> AnyElement {
        let (dot, text_color) = match status {
            ForwardStatus::Active => (TW_GREEN_500, self.tokens.ui.text_muted),
            ForwardStatus::Stopped => (self.tokens.ui.text_muted, self.tokens.ui.text_muted),
            ForwardStatus::Suspended => (TW_ORANGE_500, TW_ORANGE_400),
            ForwardStatus::Starting => (TW_BLUE_500, self.tokens.ui.text_muted),
            ForwardStatus::Error => (TW_RED_500, self.tokens.ui.text_muted),
        };
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .text_color(rgb(text_color))
            .child(
                div()
                    .size(px(8.0))
                    .rounded_full()
                    .bg(forwards_palette_color(dot)),
            )
            .child(self.render_forward_ui_text(self.i18n.t(forward_status_key(status))))
            .when_some(stats, |row, stats| {
                row.child(
                    div()
                        .ml_2()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .font_features(oxideterm_gpui_ui::tabular_nums_features())
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(Self::render_lucide_icon(
                            LucideIcon::Activity,
                            12.0,
                            rgb(self.tokens.ui.text_muted),
                        ))
                        .child(format!(
                            "{}/{} | ↑{} ↓{}",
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

    pub(super) fn render_forward_icon_button(
        &self,
        icon: LucideIcon,
        color: u32,
        has_background: bool,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Forwards table actions are Tauri icon Buttons. Use the workspace
        // wrapper so disabled/loading action semantics stay shared with other
        // toolbar-style controls.
        self.workspace_icon_action_button(
            icon,
            13.0,
            forwards_palette_color(color),
            IconButtonOptions {
                has_background,
                ..IconButtonOptions::opaque_toolbar(28.0, ButtonRadius::Md)
            },
            listener,
            cx,
        )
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
        div()
            .rounded(px(self.tokens.radii.xs))
            .border_1()
            .border_color(forwards_palette_alpha(TW_RED_900, FORWARDS_TW_ALPHA_50))
            .bg(forwards_palette_alpha(TW_RED_950, FORWARDS_TW_ALPHA_30))
            .p_3()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(forwards_palette_color(TW_RED_400))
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
        new_ports: Vec<DetectedPort>,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(new_ports.into_iter().map(|port| {
                let dismiss_port = port.port;
                let forward_port = port.clone();
                let forward_node_id = node_id.clone();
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
                    .border_color(forwards_palette_alpha(TW_BLUE_500, FORWARDS_TW_ALPHA_30))
                    .bg(forwards_palette_alpha(TW_BLUE_500, FORWARDS_TW_ALPHA_05))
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
                                forwards_palette_color(TW_BLUE_400),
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
                                            .text_color(forwards_palette_color(TW_BLUE_300))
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
                                .text_color(forwards_palette_color(TW_BLUE_400)),
                            )
                            .child(self.render_forward_icon_button(
                                LucideIcon::X,
                                self.tokens.ui.text_muted,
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
                                forwards_palette_color(TW_EMERALD_400),
                            ))
                            .child(self.render_forwards_section_title(
                                self.i18n.t("forwards.detection.remotePorts"),
                            ))
                            .when(!forwarding_view.detected_ports.is_empty(), |header| {
                                header.child(
                                    div()
                                        .text_size(px(self.tokens.metrics.ui_text_xs))
                                        .text_color(rgb(theme.text_muted))
                                        .child(format!("({visible_port_count})")),
                                )
                            }),
                    )
                    .when(show_filters, |header| {
                        header.child(
                            div()
                                .flex()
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
                                        Some((TW_PURPLE_900, TW_PURPLE_400)),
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
                                        Some((TW_YELLOW_900, TW_ORANGE_400)),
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
            .child(
                forwards_theme_card_surface(
                    div()
                        .rounded(px(self.tokens.radii.lg))
                        .border_1()
                        .border_color(forwards_theme_border(theme.border, has_background))
                        .overflow_hidden()
                        .bg(forwards_theme_card_bg(theme.bg_card, has_background)),
                    theme.bg_card,
                )
                .child(
                    self.forward_row_base(
                        FORWARDS_TABLE_HEADER_H,
                        forwards_theme_panel_bg(theme.bg_panel, has_background),
                        ForwardRowCorners::Top,
                    )
                    .border_b_1()
                    .border_color(forwards_theme_border(theme.border, has_background))
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .text_color(rgb(theme.text_muted))
                    .child(self.forward_cell(1.0, self.i18n.t("forwards.detection.port")))
                    .child(self.forward_cell(1.4, self.i18n.t("forwards.detection.bindAddr")))
                    .child(self.forward_cell(1.4, self.i18n.t("forwards.detection.process")))
                    .child(
                        div()
                            .w(px(128.0))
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
                                .rounded_b(px(rounded_shell_child_radius(self.tokens.radii.lg)))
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
                })),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_remote_port_filter_chip(
        &self,
        filter: RemotePortFilter,
        active_filter: RemotePortFilter,
        label: String,
        count: usize,
        accent: Option<(u32, u32)>,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let selected = filter == active_filter;
        let (bg, border, text_color) = if selected {
            match accent {
                Some((accent_bg, accent_fg)) => (
                    forwards_palette_alpha(accent_bg, FORWARDS_TW_ALPHA_40),
                    forwards_palette_alpha(accent_fg, FORWARDS_TW_ALPHA_50),
                    forwards_palette_color(accent_fg),
                ),
                None => (
                    forwards_theme_panel_bg(theme.bg_panel, has_background),
                    forwards_theme_border(theme.border, has_background),
                    rgb(theme.text),
                ),
            }
        } else {
            let fg = match accent {
                Some((_, accent_fg)) if filter == RemotePortFilter::OtherSsh => {
                    forwards_palette_color(accent_fg)
                }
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
            forwards_palette_alpha(TW_YELLOW_900, FORWARDS_TW_ALPHA_05)
        } else {
            forwards_theme_sunken_bg(theme.bg_sunken, has_background)
        };
        let port_color = match ownership {
            RemotePortOwnership::MyRemoteForward => forwards_palette_color(TW_PURPLE_400),
            RemotePortOwnership::OtherSshTunnel => forwards_palette_color(TW_ORANGE_400),
            RemotePortOwnership::Service => forwards_palette_color(TW_EMERALD_400),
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
        .border_b_1()
        .border_color(forwards_theme_border_half(theme.border, has_background))
        .hover(move |row| row.bg(forwards_theme_hover_bg(theme.bg_hover, has_background)))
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
                                    TW_ORANGE_400,
                                    FORWARDS_TW_ALPHA_40,
                                ))
                                .bg(forwards_palette_alpha(TW_YELLOW_900, FORWARDS_TW_ALPHA_30))
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(forwards_palette_color(TW_ORANGE_400))
                                .child(Self::render_lucide_icon(
                                    LucideIcon::ShieldAlert,
                                    11.0,
                                    forwards_palette_color(TW_ORANGE_400),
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
                    .border_color(forwards_palette_alpha(TW_PURPLE_400, FORWARDS_TW_ALPHA_40))
                    .bg(forwards_palette_alpha(TW_PURPLE_900, FORWARDS_TW_ALPHA_30))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(forwards_palette_color(TW_PURPLE_400))
                    .child(Self::render_lucide_icon(
                        LucideIcon::Radio,
                        12.0,
                        forwards_palette_color(TW_PURPLE_400),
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
                    .border_color(forwards_palette_alpha(TW_EMERALD_800, FORWARDS_TW_ALPHA_40))
                    .bg(forwards_palette_alpha(TW_EMERALD_900, FORWARDS_TW_ALPHA_30))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(forwards_palette_color(TW_EMERALD_400))
                    .child(Self::render_lucide_icon(
                        LucideIcon::Activity,
                        12.0,
                        forwards_palette_color(TW_EMERALD_400),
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
        div()
            .h(px(height))
            .w_full()
            .flex()
            .items_center()
            .bg(bg)
            .when(matches!(corners, ForwardRowCorners::Top), |row| {
                row.rounded_t(px(rounded_shell_child_radius(self.tokens.radii.lg)))
            })
            .when(matches!(corners, ForwardRowCorners::Bottom), |row| {
                row.rounded_b(px(rounded_shell_child_radius(self.tokens.radii.lg)))
            })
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
                .child(text)
                .into_any_element(),
        )
    }

    pub(super) fn forward_cell_element(&self, flex: f32, child: AnyElement) -> AnyElement {
        div()
            .flex_grow_1()
            .flex_basis(px(0.0))
            .min_w(px(0.0))
            .px_4()
            .when(flex > 1.0, |cell| cell.flex_grow_1())
            .child(child)
            .into_any_element()
    }
}
