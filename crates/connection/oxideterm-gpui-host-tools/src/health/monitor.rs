//! Owns host-monitor presentation inside Host Tools.

use super::*;

use gpui::{Div, StatefulInteractiveElement};
use oxideterm_connection_monitor::{
    MonitorCpuCoreCell, ProfilerFailure, ProfilerState, ResourceTrendSample, capacity_percent,
    format_boot_time, format_compact_capacity, format_compact_system_parts, format_compact_uptime,
    format_rate, gpu_label, has_cpu_trend_series, has_network_trend_series, has_sampled_cpu_cores,
    metrics_source_label_key, resource_metrics_is_rtt_only, rtt_level,
};

mod charts;
pub(crate) use charts::usage_value_color;
use charts::{
    hero_value_color, render_cpu_core_cell, render_cpu_hero_sparkline, render_network_area_chart,
    render_stacked_memory_bar, render_usage_bar,
};

const MONITOR_DUAL_HERO_MIN_WIDTH: f32 = 250.0;
const MONITOR_FOUR_COL_CORES_MIN_WIDTH: f32 = 420.0;
const MONITOR_MAX_MOUNTS: usize = 8;
const MONITOR_MAX_INTERFACES: usize = 8;
const MONITOR_MAX_GPUS: usize = 4;
const MONITOR_MAX_TOP_PROCESSES: usize = 5;

