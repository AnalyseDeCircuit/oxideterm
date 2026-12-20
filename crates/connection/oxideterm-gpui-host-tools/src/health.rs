use super::*;

use gpui::Div;
use oxideterm_gpui_ui::select::{
    select_event_boundary, select_option_action, select_option_element_highlighted,
};
use oxideterm_gpui_ui::text_input::{TextInputView, text_input_anchor_probe};

const HOST_TOOLS_CONNECTION_ROW_HEIGHT: f32 = 32.0;
const HOST_TOOLS_SELECTOR_MENU_BORDER_Y: f32 = 2.0;
const HOST_TOOLS_SELECTOR_VISIBLE_OPTIONS: usize = 6;
const HOST_TOOLS_SELECTOR_GAP: f32 = 8.0;

#[derive(Clone, Copy)]
enum RowActions {
    Inspect,
    Manage { terminal_available: bool },
}

impl RowActions {
    fn terminal_access(self) -> Option<bool> {
        match self {
            Self::Inspect => None,
            Self::Manage { terminal_available } => Some(terminal_available),
        }
    }
}

impl ContextSidebarTool {
    pub fn icon(self) -> oxideterm_gpui_ui::icons::LucideIcon {
        use oxideterm_gpui_ui::icons::LucideIcon;
        match self {
            ContextSidebarTool::Monitor => LucideIcon::Activity,
            ContextSidebarTool::Gpu => LucideIcon::Gpu,
            ContextSidebarTool::Processes => LucideIcon::ListTree,
            ContextSidebarTool::Services => LucideIcon::ServerCog,
            ContextSidebarTool::Logs => LucideIcon::FileText,
            ContextSidebarTool::Tmux => LucideIcon::SplitSquareHorizontal,
            ContextSidebarTool::Container => LucideIcon::Container,
            ContextSidebarTool::Ports => LucideIcon::Network,
            ContextSidebarTool::Schedules => LucideIcon::CalendarClock,
            ContextSidebarTool::Filesystems => LucideIcon::HardDrive,
            ContextSidebarTool::Packages => LucideIcon::Package,
            ContextSidebarTool::Redis => LucideIcon::Database,
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Monitor => "sidebar.panels.host_monitor",
            Self::Gpu => "sidebar.panels.gpu",
            Self::Processes => "sidebar.panels.processes",
            Self::Services => "sidebar.panels.services",
            Self::Logs => "sidebar.panels.logs",
            Self::Tmux => "sidebar.panels.tmux",
            Self::Container => "sidebar.panels.container",
            Self::Ports => "sidebar.panels.ports",
            Self::Schedules => "sidebar.panels.schedules",
            Self::Filesystems => "sidebar.panels.filesystems",
            Self::Packages => "sidebar.panels.packages",
            Self::Redis => "sidebar.panels.redis",
        }
    }
}

