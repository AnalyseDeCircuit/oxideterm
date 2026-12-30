use super::*;
use crate::health::monitor::usage_value_color;
use oxideterm_connection_monitor::{
    SamplingTarget, format_compact_capacity, format_rate, resource_metrics_is_rtt_only,
};
use oxideterm_gpui_ui::{StatusTone, status_pill_colors};

fn ssh_latency_display(
    sample: oxideterm_ssh::SshLatencySnapshot,
    i18n: &I18n,
) -> (String, StatusTone, String) {
    use oxideterm_ssh::SshLatencySnapshot::*;
    let (label, tone, key) = match sample {
        Measured {
            millis,
            measured_at,
        } => {
            let tone = match millis {
                0..100 => StatusTone::Success,
                100..300 => StatusTone::Warning,
                _ => StatusTone::Error,
            };
            let label = match millis {
                0..1000 => format!("{millis} ms"),
                1000..1_000_000 => format!("{}.{:01} s", millis / 1000, millis % 1000 / 100),
                _ => "≥1000 s".into(),
            };
            let detail = i18n
                .t("terminal.ssh_latency.measured")
                .replace("{{millis}}", &millis.to_string())
                .replace("{{seconds}}", &measured_at.elapsed().as_secs().to_string());
            return (label, tone, detail);
        }
        Timeout => (
            format!(">{} s", oxideterm_ssh::SSH_LATENCY_TIMEOUT.as_secs()),
            StatusTone::Error,
            "terminal.ssh_latency.timeout",
        ),
        Pending => (
            "…".into(),
            StatusTone::Neutral,
            "terminal.ssh_latency.pending",
        ),
        Unavailable => (
            "—".into(),
            StatusTone::Neutral,
            "terminal.ssh_latency.unavailable",
        ),
        Unsupported => (
            "—".into(),
            StatusTone::Neutral,
            "terminal.ssh_latency.unsupported",
        ),
        Stale => (
            "—".into(),
            StatusTone::Neutral,
            "terminal.ssh_latency.stale",
        ),
    };
    let detail = i18n.t(key).replace(
        "{{seconds}}",
        &oxideterm_ssh::SSH_LATENCY_TIMEOUT.as_secs().to_string(),
    );
    (label, tone, detail)
}