pub struct MonitorRenderContext {
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub mono_font_family: SharedString,
    pub selectable_text: HostToolsText,
    pub sidebar_width: f32,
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
            .pt_2p5()
            .pb_2p5()
            .flex()
            .flex_col()
            .gap(px(5.0))
            .border_b_1()
            .border_color(crate::helpers::host_tools_divider(&render.tokens))
            .when_some(metrics, |header, metrics| {
                self.render_monitor_header_summary(header, selected_id, metrics, render, cx)
            });
        let body = if let Some(metrics) = metrics {
            self.render_monitor_dashboard(metrics, selected_id, failure_key, render, cx)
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
        let id = self.selected_connection_id()?;
        let state = self.tool_channel_state(id);
        // The channel gates the power control. OS detection only gates an enabled tool.
        if state == oxideterm_ssh::CommandChannelState::Available
            && (!self.active_tool().monitoring_enabled(&self.monitoring) || !self.commands_paused())
        {
            return None;
        }
        let handle = self.page_command_handle();
        let (reason, failed) = Self::probe_reason(state, handle.as_ref());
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
    pub(crate) fn probe_reason(
        state: oxideterm_ssh::CommandChannelState,
        handle: Option<&oxideterm_ssh::SshConnectionHandle>,
    ) -> (&'static str, bool) {
        use oxideterm_ssh::{CommandChannelState::*, RemoteEnvFailure};
        let diagnostics = handle.is_some_and(|h| h.remote_env_diagnostics().is_some());
        match state {
            Disabled => ("profiler.probe.disabled", false),
            Probing => ("profiler.probe.probing", false),
            Unknown if !diagnostics => ("profiler.probe.channel_pending", false),
            Available if !diagnostics => ("profiler.panel.detecting_system", false),
            Available => ("profiler.panel.system_unavailable", true),
            NeedsConfirmation => ("profiler.probe.credential_required", true),
            _ if handle.is_some_and(|h| {
                h.command_channel_failures()
                    .last()
                    .is_some_and(|(_, p)| p.failure == RemoteEnvFailure::InvalidLogin)
            }) =>
            {
                ("profiler.probe.invalid_login", true)
            }
            _ => ("terminal.shell_ide.ssh_probe_failed", true),
        }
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
        let modern = tokens.is_modern_shell();
        let info = metrics.system_info.as_ref();
        let show_source = matches!(
            metrics.source,
            MetricsSource::Partial | MetricsSource::RttOnly
        );
        let status_dot_color = match metrics.source {
            MetricsSource::Full => theme.success,
            MetricsSource::Partial | MetricsSource::RttOnly => theme.warning,
            MetricsSource::Failed | MetricsSource::Unsupported => theme.error,
        };
        let left = if let Some(uptime) = info.and_then(|info| info.uptime_seconds) {
            let uptime_row = div()
                .min_w_0()
                .flex_1()
                .flex()
                .items_center()
                .gap(px(5.0))
                .text_color(rgb(theme.text_muted))
                .child(
                    div()
                        .flex_none()
                        .size(px(6.0))
                        .rounded_full()
                        .bg(rgb(status_dot_color)),
                )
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
                        .font_features(oxideterm_gpui_ui::tabular_nums_features())
                        .text_color(rgb(theme.text_secondary))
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
                .flex()
                .items_center()
                .gap(px(5.0))
                .text_color(rgb(theme.text_muted))
                .when(show_source, |row| {
                    row.child(
                        div()
                            .flex_none()
                            .size(px(6.0))
                            .rounded_full()
                            .bg(rgb(status_dot_color)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(monitor_source_label(&render.i18n, metrics.source)),
                    )
                })
                .into_any_element()
        };
        let has_left = info.and_then(|info| info.uptime_seconds).is_some() || show_source;
        let (os_label, arch_label) = info
            .map(format_compact_system_parts)
            .unwrap_or((None, None));
        let pill_radius = if modern {
            tokens.radii.modern_capsule(18.0)
        } else {
            tokens.radii.sm
        };
        header
            .when(os_label.is_some() || arch_label.is_some(), |header| {
                header.child(
                    div()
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
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .child(Self::render_monitor_text_with_role(
                                        render,
                                        HostToolsTextRole::PlainDocument,
                                        "host-monitor-system",
                                        selected_id,
                                        os,
                                        theme.text,
                                        cx,
                                    )),
                            )
                        })
                        .when_some(arch_label, |row, arch| {
                            row.child(
                                div()
                                    .flex_none()
                                    .px(px(6.0))
                                    .py(px(1.5))
                                    .rounded(px(pill_radius))
                                    .bg(crate::helpers::host_tools_icon_bg(&tokens))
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
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_size(px(tokens.metrics.ui_text_2xs))
                        .child(left)
                        .when_some(metrics.ssh_rtt_ms, |row, ms| {
                            let level = rtt_level(Some(ms));
                            let accent = match level {
                                MonitorValueLevel::Critical => theme.error,
                                MonitorValueLevel::Warning => theme.warning,
                                MonitorValueLevel::Normal => theme.success,
                                MonitorValueLevel::Muted => theme.text_muted,
                            };
                            row.child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .px(px(6.0))
                                    .py(px(1.5))
                                    .rounded(px(pill_radius))
                                    .bg(rgba(
                                        (accent << 8) | if theme.is_light() { 0x18 } else { 0x22 },
                                    ))
                                    .child(
                                        div()
                                            .flex_none()
                                            .size(px(5.0))
                                            .rounded_full()
                                            .bg(rgb(accent)),
                                    )
                                    .child(
                                        div()
                                            .font_family(render.mono_font_family.clone())
                                            .font_features(
                                                oxideterm_gpui_ui::tabular_nums_features(),
                                            )
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(accent))
                                            .child(format!("{ms} ms")),
                                    ),
                            )
                        }),
                )
            })
    }