impl ContextSidebarTool {
    pub fn sampling_interval_presets(self) -> Option<&'static [u64]> {
        match self {
            Self::Monitor | Self::Processes => {
                Some(&oxideterm_settings::MONITOR_SAMPLING_INTERVAL_PRESETS)
            }
            Self::Gpu => Some(&oxideterm_settings::GPU_SAMPLING_INTERVAL_PRESETS),
            Self::Container => Some(&oxideterm_settings::CONTAINER_SAMPLING_INTERVAL_PRESETS),
            Self::Services | Self::Logs | Self::Ports | Self::Filesystems => {
                Some(&oxideterm_settings::SNAPSHOT_SAMPLING_INTERVAL_PRESETS)
            }
            Self::Tmux | Self::Schedules | Self::Packages | Self::Redis => None,
        }
    }

    pub fn sampling_interval_secs(
        self,
        settings: &oxideterm_settings::HostToolsSettings,
    ) -> Option<u64> {
        Some(match self {
            Self::Monitor => settings.monitor_sampling_interval_secs,
            Self::Processes => settings.processes_sampling_interval_secs,
            Self::Gpu => settings.gpu_sampling_interval_secs,
            Self::Container => settings.container_sampling_interval_secs,
            Self::Services => settings.services_sampling_interval_secs,
            Self::Logs => settings.logs_sampling_interval_secs,
            Self::Ports => settings.ports_sampling_interval_secs,
            Self::Filesystems => settings.filesystems_sampling_interval_secs,
            Self::Tmux | Self::Schedules | Self::Packages | Self::Redis => return None,
        })
    }

    pub fn set_sampling_interval_secs(
        self,
        settings: &mut oxideterm_settings::HostToolsSettings,
        secs: u64,
    ) {
        use oxideterm_settings::{
            clamp_container_sampling_interval_secs, clamp_gpu_sampling_interval_secs,
            clamp_monitor_sampling_interval_secs, clamp_snapshot_sampling_interval_secs,
        };
        match self {
            Self::Monitor => {
                settings.monitor_sampling_interval_secs =
                    clamp_monitor_sampling_interval_secs(secs);
            }
            Self::Processes => {
                settings.processes_sampling_interval_secs =
                    clamp_monitor_sampling_interval_secs(secs);
            }
            Self::Gpu => {
                settings.gpu_sampling_interval_secs = clamp_gpu_sampling_interval_secs(secs);
            }
            Self::Container => {
                settings.container_sampling_interval_secs =
                    clamp_container_sampling_interval_secs(secs);
            }
            Self::Services => {
                settings.services_sampling_interval_secs =
                    clamp_snapshot_sampling_interval_secs(secs);
            }
            Self::Logs => {
                settings.logs_sampling_interval_secs = clamp_snapshot_sampling_interval_secs(secs);
            }
            Self::Ports => {
                settings.ports_sampling_interval_secs = clamp_snapshot_sampling_interval_secs(secs);
            }
            Self::Filesystems => {
                settings.filesystems_sampling_interval_secs =
                    clamp_snapshot_sampling_interval_secs(secs);
            }
            Self::Tmux | Self::Schedules | Self::Packages | Self::Redis => {}
        }
    }

    pub fn supports_optional_snapshot_polling(self) -> bool {
        matches!(
            self,
            Self::Services | Self::Logs | Self::Ports | Self::Filesystems
        )
    }

    pub fn monitoring_enabled(self, settings: &oxideterm_settings::HostToolsSettings) -> bool {
        match self {
            Self::Monitor => settings.monitor_enabled,
            Self::Gpu => settings.gpu_enabled,
            Self::Processes => settings.processes_enabled,
            Self::Services => settings.services_enabled,
            Self::Logs => settings.logs_enabled,
            Self::Tmux => settings.tmux_enabled,
            Self::Container => settings.docker_enabled,
            Self::Ports => settings.ports_enabled,
            Self::Schedules => settings.schedules_enabled,
            Self::Filesystems => settings.filesystems_enabled,
            Self::Packages => settings.packages_enabled,
            Self::Redis => settings.redis_enabled,
        }
    }

    pub fn set_monitoring_enabled(
        self,
        settings: &mut oxideterm_settings::HostToolsSettings,
        enabled: bool,
    ) {
        // Keep persistence mapping next to the read mapping so new Host Tools cannot drift.
        match self {
            Self::Monitor => settings.monitor_enabled = enabled,
            Self::Gpu => settings.gpu_enabled = enabled,
            Self::Processes => settings.processes_enabled = enabled,
            Self::Services => settings.services_enabled = enabled,
            Self::Logs => settings.logs_enabled = enabled,
            Self::Tmux => settings.tmux_enabled = enabled,
            Self::Container => settings.docker_enabled = enabled,
            Self::Ports => settings.ports_enabled = enabled,
            Self::Schedules => settings.schedules_enabled = enabled,
            Self::Filesystems => settings.filesystems_enabled = enabled,
            Self::Packages => settings.packages_enabled = enabled,
            Self::Redis => settings.redis_enabled = enabled,
        }
    }
}

