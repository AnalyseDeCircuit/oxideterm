//! Connection preferences independent of credential and transport services.
use crate::{
    SettingsInput, SettingsSelect,
    components::SettingsControls,
    select_menu::{connection_duration_label, host_tools_sampling_interval_label},
};
use gpui::{AnyElement, App, div, prelude::*};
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
                "settings_view.connections.description",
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
                    "settings_view.connections.show_connection_type_badges_hint",
                    self.settings.sidebar_ui.show_connection_type_badges,
                    |settings, enabled| settings.sidebar_ui.show_connection_type_badges = enabled,
                    cx,
                )],
            ),
            ConnectionsIdleTimeout => self.settings_card(
                "settings_view.connections.idle_timeout.title",
                "settings_view.connections.idle_timeout.description",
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
                        "settings_view.connections.retention.hint",
                        control,
                        cx,
                    )],
                )
            }
            ConnectionsHostTools => {
                let host_tools = &self.settings.host_tools;
                let width = self.tokens.metrics.settings_select_width;
                let row = |label: &'static str,
                           hint: &'static str,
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
                    self.setting_row(label, hint, control.into_any_element(), cx)
                };
                let rows = vec![
                    row(
                        "settings_view.connections.host_tools.monitor_interval",
                        "settings_view.connections.host_tools.monitor_interval_hint",
                        Some((
                            SettingsSelect::MonitorSamplingInterval,
                            host_tools.monitor_sampling_interval_secs,
                        )),
                        host_tools.monitor_enabled,
                        |settings, enabled| settings.host_tools.monitor_enabled = enabled,
                    ),
                    row(
                        "settings_view.connections.host_tools.gpu_interval",
                        "settings_view.connections.host_tools.gpu_interval_hint",
                        Some((
                            SettingsSelect::GpuSamplingInterval,
                            host_tools.gpu_sampling_interval_secs,
                        )),
                        host_tools.gpu_enabled,
                        |settings, enabled| settings.host_tools.gpu_enabled = enabled,
                    ),
                    row(
                        "settings_view.connections.host_tools.processes_interval",
                        "settings_view.connections.host_tools.processes_interval_hint",
                        Some((
                            SettingsSelect::ProcessesSamplingInterval,
                            host_tools.processes_sampling_interval_secs,
                        )),
                        host_tools.processes_enabled,
                        |settings, enabled| settings.host_tools.processes_enabled = enabled,
                    ),
                    row(
                        "settings_view.connections.host_tools.container_interval",
                        "settings_view.connections.host_tools.container_interval_hint",
                        Some((
                            SettingsSelect::ContainerSamplingInterval,
                            host_tools.container_sampling_interval_secs,
                        )),
                        host_tools.docker_enabled,
                        |settings, enabled| settings.host_tools.docker_enabled = enabled,
                    ),
                    row(
                        "settings_view.connections.host_tools.services_interval",
                        "settings_view.connections.host_tools.services_interval_hint",
                        Some((
                            SettingsSelect::ServicesSamplingInterval,
                            host_tools.services_sampling_interval_secs,
                        )),
                        host_tools.services_enabled,
                        |settings, enabled| settings.host_tools.services_enabled = enabled,
                    ),
                    row(
                        "settings_view.connections.host_tools.logs_interval",
                        "settings_view.connections.host_tools.logs_interval_hint",
                        Some((
                            SettingsSelect::LogsSamplingInterval,
                            host_tools.logs_sampling_interval_secs,
                        )),
                        host_tools.logs_enabled,
                        |settings, enabled| settings.host_tools.logs_enabled = enabled,
                    ),
                    row(
                        "settings_view.connections.host_tools.ports_interval",
                        "settings_view.connections.host_tools.ports_interval_hint",
                        Some((
                            SettingsSelect::PortsSamplingInterval,
                            host_tools.ports_sampling_interval_secs,
                        )),
                        host_tools.ports_enabled,
                        |settings, enabled| settings.host_tools.ports_enabled = enabled,
                    ),
                    row(
                        "settings_view.connections.host_tools.filesystems_interval",
                        "settings_view.connections.host_tools.filesystems_interval_hint",
                        Some((
                            SettingsSelect::FilesystemsSamplingInterval,
                            host_tools.filesystems_sampling_interval_secs,
                        )),
                        host_tools.filesystems_enabled,
                        |settings, enabled| settings.host_tools.filesystems_enabled = enabled,
                    ),
                    row(
                        "sidebar.panels.tmux",
                        "",
                        None,
                        host_tools.tmux_enabled,
                        |settings, enabled| settings.host_tools.tmux_enabled = enabled,
                    ),
                    row(
                        "sidebar.panels.schedules",
                        "",
                        None,
                        host_tools.schedules_enabled,
                        |settings, enabled| settings.host_tools.schedules_enabled = enabled,
                    ),
                    row(
                        "sidebar.panels.packages",
                        "",
                        None,
                        host_tools.packages_enabled,
                        |settings, enabled| settings.host_tools.packages_enabled = enabled,
                    ),
                    row(
                        "sidebar.panels.redis",
                        "",
                        None,
                        host_tools.redis_enabled,
                        |settings, enabled| settings.host_tools.redis_enabled = enabled,
                    ),
                ];
                self.settings_card(
                    "settings_view.connections.host_tools.title",
                    "settings_view.connections.host_tools.description",
                    self.separated_settings_rows(rows),
                )
            }
            _ => unreachable!("not a connection preference"),
        }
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
            "settings_view.connections.idle_timeout.hint",
            control,
            cx,
        )
    }
}