    fn render_monitor_dashboard(
        &self,
        metrics: &ResourceMetrics,
        connection_id: &str,
        failure_key: Option<&str>,
        render: &MonitorRenderContext,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if resource_metrics_is_rtt_only(metrics) {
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

        let history: Arc<[ResourceTrendSample]> = self.monitor_trend_history(connection_id).into();
        let cpu_cores_expanded =
            has_sampled_cpu_cores(metrics) && self.monitor_cpu_cores_expanded(connection_id);
        let stacked_layout = render.sidebar_width <= COMPACT_MONITOR_STACKED_LAYOUT_MAX_WIDTH;
        let dual_hero = render.sidebar_width >= MONITOR_DUAL_HERO_MIN_WIDTH;

        let mut sections: Vec<AnyElement> = Vec::with_capacity(6);

        // 1. Focal vitals: CPU + Memory side by side with a hairline divider (stacking on ultra-narrow sidebars).
        let cpu_section = self.render_cpu_hero_card(
            metrics,
            connection_id,
            &history,
            cpu_cores_expanded,
            render,
            cx,
        );
        let mem_section = render_memory_hero_card(metrics, render);
        let divider = crate::helpers::host_tools_divider(&render.tokens);
        let hero_section = if dual_hero {
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_row()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .border_r_1()
                        .border_color(divider)
                        .child(cpu_section),
                )
                .child(div().flex_1().min_w_0().child(mem_section))
                .into_any_element()
        } else {
            div()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .child(cpu_section)
                .child(div().border_t_1().border_color(divider).child(mem_section))
                .into_any_element()
        };
        sections.push(hero_section);

        // 2. Expandable per-core breakdown directly below the vitals.
        if cpu_cores_expanded && !metrics.cpu_per_core.is_empty() {
            sections.push(render_cpu_cores_card(metrics, render).into_any_element());
        }

        // 3. Network throughput + live dual-series area chart + interfaces.
        if let Some(network_section) =
            render_network_card(metrics, &history, stacked_layout, render)
        {
            sections.push(network_section.into_any_element());
        }

        // 4. Storage capacity + live disk I/O + mounts.
        if let Some(storage_section) = render_storage_card(metrics, render) {
            sections.push(storage_section.into_any_element());
        }

        // 5. GPUs (when present).
        if let Some(gpu_section) = render_gpu_summary_card(metrics, render) {
            sections.push(gpu_section.into_any_element());
        }

        // 6. Top memory processes with subtle inline proportion bars.
        if let Some(process_section) = render_top_processes_card(metrics, render) {
            sections.push(process_section.into_any_element());
        }

        let mut stack = div().w_full().min_w_0().pb_2().flex().flex_col();
        for (index, section) in sections.into_iter().enumerate() {
            stack = stack.child(
                div()
                    .w_full()
                    .min_w_0()
                    .when(index > 0, |el| el.border_t_1().border_color(divider))
                    .child(section),
            );
        }

        let scroll_handle = self.monitor_scroll_handle();
        let body = div()
            .id("host-tools-monitor-metrics-scroll")
            .w_full()
            .min_w_0()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&scroll_handle)
            .vertical_scrollbar(&scroll_handle)
            .child(stack)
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
                .child(body)
                .into_any_element(),
            None => body,
        }
    }

    fn render_cpu_hero_card(
        &self,
        metrics: &ResourceMetrics,
        connection_id: &str,
        history: &[ResourceTrendSample],
        expanded: bool,
        render: &MonitorRenderContext,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tokens = &render.tokens;
        let ui = tokens.ui;
        let cpu_pct = normalized_percent(metrics.cpu_percent);
        let level = percent_level(cpu_pct);
        let core_count = metrics.cpu_cores.filter(|&count| count > 0).or_else(|| {
            (!metrics.cpu_per_core.is_empty()).then_some(metrics.cpu_per_core.len() as u32)
        });
        let expandable = has_sampled_cpu_cores(metrics);
        let value_text = cpu_pct.map_or_else(|| "—".to_string(), |v| format!("{v:.1}%"));
        let load_text = metrics.load_avg_1.map(|load1| {
            format!(
                "{load1:.2} · {:.2} · {:.2}",
                metrics.load_avg_5.unwrap_or_default(),
                metrics.load_avg_15.unwrap_or_default(),
            )
        });
        let show_sparkline = has_cpu_trend_series(history);

        let card = monitor_section()
            .h_full()
            .justify_between()
            .gap(px(5.0))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(card_section_label(
                        &render.i18n.t("profiler.panel.cpu"),
                        tokens,
                    ))
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(3.0))
                            .when_some(core_count, |row, count| {
                                row.child(
                                    div()
                                        .font_family(render.mono_font_family.clone())
                                        .font_features(oxideterm_gpui_ui::tabular_nums_features())
                                        .text_size(px(tokens.metrics.ui_text_2xs))
                                        .text_color(rgb(ui.text_muted))
                                        .child(format!("{count}C")),
                                )
                            })
                            .when(expandable, |row| {
                                row.child(render_lucide_icon(
                                    if expanded {
                                        "lucide/chevron-down.svg"
                                    } else {
                                        "lucide/chevron-right.svg"
                                    },
                                    11.0,
                                    rgb(ui.text_muted),
                                ))
                            }),
                    ),
            )
            .child(
                div()
                    .font_family(render.mono_font_family.clone())
                    .font_features(oxideterm_gpui_ui::tabular_nums_features())
                    .text_size(px(16.0))
                    .line_height(px(20.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(hero_value_color(level, &ui))
                    .child(value_text),
            )
            .child(if show_sparkline {
                render_cpu_hero_sparkline(history, level, tokens, 24.0)
            } else {
                div()
                    .h(px(24.0))
                    .flex()
                    .items_center()
                    .child(render_usage_bar(cpu_pct, level, tokens, 4.0))
            })
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .font_family(render.mono_font_family.clone())
                    .font_features(oxideterm_gpui_ui::tabular_nums_features())
                    .text_size(px(tokens.metrics.ui_text_2xs))
                    .text_color(rgb(ui.text_muted))
                    .child(load_text.unwrap_or_else(|| render.i18n.t("profiler.detail.load_avg"))),
            );

        if expandable {
            let connection_id = connection_id.to_string();
            let hover_bg = crate::helpers::host_tools_soft_hover_bg(tokens);
            card.id(host_tools_row_id(
                "host-monitor-cpu-row",
                &connection_id,
                "cpu",
            ))
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |host_tools, _event, _window, cx| {
                    host_tools.toggle_monitor_cpu_cores(connection_id.clone(), cx);
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
        } else {
            card.into_any_element()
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

fn normalized_percent(percent: Option<f64>) -> Option<f64> {
    percent
        .filter(|value| value.is_finite())
        .map(|value| value.clamp(0.0, 100.0))
}

fn format_percent_compact(percent: Option<f64>) -> String {
    percent.map_or_else(
        || "—".to_string(),
        |value| {
            if value > 0.0 && value < 1.0 {
                "<1%".to_string()
            } else {
                format!("{value:.0}%")
            }
        },
    )
}

/// Flush section padding shared across Host Monitor telemetry blocks so the
/// sidebar inherits wallpaper and frosted glass continuously like peer panels.
fn monitor_section() -> Div {
    div().w_full().min_w_0().px_3().py_2p5().flex().flex_col()
}

fn card_section_label(label: &str, tokens: &ThemeTokens) -> Div {
    div()
        .min_w_0()
        .truncate()
        .text_size(px(tokens.metrics.ui_text_2xs))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(rgb(tokens.ui.text_muted))
        .child(label.to_owned())
}

fn render_memory_hero_card(metrics: &ResourceMetrics, render: &MonitorRenderContext) -> Div {
    let tokens = &render.tokens;
    let ui = tokens.ui;
    let mem_pct = normalized_percent(metrics.memory_percent).or_else(|| {
        metrics
            .memory_used
            .zip(metrics.memory_total)
            .filter(|&(_, total)| total > 0)
            .and_then(|(used, total)| capacity_percent(used, total))
    });
    let level = percent_level(mem_pct);
    let capacity_label = metrics
        .memory_used
        .zip(metrics.memory_total)
        .filter(|&(_, total)| total > 0)
        .map(|(used, total)| format_compact_capacity(used, total))
        .unwrap_or_else(|| "—".to_string());
    let cached_pct = metrics
        .memory_total
        .filter(|&total| total > 0)
        .and_then(|total| {
            let reclaimable = metrics
                .memory_buffers
                .unwrap_or_default()
                .saturating_add(metrics.memory_cached.unwrap_or_default());
            (reclaimable > 0).then(|| (reclaimable as f64 / total as f64) * 100.0)
        });
    let swap_badge = metrics
        .swap_used
        .zip(metrics.swap_total)
        .filter(|&(_, total)| total > 0)
        .map(|(used, total)| {
            let pct =
                normalized_percent(metrics.swap_percent).or_else(|| capacity_percent(used, total));
            let swap_level = percent_level(pct);
            (
                format!(
                    "{} {}",
                    render.i18n.t("profiler.panel.swap"),
                    format_percent_compact(pct)
                ),
                swap_level,
            )
        });

    monitor_section()
        .h_full()
        .justify_between()
        .gap(px(5.0))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .justify_between()
                .gap_1()
                .child(card_section_label(
                    &render.i18n.t("profiler.panel.memory"),
                    tokens,
                ))
                .when_some(swap_badge, |row, (label, swap_level)| {
                    row.child(
                        div()
                            .flex_none()
                            .font_family(render.mono_font_family.clone())
                            .font_features(oxideterm_gpui_ui::tabular_nums_features())
                            .text_size(px(tokens.metrics.ui_text_2xs))
                            .text_color(usage_value_color(swap_level, &ui))
                            .child(label),
                    )
                }),
        )
        .child(
            div()
                .font_family(render.mono_font_family.clone())
                .font_features(oxideterm_gpui_ui::tabular_nums_features())
                .text_size(px(16.0))
                .line_height(px(20.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(hero_value_color(level, &ui))
                .child(format_percent_compact(mem_pct)),
        )
        .child(
            div()
                .w_full()
                .h(px(24.0))
                .flex()
                .flex_col()
                .justify_center()
                .gap(px(4.0))
                .child(render_stacked_memory_bar(
                    mem_pct, cached_pct, level, tokens, 5.0,
                ))
                .when_some(
                    metrics
                        .swap_used
                        .zip(metrics.swap_total)
                        .filter(|&(used, total)| total > 0 && used > 0),
                    |bars, (used, total)| {
                        let swap_pct = normalized_percent(metrics.swap_percent)
                            .or_else(|| capacity_percent(used, total));
                        bars.child(render_usage_bar(
                            swap_pct,
                            percent_level(swap_pct),
                            tokens,
                            2.5,
                        ))
                    },
                ),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .truncate()
                .font_family(render.mono_font_family.clone())
                .font_features(oxideterm_gpui_ui::tabular_nums_features())
                .text_size(px(tokens.metrics.ui_text_2xs))
                .text_color(rgb(ui.text_muted))
                .child(capacity_label),
        )
}

fn render_cpu_cores_card(metrics: &ResourceMetrics, render: &MonitorRenderContext) -> Div {
    let tokens = &render.tokens;
    let columns = if render.sidebar_width >= MONITOR_FOUR_COL_CORES_MIN_WIDTH {
        4
    } else {
        2
    };
    let cells: Vec<MonitorCpuCoreCell> = metrics
        .cpu_per_core
        .iter()
        .map(|core| {
            let percent = normalized_percent(core.percent);
            MonitorCpuCoreCell {
                index: core.index,
                percent,
                level: percent_level(percent),
            }
        })
        .collect();
    let mut grid = div().w_full().flex().flex_col().gap(px(4.0));
    for chunk in cells.chunks(columns) {
        let mut row = div().w_full().flex().items_center().gap(px(12.0));
        for core in chunk {
            row = row.child(render_cpu_core_cell(core, tokens, &render.mono_font_family));
        }
        for _ in chunk.len()..columns {
            row = row.child(div().flex_1().min_w_0());
        }
        grid = grid.child(row);
    }
    monitor_section()
        .gap(px(6.0))
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .child(card_section_label(
                    &render.i18n.t("profiler.detail.cpu_cores"),
                    tokens,
                ))
                .child(
                    div()
                        .font_family(render.mono_font_family.clone())
                        .font_features(oxideterm_gpui_ui::tabular_nums_features())
                        .text_size(px(tokens.metrics.ui_text_2xs))
                        .text_color(rgb(tokens.ui.text_muted))
                        .child(format!("{}", cells.len())),
                ),
        )
        .child(grid)
}

fn render_network_card(
    metrics: &ResourceMetrics,
    history: &[ResourceTrendSample],
    stacked_layout: bool,
    render: &MonitorRenderContext,
) -> Option<Div> {
    let has_rates =
        metrics.net_rx_bytes_per_sec.is_some() || metrics.net_tx_bytes_per_sec.is_some();
    if !has_rates && metrics.net_interfaces.is_empty() {
        return None;
    }
    let tokens = &render.tokens;
    let ui = tokens.ui;
    let rx = metrics.net_rx_bytes_per_sec.unwrap_or_default();
    let tx = metrics.net_tx_bytes_per_sec.unwrap_or_default();
    let show_chart = has_network_trend_series(history);
    let rates = render_dual_bandwidth(
        has_rates.then(|| format_rate(rx)),
        has_rates.then(|| format_rate(tx)),
        rx > 0,
        tx > 0,
        tokens,
        &render.mono_font_family,
    )
    .text_size(px(tokens.metrics.ui_text_xs));

    let mut card = monitor_section().gap(px(7.0)).child(
        div()
            .w_full()
            .min_w_0()
            .flex()
            .when(stacked_layout, |row| row.flex_col().items_start().gap_1())
            .when(!stacked_layout, |row| {
                row.items_center().justify_between().gap_2()
            })
            .child(card_section_label(
                &render.i18n.t("profiler.panel.network"),
                tokens,
            ))
            .child(rates),
    );

    if show_chart {
        card = card.child(render_network_area_chart(
            history,
            tokens,
            &render.mono_font_family,
        ));
    }

    if !metrics.net_interfaces.is_empty() {
        let mut list = div()
            .w_full()
            .min_w_0()
            .pt(px(2.0))
            .flex()
            .flex_col()
            .gap(px(4.0));
        for iface in metrics.net_interfaces.iter().take(MONITOR_MAX_INTERFACES) {
            let rx_rate = iface.rx_bytes_per_sec.unwrap_or_default();
            let tx_rate = iface.tx_bytes_per_sec.unwrap_or_default();
            let iface_rates = render_dual_bandwidth(
                Some(
                    iface
                        .rx_bytes_per_sec
                        .map(format_rate)
                        .unwrap_or_else(|| "—".to_string()),
                ),
                Some(
                    iface
                        .tx_bytes_per_sec
                        .map(format_rate)
                        .unwrap_or_else(|| "—".to_string()),
                ),
                rx_rate > 0,
                tx_rate > 0,
                tokens,
                &render.mono_font_family,
            )
            .text_size(px(tokens.metrics.ui_text_2xs));
            list = list.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .when(stacked_layout, |row| {
                        row.flex_col().items_start().gap(px(2.0))
                    })
                    .when(!stacked_layout, |row| {
                        row.items_center().justify_between().gap_2()
                    })
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .font_family(render.mono_font_family.clone())
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(rgb(ui.text_secondary))
                            .child(iface.name.clone()),
                    )
                    .child(iface_rates),
            );
        }
        card = card.child(list);
    }

    Some(card)
}

fn render_dual_bandwidth(
    rx: Option<String>,
    tx: Option<String>,
    rx_active: bool,
    tx_active: bool,
    tokens: &ThemeTokens,
    mono_font_family: &SharedString,
) -> Div {
    let ui = tokens.ui;
    let mut values = div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.0))
        .font_family(mono_font_family.clone())
        .font_features(oxideterm_gpui_ui::tabular_nums_features());
    if let Some(rx) = rx.as_ref() {
        values = values.child(
            div()
                .flex()
                .items_center()
                .gap(px(2.0))
                .child(
                    div()
                        .text_color(rgb(if rx_active { ui.accent } else { ui.text_muted }))
                        .child("↓"),
                )
                .child(
                    div()
                        .text_color(rgb(if rx_active { ui.text } else { ui.text_muted }))
                        .child(rx.clone()),
                ),
        );
    }
    if let Some(tx) = tx.as_ref() {
        values = values.child(
            div()
                .flex()
                .items_center()
                .gap(px(2.0))
                .child(
                    div()
                        .text_color(rgb(if tx_active { ui.info } else { ui.text_muted }))
                        .child("↑"),
                )
                .child(
                    div()
                        .text_color(rgb(if tx_active { ui.text } else { ui.text_muted }))
                        .child(tx.clone()),
                ),
        );
    }
    values.when(rx.is_none() && tx.is_none(), |v| {
        v.text_color(rgb(ui.text_muted)).child("—")
    })
}