#[cfg(not(target_family = "wasm"))]
fn next_sampling_interval(presets: &[u64], current: u64) -> u64 {
    presets
        .iter()
        .copied()
        .find(|secs| *secs > current)
        .unwrap_or(presets[0])
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn sampling_controls_advance_and_wrap_on_their_own_presets() {
    use oxideterm_connection_monitor::{GPU_SAMPLING_INTERVALS, MONITOR_SAMPLING_INTERVALS};
    assert_eq!(next_sampling_interval(&MONITOR_SAMPLING_INTERVALS, 30), 60);
    assert_eq!(next_sampling_interval(&MONITOR_SAMPLING_INTERVALS, 60), 2);
    assert_eq!(next_sampling_interval(&GPU_SAMPLING_INTERVALS, 30), 1);
    assert_eq!(next_sampling_interval(&GPU_SAMPLING_INTERVALS, 2), 5);
}

#[cfg(not(target_family = "wasm"))]
fn render_sampling_interval_button(
    tokens: &ThemeTokens,
    tool: ContextSidebarTool,
    connection_id: &str,
    presets: &[u64],
    interval_secs: u64,
    label: String,
    tooltip: String,
    active_tint: bool,
) -> AnyElement {
    let next = next_sampling_interval(presets, interval_secs);
    let seconds = interval_secs.to_string();
    let tooltip = tooltip.replace("{{seconds}}", &seconds);
    let tooltip_tokens = *tokens;
    let theme = tokens.ui;
    let base_bg = if active_tint {
        rgba((theme.accent << 8) | 0x22)
    } else {
        rgb(theme.bg_hover).into()
    };
    let hover_bg = if active_tint {
        rgba((theme.accent << 8) | 0x33)
    } else {
        rgb(theme.bg_panel).into()
    };
    let base_text = if active_tint {
        rgb(theme.accent)
    } else {
        rgb(theme.text_muted)
    };
    div()
        .id(host_tools_row_id(
            "host-sampling-interval",
            connection_id,
            format!("{tool:?}-{seconds}"),
        ))
        .flex_none()
        .h(px(24.0))
        .px(px(6.0))
        .flex()
        .items_center()
        .rounded(px(tokens.radii.sm))
        .bg(base_bg)
        .text_size(px(tokens.metrics.ui_text_2xs))
        .text_color(base_text)
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg).text_color(rgb(theme.text)))
        .tooltip(move |_, cx| {
            oxideterm_gpui_ui::tooltip::tooltip_view(tooltip_tokens, tooltip.clone(), None, cx)
        })
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            window.dispatch_action(
                Box::new(HostToolsWindowRequest::new(
                    HostToolsWindowIntent::SetSamplingInterval { tool, secs: next },
                )),
                cx,
            );
            cx.stop_propagation();
        })
        .child(label.replace("{{seconds}}", &seconds))
        .into_any_element()
}

fn connection_tooltip(connection: &MonitorConnectionOption) -> Option<String> {
    let name = connection.label.as_deref()?.trim();
    monitor_connection_endpoint(connection).filter(|endpoint| !name.is_empty() && name != endpoint)
}

fn connection_secondary_host<'a>(
    connection: &'a MonitorConnectionOption,
    display_label: &str,
) -> Option<&'a str> {
    if connection.label.is_none() || connection.host.is_empty() {
        return None;
    }
    #[cfg(not(target_family = "wasm"))]
    if connection.connection_id == LOCAL_HOST_CONNECTION_ID {
        return None;
    }
    // Skip repeating the host when the display label already embeds it (either
    // as the saved title itself or via duplicate-name disambiguation).
    if display_label.contains(connection.host.as_str()) {
        return None;
    }
    Some(connection.host.as_str())
}

impl HostToolsEntity {
    pub(crate) fn render_tool_sampling_interval_pill(
        &self,
        tool: ContextSidebarTool,
        connection_id: &str,
        tokens: &ThemeTokens,
        i18n: &I18n,
    ) -> Option<AnyElement> {
        #[cfg(target_family = "wasm")]
        {
            let _ = (tool, connection_id, tokens, i18n);
            None
        }
        #[cfg(not(target_family = "wasm"))]
        {
            let presets = tool.sampling_interval_presets()?;
            let interval_secs = tool.sampling_interval_secs(&self.monitoring)?;
            let (label, tooltip, active_tint) = match tool {
                ContextSidebarTool::Monitor => (
                    i18n.t("sidebar.host_monitor.sampling.interval"),
                    i18n.t("sidebar.host_monitor.sampling.interval_tooltip"),
                    false,
                ),
                ContextSidebarTool::Processes => (
                    i18n.t("sidebar.host_processes.sampling_interval"),
                    i18n.t("sidebar.host_processes.sampling_interval_tooltip"),
                    false,
                ),
                ContextSidebarTool::Gpu => (
                    i18n.t("sidebar.host_gpu.sampling.interval"),
                    i18n.t("sidebar.host_gpu.sampling.interval_tooltip"),
                    false,
                ),
                ContextSidebarTool::Container => (
                    i18n.t("sidebar.host_container.sampling.interval"),
                    i18n.t("sidebar.host_container.sampling.interval_tooltip"),
                    false,
                ),
                ContextSidebarTool::Services
                | ContextSidebarTool::Logs
                | ContextSidebarTool::Ports
                | ContextSidebarTool::Filesystems => {
                    if interval_secs == 0 {
                        (
                            i18n.t("sidebar.host_tools_polling.manual"),
                            i18n.t("sidebar.host_tools_polling.manual_tooltip"),
                            false,
                        )
                    } else {
                        (
                            i18n.t("sidebar.host_tools_polling.interval"),
                            i18n.t("sidebar.host_tools_polling.interval_tooltip"),
                            true,
                        )
                    }
                }
                _ => return None,
            };
            Some(render_sampling_interval_button(
                tokens,
                tool,
                connection_id,
                presets,
                interval_secs,
                label,
                tooltip,
                active_tint,
            ))
        }
    }

