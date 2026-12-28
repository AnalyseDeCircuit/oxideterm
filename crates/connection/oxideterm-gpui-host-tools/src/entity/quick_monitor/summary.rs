use super::*;
use crate::health::monitor::usage_value_color;
use oxideterm_connection_monitor::{
    SamplingTarget, format_compact_capacity, format_rate, resource_metrics_is_rtt_only,
};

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
        // Wrap whole readings below the clipped first line before displacing the toggle.
        let mut row = div()
            .id("terminal-quick-monitor-summary")
            .flex()
            .flex_wrap()
            .flex_initial()
            .min_w_0()
            .h(px(24.))
            .px(px(6.))
            .rounded(px(tokens.radii.sm))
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
            row = row.child(item().text_color(rgb(ui.text_muted)).child(if failed {
                "—"
            } else {
                "…"
            }));
            details.push(i18n.t(reason));
        }
        let title = details.join("\n");
        row.aria_label(title.clone())
            .role(gpui::Role::Button)
            .tooltip(move |_, cx| tooltip_view(tokens, title.clone(), None, cx))
            .into_any_element()
    }
}