impl QuickMonitor {
    pub(super) fn summary(
        &self,
        sample: Option<&ResourceMetrics>,
        state: ProfilerState,
        cx: &Context<Self>,
    ) -> AnyElement {
        let tokens = self.frame.tokens;
        let i18n = &self.frame.i18n;
        let ui = tokens.ui;
        let host = self.frame.host.read(cx);
        let status = host
            .profiler_registry
            .sampling_status(&self.frame.connection_id, SamplingTarget::Monitor);
        let retry = status.stopped && state != ProfilerState::Stopped;
        let glyph = |icon: LucideIcon| {
            svg()
                .path(icon.path())
                .size(px(13.))
                .text_color(rgb(ui.text_muted))
        };
        let item = || {
            div()
                .h(px(24.))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(4.))
        };
        let modern = tokens.is_modern_shell();
        let hover_bg = if modern {
            oxideterm_gpui_ui::control_soft_hover_color(&tokens)
        } else {
            rgb(ui.bg_hover)
        };
        // Keep readings on a single intrinsic-width row so InlinePresence can
        // measure and slide the summary smoothly without mid-flight wrap reflow;
        // the outer slot in QuickMonitor still clips cleanly on narrow windows.
        let mut row = div()
            .id("terminal-quick-monitor-summary")
            .flex()
            .flex_none()
            .items_center()
            .h(px(24.))
            .px(px(if modern { 8. } else { 6. }))
            .rounded(px(if modern {
                tokens.radii.modern_capsule(24.)
            } else {
                tokens.radii.sm
            }))
            .overflow_hidden()
            .justify_end()
            .gap(px(10.))
            .whitespace_nowrap()
            .font_family(self.frame.mono_font.clone())
            .text_size(px(11.))
            .text_color(rgb(ui.text))
            .hover(move |style| style.bg(hover_bg))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    if retry {
                        let host = this.frame.host.read(cx);
                        if host.channel_ready(&this.frame.connection_id)
                            && host
                                .profiler_registry
                                .request_reprobe(&this.frame.connection_id, SamplingTarget::Monitor)
                        {
                            cx.notify();
                        }
                    } else {
                        this.dispatch(QuickMonitorAction::Open, window, cx);
                    }
                    cx.stop_propagation();
                }),
            );
        let mut details = Vec::new();
        if let Some(latency) = self.frame.latency {
            let (label, tone, detail) = ssh_latency_display(latency, i18n);
            if self.frame.target_label.is_empty() {
                details.push(detail);
            } else {
                details.push(format!("{} · {detail}", self.frame.target_label));
            }
            row = row.child(
                item()
                    .text_color(status_pill_colors(&tokens, tone, false).text)
                    .child(glyph(LucideIcon::Wifi))
                    .child(label),
            );
        }
        if retry {
            row = row.child(item().child(glyph(LucideIcon::RefreshCcw)));
            details.push(i18n.t(if status.in_flight {
                "sidebar.host_tools_polling.refreshing"
            } else {
                "sidebar.host_tools_polling.retry"
            }));
        } else if let Some(metrics) =
            sample.filter(|m| state == ProfilerState::Running && !resource_metrics_is_rtt_only(m))
        {
            for (icon, key, percent, capacity) in [
                (
                    LucideIcon::Cpu,
                    "profiler.panel.cpu",
                    metrics.cpu_percent,
                    None,
                ),
                (
                    LucideIcon::MemoryStick,
                    "profiler.panel.memory",
                    metrics.memory_percent,
                    metrics.memory_used.zip(metrics.memory_total),
                ),
                (
                    LucideIcon::HardDrive,
                    "profiler.panel.disk",
                    metrics.disk_percent,
                    metrics.disk_used.zip(metrics.disk_total),
                ),
            ] {
                let value = percent.map_or_else(|| "—".to_owned(), |p| format!("{p:.0}%"));
                let detail = capacity.map_or_else(
                    || value.clone(),
                    |(used, total)| format_compact_capacity(used, total),
                );
                details.push(format!("{}  {detail}", i18n.t(key)));
                row = row.child(
                    item()
                        .text_color(usage_value_color(percent_level(percent), &ui))
                        .child(glyph(icon))
                        .child(value),
                );
            }
            let rate = |value: Option<u64>| value.map(format_rate).unwrap_or_else(|| "—".into());
            let rx = rate(metrics.net_rx_bytes_per_sec);
            let tx = rate(metrics.net_tx_bytes_per_sec);
            details.push(format!(
                "{}  ↓ {rx}  ↑ {tx}",
                i18n.t("profiler.panel.network")
            ));
            row = row.child(
                item()
                    .child(glyph(LucideIcon::ArrowDown))
                    .child(rx)
                    .child(glyph(LucideIcon::ArrowUp))
                    .child(tx),
            );
        } else {
            let (reason, failed) = match state {
                ProfilerState::Stopped => self.probe_status(host),
                ProfilerState::Running if sample.is_none() => {
                    ("sidebar.host_tools_polling.refreshing", false)
                }
                _ => ("profiler.panel.sampling_failed", true),
            };
            if self.frame.latency.is_none() {
                row = row.child(item().text_color(rgb(ui.text_muted)).child(if failed {
                    "—"
                } else {
                    "…"
                }));
            }
            details.push(i18n.t(reason));
        }
        let title = details.join("\n");
        row.aria_label(title.clone())
            .role(gpui::Role::Button)
            .tooltip(move |_, cx| tooltip_view(tokens, title.clone(), None, cx))
            .into_any_element()
    }
}