    pub fn render_connection_switcher(
        &self,
        connections: &[MonitorConnectionOption],
        selected_id: &str,
        is_running: bool,
        tokens: &ThemeTokens,
        mono_font_family: SharedString,
        selectable_text: &HostToolsText,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(connection) = connections
            .iter()
            .find(|connection| connection.connection_id == selected_id)
            .or_else(|| connections.first())
        else {
            return div().into_any_element();
        };

        let theme = tokens.ui;
        let selected_index = monitor_connection_selected_index(connections, selected_id);
        let can_switch = monitor_connection_can_switch(connections);
        let selector_focus_origin = self.selector_focus_origin();
        let focus_visible =
            browser_focus_visible(selector_focus_origin.is_some(), selector_focus_origin);
        // Size the menu from the live option-row metric so whole rows fit
        // without clipping when the list stays within the visible cap.
        let option_height = tokens.metrics.ui_control_height;
        let menu_padding = tokens.metrics.ui_menu_padding;
        let menu_padding_y = menu_padding * 2.0;
        let popup_viewport_max_height =
            menu_padding_y + (HOST_TOOLS_SELECTOR_VISIBLE_OPTIONS as f32 * option_height);
        // The selector owns its pointer state and connection transition. The
        // selectable text snapshot is a transient workspace text service and
        // is never retained by HostToolsEntity.
        let selector_bottom_margin = if can_switch && self.selector_open() {
            let visible_options = connections
                .len()
                .clamp(1, HOST_TOOLS_SELECTOR_VISIBLE_OPTIONS)
                as f32;
            menu_padding_y
                + HOST_TOOLS_SELECTOR_MENU_BORDER_Y
                + (visible_options * option_height)
                + (HOST_TOOLS_SELECTOR_GAP * 2.0)
        } else {
            0.0
        };
        let tooltip_tokens = *tokens;
        let mut trigger = div()
            .id(host_tools_row_id(
                "host-tools-connection",
                selected_id,
                "trigger",
            ))
            .when_some(connection_tooltip(connection), |row, endpoint| {
                row.tooltip(move |_, cx| {
                    oxideterm_gpui_ui::tooltip::tooltip_view(
                        tooltip_tokens,
                        endpoint.clone(),
                        None,
                        cx,
                    )
                })
            })
            .h(px(HOST_TOOLS_CONNECTION_ROW_HEIGHT))
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap_2()
            .px_1()
            .rounded(px(tokens.radii.md))
            .when(can_switch, |row| row.cursor_pointer())
            .when(
                can_switch && (self.selector_open() || focus_visible),
                |row| row.bg(rgba((theme.bg_panel << 8) | MONITOR_TINT_ALPHA)),
            )
            .when(can_switch, |row| {
                row.hover(|hovered| hovered.bg(rgba((theme.bg_panel << 8) | MONITOR_TINT_ALPHA)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |host_tools, _event, _window, cx| {
                            host_tools.toggle_selector_from_pointer(selected_index, cx);
                            cx.stop_propagation();
                        }),
                    )
            })
            .child(render_lucide_icon(
                "lucide/server.svg",
                14.0,
                if is_running {
                    rgb(MONITOR_EMERALD)
                } else {
                    rgb(theme.text_muted)
                },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .whitespace_nowrap()
                    .text_size(px(tokens.metrics.form_text_font_size))
                    .when(connection.label.is_none(), |text| {
                        text.font_family(mono_font_family.clone())
                    })
                    .text_color(rgb(theme.text))
                    .child(selectable_text.render_label(
                        HostToolsTextRole::PlainDocument,
                        "host-tools-connection-endpoint",
                        connection.connection_id.as_str(),
                        monitor_connection_display_label(connection, connections),
                        theme.text,
                        cx,
                    )),
            );
        if can_switch {
            trigger = trigger.child(div().flex_none().opacity(0.75).child(render_lucide_icon(
                "lucide/chevron-down.svg",
                14.0,
                rgb(theme.text_muted),
            )));
        }

        let mut wrapper = div()
            .relative()
            .mb(px(selector_bottom_margin))
            .child(trigger);
        if can_switch && self.selector_open() {
            let highlighted = self.selector_highlighted_index().unwrap_or(selected_index);
            let mut options = div()
                .id("host-tools-connection-selector-scroll")
                .w_full()
                .max_h(px(popup_viewport_max_height))
                .flex()
                .flex_col()
                .overflow_y_scroll()
                .track_scroll(self.selector_scroll_handle())
                .p(px(menu_padding));
            for (index, connection) in connections.iter().enumerate() {
                let connection_id = connection.connection_id.clone();
                let selected = connection.connection_id == selected_id;
                let highlighted = highlighted == index;
                let display_label = monitor_connection_display_label(connection, connections);
                let secondary_host =
                    connection_secondary_host(connection, &display_label).map(str::to_owned);
                let row_content = div()
                    .w_full()
                    .min_w_0()
                    .pr_5()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(div().flex_none().child(render_lucide_icon(
                        "lucide/server.svg",
                        14.0,
                        if selected {
                            rgb(tokens.ui.accent)
                        } else {
                            rgb(tokens.ui.text_muted)
                        },
                    )))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .whitespace_nowrap()
                            .when(connection.label.is_none(), |text| {
                                text.font_family(mono_font_family.clone())
                            })
                            .text_color(rgb(tokens.ui.text))
                            .child(display_label),
                    )
                    .when_some(secondary_host, |row, host| {
                        row.child(
                            div()
                                .flex_none()
                                .max_w(px(110.0))
                                .truncate()
                                .whitespace_nowrap()
                                .font_family(mono_font_family.clone())
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .text_color(rgb(tokens.ui.text_muted))
                                .child(host),
                        )
                    });
                options = options.child(
                    select_option_action(
                        select_option_element_highlighted(
                            tokens,
                            row_content,
                            selected,
                            highlighted,
                        )
                        .flex_none()
                        .on_mouse_move(cx.listener(
                            move |host_tools, _event, _window, cx| {
                                host_tools.highlight_selector_index(index, cx);
                            },
                        )),
                        false,
                        false,
                        cx.listener(move |host_tools, _event, _window, cx| {
                            host_tools.select_connection_for_active_tool(
                                connection_id.clone(),
                                None,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    )
                    .id(host_tools_row_id(
                        "host-tools-connection-option",
                        &connection.connection_id,
                        "row",
                    ))
                    .when_some(
                        connection_tooltip(connection),
                        |row, endpoint| {
                            row.tooltip(move |_, cx| {
                                oxideterm_gpui_ui::tooltip::tooltip_view(
                                    tooltip_tokens,
                                    endpoint.clone(),
                                    None,
                                    cx,
                                )
                            })
                        },
                    ),
                );
            }
            // Keep the scroll viewport inside the outer event boundary so wheel
            // scrolling updates this list without leaking to the panel behind
            // while the scrollbar stays pinned to the visible frame.
            let popup = select_event_boundary(
                div()
                    .absolute()
                    .top(px(
                        HOST_TOOLS_CONNECTION_ROW_HEIGHT + HOST_TOOLS_SELECTOR_GAP
                    ))
                    .left_0()
                    .right_0()
                    .overflow_hidden()
                    .rounded(px(tokens.radii.md))
                    .border_1()
                    .border_color(rgb(tokens.ui.border))
                    .bg(rgb(tokens.ui.bg_panel))
                    .shadow_lg(),
            )
            .child(options)
            .vertical_scrollbar(self.selector_scroll_handle());
            wrapper = wrapper.child(popup);
        }
        wrapper.into_any_element()
    }
}

// Each Host Tools module owns its complete UI and request lifecycle.
pub(crate) mod container;
mod filesystems;
mod gpu;
mod logs;
pub(crate) mod monitor;
mod packages;
mod ports;
mod process;
pub(crate) mod redis;
mod scheduled_tasks;
mod services;
pub(crate) mod tmux;