fn render_storage_card(metrics: &ResourceMetrics, render: &MonitorRenderContext) -> Option<Div> {
    let tokens = &render.tokens;
    let ui = tokens.ui;
    let disk_io = (metrics.disk_read_bytes_per_sec.is_some()
        || metrics.disk_write_bytes_per_sec.is_some())
    .then(|| {
        let read = metrics.disk_read_bytes_per_sec.unwrap_or_default();
        let write = metrics.disk_write_bytes_per_sec.unwrap_or_default();
        (
            format!("R {} · W {}", format_rate(read), format_rate(write)),
            read > 0 || write > 0,
        )
    });
    let disk_capacity = metrics
        .disk_used
        .zip(metrics.disk_total)
        .filter(|&(_, total)| total > 0);
    if metrics.disks.is_empty() && disk_capacity.is_none() && disk_io.is_none() {
        return None;
    }

    let heading_key = if metrics.disks.is_empty() {
        "profiler.panel.disk"
    } else {
        "profiler.panel.mounts"
    };
    let mut card = monitor_section().gap(px(7.0)).child(
        div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(card_section_label(&render.i18n.t(heading_key), tokens))
            .when_some(disk_io, |row, (io_label, active)| {
                row.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(render.mono_font_family.clone())
                        .font_features(oxideterm_gpui_ui::tabular_nums_features())
                        .text_size(px(tokens.metrics.ui_text_2xs))
                        .text_color(rgb(if active {
                            ui.text_secondary
                        } else {
                            ui.text_muted
                        }))
                        .child(io_label),
                )
            }),
    );

    if metrics.disks.is_empty() {
        if let Some((used, total)) = disk_capacity {
            let pct =
                normalized_percent(metrics.disk_percent).or_else(|| capacity_percent(used, total));
            card = card.child(render_capacity_meter_row(
                render.i18n.t("profiler.panel.disk"),
                false,
                Some(format_compact_capacity(used, total)),
                pct,
                tokens,
                &render.mono_font_family,
            ));
        }
    } else {
        let mut rows = div().w_full().min_w_0().flex().flex_col().gap(px(8.0));
        for disk in metrics.disks.iter().take(MONITOR_MAX_MOUNTS) {
            let pct = normalized_percent(disk.percent).or_else(|| {
                (disk.total > 0)
                    .then(|| capacity_percent(disk.used, disk.total))
                    .flatten()
            });
            let detail = (disk.total > 0).then(|| format_compact_capacity(disk.used, disk.total));
            rows = rows.child(render_capacity_meter_row(
                disk.mount_point.clone(),
                true,
                detail,
                pct,
                tokens,
                &render.mono_font_family,
            ));
        }
        card = card.child(rows);
    }

    Some(card)
}

