//! Owns host-monitor presentation inside Host Tools.

use super::*;

use gpui::{Div, StatefulInteractiveElement};
use oxideterm_connection_monitor::{
    CompactMonitorOptions, CompactMonitorRow, MonitorSectionKind, MonitorSparklineKind,
    MonitorUsageKind, ProfilerFailure, ProfilerState, ResourceTrendSample,
    compact_monitor_row_signature, compact_monitor_rows_with_options, format_boot_time,
    format_compact_system_parts, format_compact_uptime, has_cpu_trend_series,
    has_network_trend_series, metrics_source_label_key, rtt_level,
};

mod charts;
use charts::{
    render_compact_usage_row, render_cpu_core_pair_row, render_sparkline, usage_value_color,
};

pub struct MonitorRenderContext {
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub mono_font_family: SharedString,
    pub selectable_text: HostToolsText,
    pub sidebar_width: f32,
}

#[derive(Clone)]
struct CompactMonitorRenderContext {
    tokens: ThemeTokens,
    i18n: I18n,
    mono_font_family: SharedString,
    connection_id: String,
    cpu_level: MonitorValueLevel,
    history: Arc<[ResourceTrendSample]>,
}

impl HostToolsEntity {
    pub fn render_host_monitor_panel(
        &self,
        render: &MonitorRenderContext,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let connections = self.monitor_connections();
        let Some(active) = self.selected_connection_id_owned().and_then(|id| {
            connections
                .iter()
                .find(|connection| connection.connection_id == id)
        }) else {
            return host_tools_center_state(
                "lucide/wifi-off.svg",
                render.tokens.ui.text_muted,
                render.i18n.t("profiler.panel.no_connection"),
                &render.selectable_text,
                cx,
            );
        };
        let selected_id = active.connection_id.as_str();
        let (current, profiler_state) = self.monitor_current(selected_id);
        let metrics = current.as_deref();
        let failure = self.profiler_failure(selected_id);
        let is_running = profiler_state == ProfilerState::Running;
        let failure_key = match failure {
            Some(reason @ (ProfilerFailure::CredentialRequired | ProfilerFailure::LoginAction)) => {
                Some(reason.label_key())
            }
            _ if failure.is_some()
                || profiler_state == ProfilerState::Degraded
                || metrics.is_some_and(|m| {
                    matches!(m.source, MetricsSource::Unsupported | MetricsSource::Failed)
                }) =>
            {
                Some("profiler.panel.sampling_failed")
            }
            _ => None,
        };
        let theme = render.tokens.ui;
        let header = div()
            .flex_none()
            .w_full()
            .min_w_0()
            .px_3()
            .pt_3()
            .pb_2()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .border_b_1()
            .border_color(if render.tokens.is_modern_shell() {
                oxideterm_gpui_ui::hairline_divider_color(&render.tokens, false)
            } else {
                rgba((theme.border << 8) | MONITOR_BORDER_ALPHA)
            })
            .when_some(metrics, |header, metrics| {
                self.render_monitor_header_summary(header, selected_id, metrics, render, cx)
            });
        let body = if let Some(metrics) = metrics {
            self.render_compact_monitor_metrics(metrics, selected_id, failure_key, render, cx)
        } else if let Some(reason) = failure_key {
            self.render_inventory_failure(
                selected_id,
                render.i18n.t(reason),
                &render.tokens,
                &render.i18n,
                &render.selectable_text,
                cx,
            )
        } else if is_running {
            host_tools_center_state(
                "lucide/activity.svg",
                theme.text_muted,
                render.i18n.t("profiler.panel.sampling"),
                &render.selectable_text,
                cx,
            )
        } else {
            let detecting = self.remote_env_detection_running(selected_id);
            let system_known = self
                .connection_os_type(selected_id)
                .is_some_and(|os| !os.eq_ignore_ascii_case("unknown"));
            let message = host_tools_center_message(
                "lucide/activity.svg",
                theme.text_muted,
                render.i18n.t(if detecting {
                    "profiler.panel.detecting_system"
                } else if system_known {
                    "profiler.panel.sampling_failed"
                } else {
                    "profiler.panel.system_unavailable"
                }),
                &render.selectable_text,
                cx,
            );
            #[cfg(not(target_family = "wasm"))]
            let message = if !detecting
                && !system_known
                && let Some(handle) = self
                    .desktop_registry()
                    .and_then(|registry| registry.get(selected_id))
            {
                self.render_probe_failure(message.into_any_element(), Some(&handle), render, cx)
            } else {
                message.size_full().flex_1().into_any_element()
            };
            #[cfg(target_family = "wasm")]
            let message = message.size_full().flex_1().into_any_element();
            message
        };

        div()
            .id("host-monitor-panel")
            .debug_selector(|| "host-monitor-panel".into())
            .w_full()
            .min_w_0()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .when(metrics.is_some(), |panel| panel.child(header))
            .child(body)
            .into_any_element()
    }

    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn render_probe_state(
        &self,
        render: &MonitorRenderContext,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        use oxideterm_ssh::{CommandChannelState::*, RemoteEnvFailure};

        let id = self.selected_connection_id()?;
        let state = self.tool_channel_state(id);
        // The channel gates the power control. OS detection only gates an enabled tool.
        if state == Available
            && (!self.active_tool().monitoring_enabled(&self.monitoring) || !self.commands_paused())
        {
            return None;
        }
        let handle = self.page_command_handle();
        let diagnostics = handle
            .as_ref()
            .is_some_and(|h| h.remote_env_diagnostics().is_some());
        let (reason, failed) = match state {
            Disabled => ("profiler.probe.disabled", false),
            Probing => ("profiler.probe.probing", false),
            Unknown if !diagnostics => ("profiler.probe.channel_pending", false),
            Available if !diagnostics => ("profiler.panel.detecting_system", false),
            Available => ("profiler.panel.system_unavailable", true),
            NeedsConfirmation => ("profiler.probe.credential_required", true),
            _ => {
                let invalid_login = handle.as_ref().is_some_and(|h| {
                    h.command_channel_failures()
                        .last()
                        .is_some_and(|(_, p)| p.failure == RemoteEnvFailure::InvalidLogin)
                });
                (
                    if invalid_login {
                        "profiler.probe.invalid_login"
                    } else {
                        "terminal.shell_ide.ssh_probe_failed"
                    },
                    true,
                )
            }
        };
        let message = host_tools_center_message(
            if failed {
                "lucide/alert-triangle.svg"
            } else {
                "lucide/activity.svg"
            },
            if failed {
                render.tokens.ui.error
            } else {
                render.tokens.ui.text_muted
            },
            render.i18n.t(reason),
            &render.selectable_text,
            cx,
        );
        Some(self.render_probe_failure(
            message.into_any_element(),
            handle.as_ref().filter(|_| failed),
            render,
            cx,
        ))
    }

