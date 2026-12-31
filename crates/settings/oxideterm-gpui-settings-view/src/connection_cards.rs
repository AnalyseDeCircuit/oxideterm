//! Connection preferences independent of credential and transport services.
use crate::{
    SettingsInput, SettingsSelect,
    components::{SettingsControls, SettingsWindowRequest},
    select_menu::{connection_duration_label, host_tools_sampling_interval_label},
    surface::nav::render_icon,
};
use gpui::{AnyElement, App, FontWeight, MouseButton, div, prelude::*, px, rgb};
use oxideterm_gpui_ui::button::{
    ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, IconButtonOptions,
    ToolbarButtonOptions, icon_button, toolbar_button,
};
use oxideterm_settings::PersistedSettings;
use oxideterm_settings_model::SettingsSectionId;
impl SettingsControls<'_> {
    pub(crate) fn connection_preference_card(
        &self,
        section: SettingsSectionId,
        cx: &App,
    ) -> AnyElement {
        use oxideterm_settings_model::SettingsSectionId::*;
        match section {
            ConnectionsDefaults => self.settings_card(
                "settings_view.connections.title",
                "",
                self.separated_settings_rows(vec![
                    self.connection_labeled_input(
                        "settings_view.connections.default_username",
                        SettingsInput::ConnectionDefaultUsername,
                        self.settings.connection_defaults.username.clone(),
                        self.settings.connection_defaults.username.clone(),
                        cx,
                    ),
                    self.connection_labeled_input(
                        "settings_view.connections.default_port",
                        SettingsInput::ConnectionDefaultPort,
                        self.settings.connection_defaults.port.to_string(),
                        "22".to_string(),
                        cx,
                    ),
                    self.setting_row(
                        "remote_desktop.decode_mode",
                        "",
                        self.settings_select_control(
                            SettingsSelect::DesktopVideoDecode,
                            self.i18n
                                .t(self.settings.connection_defaults.video_decode.label_key()),
                            false,
                            Some(self.tokens.metrics.settings_select_width),
                            cx,
                        ),
                        cx,
                    ),
                ]),
            ),
            ConnectionsGroups => self.settings_card(
                "settings_view.connections.groups.title",
                "",
                vec![self.bool_row(
                    "settings_view.connections.expand_groups_by_default",
                    "",
                    self.settings.sidebar_ui.expand_groups_by_default,
                    |settings, enabled| settings.sidebar_ui.expand_groups_by_default = enabled,
                    cx,
                )],
            ),
            ConnectionsDisplay => self.settings_card(
                "settings_view.connections.display.title",
                "",
                vec![self.bool_row(
                    "settings_view.connections.show_connection_type_badges",
                    "",
                    self.settings.sidebar_ui.show_connection_type_badges,
                    |settings, enabled| settings.sidebar_ui.show_connection_type_badges = enabled,
                    cx,
                )],
            ),
            ConnectionsIdleTimeout => self.settings_card(
                "settings_view.connections.idle_timeout.title",
                "",
                vec![self.connection_idle_timeout_control(self.settings, cx)],
            ),
            ConnectionsRetention => {
                let seconds = self.settings.sidebar_ui.closed_session_retention_secs;
                let select_id = SettingsSelect::ClosedSessionRetention;
                let value = connection_duration_label(select_id, seconds, &self.i18n);
                let control = self.settings_select_control(
                    select_id,
                    value,
                    false,
                    Some(self.tokens.metrics.settings_select_width),
                    cx,
                );
                self.settings_card(
                    "sidebar.active_sessions",
                    "",
                    vec![self.setting_row(
                        "settings_view.connections.retention.label",
                        "",
                        control,
                        cx,
                    )],
                )
            }
            ConnectionsHostTools => {
                let host_tools = &self.settings.host_tools;
                let width = self.tokens.metrics.settings_select_width;
                let row = |label: &'static str,
                           interval: Option<(SettingsSelect, u64)>,
                           enabled: bool,
                           setter: fn(&mut PersistedSettings, bool)| {
                    // An explicitly enabled host can still inherit a disabled tool's default interval.
                    let control = div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .when_some(interval, |row, (id, secs)| {
                            row.child(self.settings_select_control(
                                id,
                                host_tools_sampling_interval_label(secs, self.i18n),
                                false,
                                Some(width),
                                cx,
                            ))
                        })
                        .child(self.toggle_control(label, enabled, setter, self.dispatch.clone()));
                    self.setting_row(label, "", control.into_any_element(), cx)
                };
                let rows = vec![
                    row(
                        "settings_view.connections.host_tools.monitor_interval",
                        Some((
                            SettingsSelect::MonitorSamplingInterval,
                            host_tools.monitor_sampling_interval_secs,
                        )),
                        host_tools.monitor_enabled,
                        |settings, enabled| settings.host_tools.monitor_enabled = enabled,
                    ),
                    row(
                        "settings_view.connections.host_tools.quick_monitor",
                        None,
                        host_tools.quick_monitor_enabled,
                        |settings, enabled| settings.host_tools.quick_monitor_enabled = enabled,
                    ),
                    row(
                        "settings_view.connections.host_tools.gpu_interval",
                        Some((
                            SettingsSelect::GpuSamplingInterval,
                            host_tools.gpu_sampling_interval_secs,
                        )),
                        host_tools.gpu_enabled,
                        |settings, enabled| settings.host_tools.gpu_enabled = enabled,
                    ),
                    row(
                        "settings_view.connections.host_tools.processes_interval",
                        Some((
                            SettingsSelect::ProcessesSamplingInterval,
                            host_tools.processes_sampling_interval_secs,
                        )),
                        host_tools.processes_enabled,
                        |settings, enabled| settings.host_tools.processes_enabled = enabled,
                    ),
                    row(
                        "settings_view.connections.host_tools.container_interval",
                        Some((
                            SettingsSelect::ContainerSamplingInterval,
                            host_tools.container_sampling_interval_secs,
                        )),
                        host_tools.docker_enabled,
                        |settings, enabled| settings.host_tools.docker_enabled = enabled,
                    ),
                    row(
                        "settings_view.connections.host_tools.services_interval",
                        Some((
                            SettingsSelect::ServicesSamplingInterval,
                            host_tools.services_sampling_interval_secs,
                        )),
                        host_tools.services_enabled,
                        |settings, enabled| settings.host_tools.services_enabled = enabled,
                    ),
                    row(
                        "settings_view.connections.host_tools.logs_interval",
                        Some((
                            SettingsSelect::LogsSamplingInterval,
                            host_tools.logs_sampling_interval_secs,
                        )),
                        host_tools.logs_enabled,
                        |settings, enabled| settings.host_tools.logs_enabled = enabled,
                    ),
                    row(
                        "settings_view.connections.host_tools.ports_interval",
                        Some((
                            SettingsSelect::PortsSamplingInterval,
                            host_tools.ports_sampling_interval_secs,
                        )),
                        host_tools.ports_enabled,
                        |settings, enabled| settings.host_tools.ports_enabled = enabled,
                    ),
                    row(
                        "settings_view.connections.host_tools.filesystems_interval",
                        Some((
                            SettingsSelect::FilesystemsSamplingInterval,
                            host_tools.filesystems_sampling_interval_secs,
                        )),
                        host_tools.filesystems_enabled,
                        |settings, enabled| settings.host_tools.filesystems_enabled = enabled,
                    ),
                    row(
                        "sidebar.panels.tmux",
                        None,
                        host_tools.tmux_enabled,
                        |settings, enabled| settings.host_tools.tmux_enabled = enabled,
                    ),
                    row(
                        "sidebar.panels.schedules",
                        None,
                        host_tools.schedules_enabled,
                        |settings, enabled| settings.host_tools.schedules_enabled = enabled,
                    ),
                    row(
                        "sidebar.panels.packages",
                        None,
                        host_tools.packages_enabled,
                        |settings, enabled| settings.host_tools.packages_enabled = enabled,
                    ),
                    row(
                        "sidebar.panels.redis",
                        None,
                        host_tools.redis_enabled,
                        |settings, enabled| settings.host_tools.redis_enabled = enabled,
                    ),
                ];
                let polling_card = self.settings_card(
                    "settings_view.connections.host_tools.title",
                    "",
                    self.separated_settings_rows(rows),
                );
                let layout_card = self.host_tools_layout_card(cx);
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(self.tokens.spacing.three))
                    .child(layout_card)
                    .child(polling_card)
                    .into_any_element()
            }
            _ => unreachable!("not a connection preference"),
        }
    }

    fn host_tool_meta(key: &str) -> (&'static str, &'static str) {
        match key {
            "monitor" => ("lucide/activity.svg", "sidebar.panels.monitor"),
            "processes" => ("lucide/cpu.svg", "sidebar.panels.processes"),
            "gpu" => ("lucide/gpu.svg", "sidebar.panels.gpu"),
            "container" => ("lucide/package.svg", "sidebar.panels.container"),
            "services" => ("lucide/server-cog.svg", "sidebar.panels.services"),
            "logs" => ("lucide/scroll-text.svg", "sidebar.panels.logs"),
            "ports" => ("lucide/network.svg", "sidebar.panels.ports"),
            "tmux" => ("lucide/terminal.svg", "sidebar.panels.tmux"),
            "filesystems" => ("lucide/hard-drive.svg", "sidebar.panels.filesystems"),
            "schedules" => ("lucide/calendar-clock.svg", "sidebar.panels.schedules"),
            "packages" => ("lucide/package.svg", "sidebar.panels.packages"),
            "redis" => ("lucide/database.svg", "sidebar.panels.redis"),
            _ => ("lucide/wrench.svg", "sidebar.panels.host_tools"),
        }
    }

    fn host_tools_layout_card(&self, cx: &App) -> AnyElement {
        let theme = self.tokens.ui;
        let layout = &self.settings.sidebar_ui.host_tools_layout;
        let groups = layout.editable_groups();
        let group_count = groups.len();
        let is_default = layout.is_default();
        let dispatch = self.dispatch.clone();

        let make_edit = |f: std::rc::Rc<dyn Fn(&mut PersistedSettings)>| {
            let dispatch = dispatch.clone();
            move |_event: &gpui::MouseDownEvent, window: &mut gpui::Window, cx: &mut App| {
                let f = f.clone();
                dispatch(
                    SettingsWindowRequest::Edit(Box::new(move |settings| f(settings))),
                    window,
                    cx,
                );
                cx.stop_propagation();
            }
        };

        let small_icon_btn = |id: gpui::SharedString,
                              icon: &'static str,
                              tooltip: String,
                              disabled: bool,
                              danger: bool,
                              on_press: std::rc::Rc<dyn Fn(&mut PersistedSettings)>| {
            let color = if disabled {
                theme.text_muted
            } else if danger {
                theme.error
            } else {
                theme.text_secondary
            };
            icon_button(
                &self.tokens,
                render_icon(icon, 13.0, rgb(color)),
                IconButtonOptions {
                    radius: ButtonRadius::Sm,
                    hover_background: Some(rgb(theme.bg_hover)),
                    disabled,
                    ..IconButtonOptions::compact(24.0)
                },
            )
            .id(id)
            .aria_label(tooltip)
            .when(!disabled, |btn| {
                btn.on_mouse_down(MouseButton::Left, make_edit(on_press))
            })
        };

        let group_toggle = self.setting_row(
            "sidebar.actions.group_host_tools",
            "",
            self.toggle_control(
                "sidebar.actions.group_host_tools",
                self.settings.sidebar_ui.group_host_tools,
                |settings, enabled| settings.sidebar_ui.group_host_tools = enabled,
                self.dispatch.clone(),
            )
            .into_any_element(),
            cx,
        );

        let action_bar = div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap(px(self.tokens.spacing.two))
            .child(
                toolbar_button(
                    &self.tokens,
                    self.i18n.t("settings_view.connections.host_tools.add_group"),
                    Some(render_icon("lucide/plus.svg", 13.0, rgb(theme.text))),
                    ToolbarButtonOptions {
                        button: ButtonOptions {
                            variant: ButtonVariant::Secondary,
                            radius: ButtonRadius::Md,
                            size: ButtonSize::Sm,
                            disabled: false,
                        },
                        ..Default::default()
                    },
                )
                .id("host-tools-layout-add-group")
                .on_mouse_down(
                    MouseButton::Left,
                    make_edit(std::rc::Rc::new(|settings| {
                        settings.sidebar_ui.host_tools_layout.add_group();
                    })),
                ),
            )
            .child(
                toolbar_button(
                    &self.tokens,
                    self.i18n
                        .t("settings_view.connections.host_tools.reset_layout"),
                    Some(render_icon(
                        "lucide/rotate-ccw.svg",
                        13.0,
                        rgb(if is_default {
                            theme.text_muted
                        } else {
                            theme.text
                        }),
                    )),
                    ToolbarButtonOptions {
                        button: ButtonOptions {
                            variant: ButtonVariant::Outline,
                            radius: ButtonRadius::Md,
                            size: ButtonSize::Sm,
                            disabled: is_default,
                        },
                        ..Default::default()
                    },
                )
                .id("host-tools-layout-reset")
                .when(!is_default, |btn| {
                    btn.on_mouse_down(
                        MouseButton::Left,
                        make_edit(std::rc::Rc::new(|settings| {
                            settings.sidebar_ui.host_tools_layout.reset();
                        })),
                    )
                }),
            );

        let mut group_cards = div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.two));

        for (group_index, tools) in groups.iter().enumerate() {
            let group_title = self.i18n.t_with(
                "settings_view.connections.host_tools.group_n",
                &[("index", (group_index + 1).to_string())],
            );
            let mut card = div()
                .w_full()
                .rounded(px(self.tokens.radii.md))
                .border_1()
                .border_color(rgb(theme.border))
                .bg(rgb(theme.bg_panel))
                .p(px(10.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme.text_secondary))
                                .child(group_title),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(2.0))
                                .child(small_icon_btn(
                                    gpui::SharedString::from(format!(
                                        "host-tools-group-up-{group_index}"
                                    )),
                                    "lucide/chevron-up.svg",
                                    self.i18n.t("settings_view.connections.host_tools.move_up"),
                                    group_index == 0,
                                    false,
                                    std::rc::Rc::new(move |settings| {
                                        settings
                                            .sidebar_ui
                                            .host_tools_layout
                                            .move_group(group_index, -1);
                                    }),
                                ))
                                .child(small_icon_btn(
                                    gpui::SharedString::from(format!(
                                        "host-tools-group-down-{group_index}"
                                    )),
                                    "lucide/chevron-down.svg",
                                    self.i18n.t("settings_view.connections.host_tools.move_down"),
                                    group_index + 1 >= group_count,
                                    false,
                                    std::rc::Rc::new(move |settings| {
                                        settings
                                            .sidebar_ui
                                            .host_tools_layout
                                            .move_group(group_index, 1);
                                    }),
                                ))
                                .when(group_count > 1, |row| {
                                    row.child(small_icon_btn(
                                        gpui::SharedString::from(format!(
                                            "host-tools-group-remove-{group_index}"
                                        )),
                                        "lucide/trash-2.svg",
                                        self.i18n.t("common.delete"),
                                        false,
                                        true,
                                        std::rc::Rc::new(move |settings| {
                                            settings
                                                .sidebar_ui
                                                .host_tools_layout
                                                .remove_group(group_index);
                                        }),
                                    ))
                                }),
                        ),
                );

            if tools.is_empty() {
                card = card.child(
                    div()
                        .px(px(8.0))
                        .py(px(6.0))
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child(self.i18n.t("settings_view.connections.host_tools.empty_group")),
                );
            } else {
                let tool_count = tools.len();
                for (tool_pos, tool_key) in tools.iter().enumerate() {
                    let (icon, label_key) = Self::host_tool_meta(tool_key);
                    let key_up = tool_key.clone();
                    let key_down = tool_key.clone();
                    let key_prev_group = tool_key.clone();
                    let key_next_group = tool_key.clone();
                    let key_hide = tool_key.clone();
                    card = card.child(
                        div()
                            .w_full()
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(self.tokens.radii.sm))
                            .bg(rgb(theme.bg_card))
                            .border_1()
                            .border_color(rgb(theme.divider))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(render_icon(icon, 14.0, rgb(theme.text_secondary)))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px(self.tokens.metrics.ui_text_sm))
                                            .text_color(rgb(theme.text))
                                            .child(self.i18n.t(label_key)),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.0))
                                    .child(small_icon_btn(
                                        gpui::SharedString::from(format!(
                                            "host-tool-up-{tool_key}"
                                        )),
                                        "lucide/arrow-up.svg",
                                        self.i18n.t("settings_view.connections.host_tools.move_up"),
                                        tool_pos == 0,
                                        false,
                                        std::rc::Rc::new(move |settings| {
                                            settings
                                                .sidebar_ui
                                                .host_tools_layout
                                                .move_tool_in_group(group_index, &key_up, -1);
                                        }),
                                    ))
                                    .child(small_icon_btn(
                                        gpui::SharedString::from(format!(
                                            "host-tool-down-{tool_key}"
                                        )),
                                        "lucide/arrow-down.svg",
                                        self.i18n.t("settings_view.connections.host_tools.move_down"),
                                        tool_pos + 1 >= tool_count,
                                        false,
                                        std::rc::Rc::new(move |settings| {
                                            settings
                                                .sidebar_ui
                                                .host_tools_layout
                                                .move_tool_in_group(group_index, &key_down, 1);
                                        }),
                                    ))
                                    .when(group_count > 1, |row| {
                                        row.child(small_icon_btn(
                                            gpui::SharedString::from(format!(
                                                "host-tool-prev-group-{tool_key}"
                                            )),
                                            "lucide/arrow-left.svg",
                                            self.i18n.t(
                                                "settings_view.connections.host_tools.move_prev_group",
                                            ),
                                            group_index == 0,
                                            false,
                                            std::rc::Rc::new(move |settings| {
                                                settings
                                                    .sidebar_ui
                                                    .host_tools_layout
                                                    .move_tool_to_group(
                                                        &key_prev_group,
                                                        group_index.saturating_sub(1),
                                                    );
                                            }),
                                        ))
                                        .child(small_icon_btn(
                                            gpui::SharedString::from(format!(
                                                "host-tool-next-group-{tool_key}"
                                            )),
                                            "lucide/arrow-right.svg",
                                            self.i18n.t(
                                                "settings_view.connections.host_tools.move_next_group",
                                            ),
                                            group_index + 1 >= group_count,
                                            false,
                                            std::rc::Rc::new(move |settings| {
                                                settings
                                                    .sidebar_ui
                                                    .host_tools_layout
                                                    .move_tool_to_group(
                                                        &key_next_group,
                                                        group_index + 1,
                                                    );
                                            }),
                                        ))
                                    })
                                    .child(small_icon_btn(
                                        gpui::SharedString::from(format!(
                                            "host-tool-hide-{tool_key}"
                                        )),
                                        "lucide/eye-off.svg",
                                        self.i18n.t(
                                            "settings_view.connections.host_tools.hide_tool",
                                        ),
                                        false,
                                        false,
                                        std::rc::Rc::new(move |settings| {
                                            settings
                                                .sidebar_ui
                                                .host_tools_layout
                                                .hide_tool(&key_hide);
                                        }),
                                    )),
                            ),
                    );
                }
            }

            group_cards = group_cards.child(card);
        }

        let mut rows: Vec<AnyElement> = vec![
            group_toggle,
            group_cards.into_any_element(),
            action_bar.into_any_element(),
        ];

        if !layout.hidden.is_empty() {
            let mut hidden_chips = div()
                .w_full()
                .flex()
                .flex_wrap()
                .gap(px(6.0));
            for tool_key in &layout.hidden {
                let (icon, label_key) = Self::host_tool_meta(tool_key);
                let key_show = tool_key.clone();
                hidden_chips = hidden_chips.child(
                    div()
                        .id(gpui::SharedString::from(format!(
                            "host-tool-show-{tool_key}"
                        )))
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(self.tokens.radii.md))
                        .border_1()
                        .border_color(rgb(theme.border))
                        .bg(rgb(theme.bg_panel))
                        .hover(move |s| s.bg(rgb(theme.bg_hover)))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(render_icon(icon, 13.0, rgb(theme.text_muted)))
                        .child(
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_secondary))
                                .child(self.i18n.t(label_key)),
                        )
                        .child(render_icon("lucide/eye.svg", 13.0, rgb(theme.accent)))
                        .on_mouse_down(
                            MouseButton::Left,
                            make_edit(std::rc::Rc::new(move |settings| {
                                settings
                                    .sidebar_ui
                                    .host_tools_layout
                                    .show_tool(&key_show);
                            })),
                        ),
                );
            }
            rows.push(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme.text_muted))
                            .child(
                                self.i18n
                                    .t("settings_view.connections.host_tools.hidden_tools"),
                            ),
                    )
                    .child(hidden_chips)
                    .into_any_element(),
            );
        }

        self.settings_card(
            "settings_view.connections.host_tools.layout_title",
            "",
            self.separated_settings_rows(rows),
        )
    }
    pub(crate) fn connection_labeled_input(
        &self,
        label_key: &str,
        input: SettingsInput,
        value: String,
        placeholder: String,
        cx: &App,
    ) -> AnyElement {
        let width = if input == SettingsInput::ConnectionDefaultPort {
            self.tokens.metrics.settings_number_input_width
        } else {
            self.tokens.metrics.settings_select_width
        };
        self.setting_row(
            label_key,
            "",
            self.settings_text_input_control(input, value, placeholder, width, cx),
            cx,
        )
    }

    pub fn connection_idle_timeout_control(
        &self,
        settings: &PersistedSettings,
        cx: &App,
    ) -> AnyElement {
        let select_id = SettingsSelect::ConnectionIdleTimeout;
        let value = connection_duration_label(
            select_id,
            settings.connection_pool.idle_timeout_secs,
            &self.i18n,
        );
        let control = self.settings_select_control(
            select_id,
            value,
            false,
            Some(self.tokens.metrics.settings_select_width),
            cx,
        );

        self.setting_row(
            "settings_view.connections.idle_timeout.label",
            "",
            control,
            cx,
        )
    }
}