fn render_gpu_summary_card(
    metrics: &ResourceMetrics,
    render: &MonitorRenderContext,
) -> Option<Div> {
    if metrics.gpus.is_empty() {
        return None;
    }
    let tokens = &render.tokens;
    let mut rows = div().w_full().min_w_0().flex().flex_col().gap(px(8.0));
    for gpu in metrics.gpus.iter().take(MONITOR_MAX_GPUS) {
        let capacity = gpu
            .memory_used
            .zip(gpu.memory_total)
            .filter(|&(_, total)| total > 0);
        let detail = capacity.map(|(used, total)| format_compact_capacity(used, total));
        let pct = normalized_percent(gpu.utilization_percent)
            .or_else(|| normalized_percent(gpu.memory_percent))
            .or_else(|| capacity.and_then(|(used, total)| capacity_percent(used, total)));
        let label = if gpu.name.trim().is_empty() {
            gpu_label(gpu)
        } else {
            format!("GPU {} · {}", gpu.index, gpu.name.trim())
        };
        rows = rows.child(render_capacity_meter_row(
            label,
            false,
            detail,
            pct,
            tokens,
            &render.mono_font_family,
        ));
    }
    Some(
        monitor_section()
            .gap(px(7.0))
            .child(card_section_label(
                &render.i18n.t("profiler.panel.gpus"),
                tokens,
            ))
            .child(rows),
    )
}