    #[cfg(not(target_family = "wasm"))]
    fn render_probe_failure(
        &self,
        message: AnyElement,
        handle: Option<&oxideterm_ssh::SshConnectionHandle>,
        render: &MonitorRenderContext,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use oxideterm_gpui_ui::button::{ButtonOptions, ButtonSize, ButtonVariant, button_with};

        let theme = render.tokens.ui;
        let Some(id) = self.selected_connection_id() else {
            return message;
        };
        let expanded = self.expanded_probe_connection.as_deref() == Some(id);
        let target = id.to_owned();
        let mut actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap_2();
        if handle.is_some() {
            let toggle = button_with(
                &render.tokens,
                render.i18n.t(if expanded {
                    "connections.trace.failure.collapse"
                } else {
                    "profiler.probe.details"
                }),
                ButtonOptions {
                    variant: ButtonVariant::Link,
                    size: ButtonSize::Sm,
                    ..Default::default()
                },
            )
            .id(host_tools_row_id("host-monitor-probe", id, "toggle"))
            .debug_selector(|| "host-monitor-probe-toggle".into())
            .text_color(rgb(theme.accent))
            .hover(|button| button.underline())
            .on_click(cx.listener(move |host, _, _, cx| {
                cx.stop_propagation();
                if host.selected_connection_id() == Some(target.as_str()) {
                    host.expanded_probe_connection = (!expanded).then(|| target.clone());
                    cx.notify();
                }
            }));
            actions = actions.child(toggle);
        }
        if handle.is_some_and(|h| h.remote_env_diagnostics().is_some()) && self.channel_ready(id) {
            let target = id.to_owned();
            actions = actions.child(
                button_with(
                    &render.tokens,
                    render.i18n.t("sidebar.host_tools_polling.retry"),
                    ButtonOptions {
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        ..Default::default()
                    },
                )
                .id(host_tools_row_id("host-monitor-probe", id, "retry"))
                .debug_selector(|| "host-monitor-system-retry".into())
                .on_click(cx.listener(move |host, _, _, cx| {
                    cx.stop_propagation();
                    if host.selected_connection_id() == Some(target.as_str()) {
                        host.refresh_current_tool(true, cx);
                    }
                })),
            );
        }
        let body = div()
            .id(host_tools_row_id("host-monitor-probe", id, "scroll"))
            .debug_selector(|| "host-tool-probe-content".into())
            .min_h_0()
            .flex_initial()
            .overflow_y_scroll()
            .child(message)
            .child(actions)
            .when_some(handle.filter(|_| expanded), |body, handle| {
                let state = handle.command_channel_state();
                let attempts = if state.blocked() {
                    handle.command_channel_failures()
                } else {
                    handle
                        .remote_env_diagnostics()
                        .map(|report| report.attempts.clone())
                        .unwrap_or_default()
                };
                let details = if attempts.is_empty() {
                    render.i18n.t("profiler.probe.no_result")
                } else {
                    attempts
                        .iter()
                        .map(|(kind, probe)| {
                            use oxideterm_ssh::SshCommandChannel::*;
                            let key = match kind {
                                Exec => "profiler.probe.exec",
                                Shell => "profiler.probe.shell",
                                PtyShell => "profiler.probe.pty_shell",
                            };
                            probe_description(&render.i18n, key, probe)
                        })
                        .collect::<Vec<_>>()
                        .join("\n\n")
                };
                let login_hint = matches!(
                    state,
                    oxideterm_ssh::CommandChannelState::Unavailable
                        | oxideterm_ssh::CommandChannelState::Unknown
                )
                .then(|| render.i18n.ssh_login_actions_hint(handle.has_shell_login()));
                body.child(
                    render
                        .selectable_text
                        .centered_failure_details(
                            "host-monitor-probe",
                            id,
                            login_hint.map(|hint| ("host-monitor-login-hint", hint)),
                            &details,
                            &render.tokens,
                            cx,
                        )
                        .debug_selector(|| "host-monitor-probe-details".into()),
                )
            });
        div()
            .debug_selector(|| "host-tool-probe".into())
            .size_full()
            .min_h_0()
            .flex()
            .flex_col()
            .justify_center()
            .child(body)
            .into_any_element()
    }