fn render_capacity_meter_row(
    label: String,
    mono_label: bool,
    detail: Option<String>,
    percent: Option<f64>,
    tokens: &ThemeTokens,
    mono_font_family: &SharedString,
) -> Div {
    let ui = tokens.ui;
    let level = percent_level(percent);
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_baseline()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .text_color(rgb(ui.text))
                        .when(mono_label, |el| el.font_family(mono_font_family.clone()))
                        .child(label),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_baseline()
                        .gap(px(6.0))
                        .font_family(mono_font_family.clone())
                        .font_features(oxideterm_gpui_ui::tabular_nums_features())
                        .when_some(detail, |row, detail| {
                            row.child(
                                div()
                                    .text_size(px(tokens.metrics.ui_text_2xs))
                                    .text_color(rgb(ui.text_muted))
                                    .child(detail),
                            )
                        })
                        .child(
                            div()
                                .min_w(px(30.0))
                                .text_align(gpui::TextAlign::Right)
                                .text_size(px(tokens.metrics.ui_text_xs))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(usage_value_color(level, &ui))
                                .child(format_percent_compact(percent)),
                        ),
                ),
        )
        .child(render_usage_bar(percent, level, tokens, 4.0))
}

fn render_top_processes_card(
    metrics: &ResourceMetrics,
    render: &MonitorRenderContext,
) -> Option<Div> {
    if metrics.top_processes.is_empty() {
        return None;
    }
    let tokens = &render.tokens;
    let ui = tokens.ui;
    let top: Vec<_> = metrics
        .top_processes
        .iter()
        .take(MONITOR_MAX_TOP_PROCESSES)
        .collect();
    let max_mem = top
        .iter()
        .map(|proc| proc.memory_percent)
        .fold(0.0_f64, f64::max)
        .max(1.0);
    let row_radius = if tokens.is_modern_shell() {
        tokens.radii.modern_row().min(6.0)
    } else {
        tokens.radii.sm
    };

    let mut list = div().w_full().min_w_0().flex().flex_col().gap(px(3.0));
    for proc in top {
        let level = percent_level(Some(proc.memory_percent));
        let bar_fraction = (proc.memory_percent / max_mem).clamp(0.06, 1.0) as f32;
        let bar_tint = {
            let base = match level {
                MonitorValueLevel::Critical => ui.error,
                MonitorValueLevel::Warning => ui.warning,
                _ => ui.accent,
            };
            rgba((base << 8) | if ui.is_light() { 0x14 } else { 0x1c })
        };
        list = list.child(
            div()
                .relative()
                .w_full()
                .min_w_0()
                .h(px(24.0))
                .rounded(px(row_radius))
                .overflow_hidden()
                .clip_rounded()
                .child(
                    // Subtle right-anchored proportion bar makes relative memory share scannable.
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .w(relative(bar_fraction))
                        .bg(bar_tint),
                )
                .child(
                    div()
                        .relative()
                        .size_full()
                        .px(px(6.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(ui.text))
                                .child(proc.command.clone()),
                        )
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .font_family(render.mono_font_family.clone())
                                .font_features(oxideterm_gpui_ui::tabular_nums_features())
                                .child(
                                    div()
                                        .text_size(px(tokens.metrics.ui_text_2xs))
                                        .text_color(rgb(ui.text_muted))
                                        .child(format!("#{}", proc.pid)),
                                )
                                .child(
                                    div()
                                        .min_w(px(38.0))
                                        .text_align(gpui::TextAlign::Right)
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(usage_value_color(level, &ui))
                                        .child(format!("{:.1}%", proc.memory_percent)),
                                ),
                        ),
                ),
        );
    }

    Some(
        monitor_section()
            .gap(px(6.0))
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(card_section_label(
                        &render.i18n.t("profiler.panel.top_processes"),
                        tokens,
                    ))
                    .child(
                        div()
                            .text_size(px(tokens.metrics.ui_text_2xs))
                            .text_color(rgb(ui.text_muted))
                            .child(render.i18n.t("profiler.panel.memory")),
                    ),
            )
            .child(list),
    )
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

fn monitor_source_label(i18n: &I18n, source: MetricsSource) -> String {
    format!(
        "{}: {}",
        i18n.t("profiler.panel.source"),
        i18n.t(metrics_source_label_key(source))
    )
}