    fn render_monitor_header_summary(
        &self,
        header: Div,
        selected_id: &str,
        metrics: &ResourceMetrics,
        render: &MonitorRenderContext,
        cx: &mut Context<Self>,
    ) -> Div {
        let tokens = render.tokens;
        let theme = tokens.ui;
        let info = metrics.system_info.as_ref();
        let show_source = matches!(
            metrics.source,
            MetricsSource::Partial | MetricsSource::RttOnly
        );
        let left = if let Some(uptime) = info.and_then(|info| info.uptime_seconds) {
            let uptime_row = div()
                .min_w_0()
                .flex_1()
                .flex()
                .items_center()
                .gap_1()
                .text_color(rgb(theme.text_muted))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(render.i18n.t("profiler.panel.uptime")),
                )
                .child(
                    div()
                        .flex_none()
                        .font_family(render.mono_font_family.clone())
                        .child(format_compact_uptime(uptime)),
                );
            if let Some(boot_time) = info
                .and_then(|info| info.boot_time_ms)
                .and_then(format_boot_time)
            {
                let boot_label = render.i18n.t("profiler.panel.boot_time");
                uptime_row
                    .id(host_tools_row_id(
                        "host-monitor-uptime",
                        selected_id,
                        "uptime",
                    ))
                    .tooltip(move |_window, cx| {
                        oxideterm_gpui_ui::tooltip::tooltip_view(
                            tokens,
                            format!("{boot_label}: {boot_time}"),
                            None,
                            cx,
                        )
                    })
                    .into_any_element()
            } else {
                uptime_row.into_any_element()
            }
        } else {
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_color(rgb(theme.text_muted))
                .when(show_source, |row| {
                    row.child(monitor_source_label(&render.i18n, metrics.source))
                })
                .into_any_element()
        };
        let has_left = info.and_then(|info| info.uptime_seconds).is_some() || show_source;
        let (os_label, arch_label) = info
            .map(format_compact_system_parts)
            .unwrap_or((None, None));
        header
            .when(os_label.is_some() || arch_label.is_some(), |header| {
                header.child(
                    div()
                        .px_1()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .when_some(os_label, |row, os| {
                            row.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(tokens.metrics.ui_text_xs))
                                    .child(Self::render_monitor_text_with_role(
                                        render,
                                        HostToolsTextRole::PlainDocument,
                                        "host-monitor-system",
                                        selected_id,
                                        os,
                                        theme.text_secondary,
                                        cx,
                                    )),
                            )
                        })
                        .when_some(arch_label, |row, arch| {
                            row.child(
                                div()
                                    .flex_none()
                                    .font_family(render.mono_font_family.clone())
                                    .text_size(px(tokens.metrics.ui_text_2xs))
                                    .text_color(rgb(theme.text_muted))
                                    .child(arch),
                            )
                        }),
                )
            })
            .when(has_left || metrics.ssh_rtt_ms.is_some(), |header| {
                header.child(
                    div()
                        .px_1()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_size(px(tokens.metrics.ui_text_2xs))
                        .child(left)
                        .child(div().flex_none().flex().items_center().gap_2().when_some(
                            metrics.ssh_rtt_ms,
                            |row, ms| {
                                row.child(
                                    div()
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_color(rgb(theme.text_muted))
                                                .child(render.i18n.t("profiler.panel.rtt")),
                                        )
                                        .child(
                                            div()
                                                .font_family(render.mono_font_family.clone())
                                                .text_color(usage_value_color(
                                                    rtt_level(Some(ms)),
                                                    &theme,
                                                ))
                                                .child(format!("{ms} ms")),
                                        ),
                                )
                            },
                        )),
                )
            })
    }

    fn render_compact_monitor_metrics(
        &self,
        metrics: &ResourceMetrics,
        connection_id: &str,
        failure_key: Option<&str>,
        render: &MonitorRenderContext,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let history: Arc<[ResourceTrendSample]> = self.monitor_trend_history(connection_id).into();
        let options = CompactMonitorOptions {
            cpu_cores_expanded: self.monitor_cpu_cores_expanded(connection_id),
            show_cpu_sparkline: has_cpu_trend_series(&history),
            show_network_sparkline: has_network_trend_series(&history),
        };
        let rows = compact_monitor_rows_with_options(metrics, options, None);
        let layout = compact_monitor_layout_for_width(render.sidebar_width);
        let signatures = rows
            .iter()
            .map(compact_monitor_row_signature)
            .collect::<Vec<_>>();
        self.sync_compact_monitor_list_signatures(
            &compact_monitor_list_identity(connection_id, layout),
            &signatures,
        );
        if rows.is_empty() {
            if let Some(key) = failure_key {
                return self.render_inventory_failure(
                    connection_id,
                    render.i18n.t(key),
                    &render.tokens,
                    &render.i18n,
                    &render.selectable_text,
                    cx,
                );
            }
            return host_tools_center_state(
                "lucide/activity.svg",
                render.tokens.ui.text_muted,
                render.i18n.t("profiler.panel.no_data"),
                &render.selectable_text,
                cx,
            );
        }
        let row_render = CompactMonitorRenderContext {
            tokens: render.tokens,
            i18n: render.i18n.clone(),
            mono_font_family: render.mono_font_family.clone(),
            connection_id: connection_id.to_owned(),
            cpu_level: percent_level(metrics.cpu_percent.filter(|value| value.is_finite())),
            history,
        };
        let state = self.compact_monitor_list_state();
        let spec = TauriVirtualListSpec::new(
            px(COMPACT_MONITOR_LIST_ESTIMATED_ROW_HEIGHT),
            COMPACT_MONITOR_LIST_OVERSCAN,
        );
        let host_tools = cx.entity();
        let list = div()
            .id("host-tools-monitor-metrics-scroll")
            .w_full()
            .flex_1()
            .min_h_0()
            .child(tauri_virtual_list(
                state,
                spec,
                move |index, _window, cx| {
                    host_tools.update(cx, |host_tools, cx| {
                        rows.get(index).map_or_else(
                            || div().into_any_element(),
                            |row| {
                                host_tools.render_compact_monitor_virtual_row(
                                    row,
                                    layout,
                                    &row_render,
                                    cx,
                                )
                            },
                        )
                    })
                },
            ))
            .into_any_element();
        match failure_key {
            Some(key) => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(self.render_inline_failure(
                    connection_id,
                    render.i18n.t(key),
                    &render.tokens,
                    &render.i18n,
                    &render.selectable_text,
                    cx,
                ))
                .child(list)
                .into_any_element(),
            None => list,
        }
    }

    fn render_compact_monitor_virtual_row(
        &self,
        row: &CompactMonitorRow,
        layout: CompactMonitorLayout,
        render: &CompactMonitorRenderContext,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tokens = render.tokens;
        let theme = tokens.ui;
        match row {
            CompactMonitorRow::Usage {
                kind,
                detail,
                percent,
                level,
            } => {
                let row =
                    render_compact_usage_row(kind, detail.as_deref(), *percent, *level, render);
                if matches!(
                    kind,
                    MonitorUsageKind::Cpu {
                        expandable: true,
                        ..
                    }
                ) {
                    let connection_id = render.connection_id.clone();
                    row.id(host_tools_row_id(
                        "host-monitor-cpu-row",
                        &connection_id,
                        "cpu",
                    ))
                    .cursor_pointer()
                    .hover(move |row| row.bg(rgb(theme.bg_hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |host_tools, _event, _window, cx| {
                            host_tools.toggle_monitor_cpu_cores(connection_id.clone(), cx);
                            cx.stop_propagation();
                        }),
                    )
                    .into_any_element()
                } else {
                    row.into_any_element()
                }
            }
            CompactMonitorRow::CpuCorePair { left, right } => {
                render_cpu_core_pair_row(left, right.as_ref(), render).into_any_element()
            }
            CompactMonitorRow::LoadAverage { value } => {
                compact_row(COMPACT_MONITOR_METRIC_ROW_HEIGHT)
                    .justify_between()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(theme.text_muted))
                            .child(render.i18n.t("profiler.panel.load_avg")),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_family(render.mono_font_family.clone())
                            .text_color(rgb(theme.text_secondary))
                            .child(value.clone()),
                    )
                    .into_any_element()
            }
            CompactMonitorRow::Sparkline { kind } => {
                render_sparkline(render, *kind == MonitorSparklineKind::Cpu).into_any_element()
            }
            CompactMonitorRow::SectionHeader { kind, disk_io } => {
                let modern = tokens.is_modern_shell();
                compact_row(COMPACT_MONITOR_SECTION_ROW_HEIGHT)
                    .justify_between()
                    .bg(if modern {
                        rgb(theme.bg)
                    } else {
                        rgba((theme.bg_sunken << 8) | 0x45)
                    })
                    .border_t_1()
                    .border_color(crate::helpers::host_tools_divider(&tokens))
                    .child(compact_section_label(
                        monitor_section_label_key(*kind),
                        render,
                    ))
                    .when_some(disk_io.as_ref(), |row, meta| {
                        row.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_family(render.mono_font_family.clone())
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .text_color(rgb(if meta.active {
                                    theme.text_secondary
                                } else {
                                    theme.text_muted
                                }))
                                .child(format!("R {} · W {}", meta.read, meta.write)),
                        )
                    })
                    .into_any_element()
            }
            CompactMonitorRow::NetworkSummary {
                rx,
                tx,
                rx_active,
                tx_active,
            } => {
                let rates =
                    render_bandwidth(rx.as_deref(), tx.as_deref(), *rx_active, *tx_active, render)
                        .text_size(px(tokens.metrics.ui_text_xs));
                render_bandwidth_row(
                    compact_section_label("profiler.panel.network", render),
                    rates,
                    COMPACT_MONITOR_NETWORK_SUMMARY_ROW_HEIGHT,
                    layout,
                )
                .bg(if tokens.is_modern_shell() {
                    rgb(theme.bg)
                } else {
                    rgba((theme.bg_sunken << 8) | 0x45)
                })
                .border_t_1()
                .border_color(crate::helpers::host_tools_divider(&tokens))
                .into_any_element()
            }
            CompactMonitorRow::Interface {
                name,
                rx,
                tx,
                rx_active,
                tx_active,
            } => {
                let label = div()
                    .min_w_0()
                    .truncate()
                    .font_family(render.mono_font_family.clone())
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_secondary))
                    .child(name.clone());
                let rates = render_bandwidth(Some(rx), Some(tx), *rx_active, *tx_active, render)
                    .text_size(px(tokens.metrics.ui_text_2xs));
                render_bandwidth_row(label, rates, COMPACT_MONITOR_INTERFACE_ROW_HEIGHT, layout)
                    .into_any_element()
            }
            CompactMonitorRow::Process {
                pid,
                command,
                memory_percent,
                level,
            } => compact_row(COMPACT_MONITOR_PROCESS_ROW_HEIGHT)
                .text_size(px(tokens.metrics.ui_text_xs))
                .justify_between()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(theme.text))
                        .child(command.clone()),
                )
                .child(
                    div()
                        .w(px(62.0))
                        .flex_none()
                        .truncate()
                        .text_align(gpui::TextAlign::Right)
                        .font_family(render.mono_font_family.clone())
                        .text_size(px(tokens.metrics.ui_text_2xs))
                        .text_color(rgb(theme.text_muted))
                        .child(format!("#{pid}")),
                )
                .child(
                    div()
                        .w(px(40.0))
                        .flex_none()
                        .text_align(gpui::TextAlign::Right)
                        .font_family(render.mono_font_family.clone())
                        .text_color(usage_value_color(*level, &theme))
                        .child(memory_percent.clone()),
                )
                .into_any_element(),
            CompactMonitorRow::Retry { .. } => div().into_any_element(),
        }
    }

    fn render_monitor_text_with_role(
        render: &MonitorRenderContext,
        role: HostToolsTextRole,
        scope: &str,
        key: impl AsRef<str>,
        text: impl Into<String>,
        color: u32,
        cx: &mut App,
    ) -> AnyElement {
        render
            .selectable_text
            .render_label(role, scope, key, text, color, cx)
    }
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn probe_reason(i18n: &I18n, failure: oxideterm_ssh::RemoteEnvFailure) -> String {
    let mut reason = i18n.t(&format!("profiler.probe.{}", failure.code()));
    if let oxideterm_ssh::RemoteEnvFailure::Exit(code) = failure {
        reason = reason.replace("{{code}}", &code.to_string());
    }
    reason
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn probe_description(
    i18n: &I18n,
    key: &str,
    probe: &oxideterm_ssh::RemoteEnvProbe,
) -> String {
    let mut stage = i18n.t(&format!("profiler.probe.{}", probe.stage.code()));
    if let oxideterm_ssh::RemoteEnvStage::LoginAction(step) = probe.stage {
        stage = stage.replace("{{step}}", &step.to_string());
    }
    let reason = probe_reason(i18n, probe.failure);
    let mut text = format!("{} · {stage} · {reason}", i18n.t(key));
    if let Some(line) = probe.last_line() {
        text.push('\n');
        text.push_str(&i18n.t("profiler.probe.last_line").replace("{{line}}", line));
    }
    text
}

fn compact_row(height: f32) -> Div {
    div()
        .w_full()
        .min_w_0()
        .h(px(height))
        .px(px(COMPACT_MONITOR_ROW_SIDE_PADDING))
        .flex()
        .items_center()
        .gap_2()
}

fn compact_section_label(label: &str, render: &CompactMonitorRenderContext) -> Div {
    div()
        .min_w_0()
        .truncate()
        .text_size(px(render.tokens.metrics.ui_text_2xs))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(rgb(render.tokens.ui.text_secondary))
        .child(render.i18n.t(label))
}

fn render_bandwidth(
    rx: Option<&str>,
    tx: Option<&str>,
    rx_active: bool,
    tx_active: bool,
    render: &CompactMonitorRenderContext,
) -> Div {
    let theme = render.tokens.ui;
    let mut values = div()
        .min_w_0()
        .flex()
        .items_center()
        .gap_2()
        .font_family(render.mono_font_family.clone())
        .text_color(rgb(theme.text_muted));
    for (arrow, value, active) in [('↓', rx, rx_active), ('↑', tx, tx_active)] {
        if let Some(value) = value {
            values = values.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(if active { theme.text } else { theme.text_muted }))
                    .child(format!("{arrow} {value}")),
            );
        }
    }
    values.when(rx.is_none() && tx.is_none(), |values| values.child("—"))
}

fn render_bandwidth_row(label: Div, rates: Div, height: f32, layout: CompactMonitorLayout) -> Div {
    match layout {
        CompactMonitorLayout::Inline => compact_row(height)
            .justify_between()
            .child(label.flex_1())
            .child(rates),
        CompactMonitorLayout::Stacked => compact_row(COMPACT_MONITOR_STACKED_ROW_HEIGHT)
            .flex_col()
            .items_start()
            .justify_center()
            .gap_1()
            .child(label.w_full())
            .child(rates.w_full()),
    }
}

fn monitor_source_label(i18n: &I18n, source: MetricsSource) -> String {
    format!(
        "{}: {}",
        i18n.t("profiler.panel.source"),
        i18n.t(metrics_source_label_key(source))
    )
}

fn monitor_section_label_key(kind: MonitorSectionKind) -> &'static str {
    match kind {
        MonitorSectionKind::CpuCores => "profiler.detail.cpu_cores",
        MonitorSectionKind::Mounts => "profiler.panel.mounts",
        MonitorSectionKind::Gpus => "profiler.panel.gpus",
        MonitorSectionKind::Interfaces => "profiler.panel.interfaces",
        MonitorSectionKind::TopProcesses => "profiler.panel.top_processes",
    }
}

fn compact_monitor_layout_for_width(sidebar_width: f32) -> CompactMonitorLayout {
    if sidebar_width <= COMPACT_MONITOR_STACKED_LAYOUT_MAX_WIDTH {
        CompactMonitorLayout::Stacked
    } else {
        CompactMonitorLayout::Inline
    }
}

fn compact_monitor_list_identity(connection_id: &str, layout: CompactMonitorLayout) -> String {
    let mode = match layout {
        CompactMonitorLayout::Inline => "inline",
        CompactMonitorLayout::Stacked => "stacked",
    };
    format!("host-tools-monitor:{connection_id}:{mode}")
}
