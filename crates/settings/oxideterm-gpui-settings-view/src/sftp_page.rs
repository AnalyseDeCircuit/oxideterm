use gpui::{AnyElement, App, div, prelude::*, px};
use oxideterm_i18n::I18n;
use oxideterm_settings::SftpPresentationPreference;
use oxideterm_settings_model::SettingsSectionId;

use crate::{
    SettingsInput, SettingsSelect, components::SettingsControls, conflict_label,
    file_transfer_protocol_label, sftp_transfer_count_label,
};

impl SettingsControls<'_> {
    pub fn settings_sftp_section(&self, section: SettingsSectionId, cx: &App) -> AnyElement {
        let settings = self.settings;
        if section == SettingsSectionId::SftpOpening {
            return self.settings_card(
                "settings_view.sftp.opening",
                "",
                self.separated_settings_rows(vec![
                    self.bool_row(
                        "settings_view.sftp.auto_open_on_connect",
                        "settings_view.sftp.auto_open_on_connect_hint",
                        settings.sftp.auto_open_on_connect,
                        |settings, enabled| settings.sftp.auto_open_on_connect = enabled,
                        cx,
                    ),
                    self.bool_row(
                        "settings_view.sftp.follow_terminal_directory",
                        "settings_view.sftp.follow_terminal_directory_hint",
                        settings.sftp.follow_terminal_directory,
                        |settings, enabled| settings.sftp.follow_terminal_directory = enabled,
                        cx,
                    ),
                    self.bool_row(
                        "settings_view.sftp.console_enabled",
                        "settings_view.sftp.console_enabled_hint",
                        settings.sftp.console_enabled,
                        |settings, enabled| settings.sftp.console_enabled = enabled,
                        cx,
                    ),
                    self.setting_row(
                        "settings_view.sftp.presentation",
                        "settings_view.sftp.presentation_hint",
                        self.sftp_select_control(
                            SettingsSelect::SftpPresentation,
                            sftp_presentation_label(settings.sftp.presentation, self.i18n),
                            cx,
                        ),
                        cx,
                    ),
                    self.setting_row(
                        "settings_view.sftp.protocol",
                        "settings_view.sftp.protocol_hint",
                        self.sftp_select_control(
                            SettingsSelect::SftpProtocol,
                            file_transfer_protocol_label(
                                settings.sftp.transfer_protocol,
                                self.i18n,
                            ),
                            cx,
                        ),
                        cx,
                    ),
                ]),
            );
        }

        if section == SettingsSectionId::SftpConflict {
            return self.settings_card(
                "settings_view.sftp.conflict",
                "",
                vec![self.setting_row(
                    "settings_view.sftp.conflict",
                    "settings_view.sftp.conflict_hint",
                    self.sftp_select_control(
                        SettingsSelect::SftpConflict,
                        conflict_label(settings.sftp.conflict_action, self.i18n),
                        cx,
                    ),
                    cx,
                )],
            );
        }

        if section != SettingsSectionId::SftpPerformance {
            return div().into_any_element();
        }

        let mut bandwidth_group = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(self.bool_row(
                "settings_view.sftp.bandwidth",
                "settings_view.sftp.bandwidth_hint",
                settings.sftp.speed_limit_enabled,
                |settings, enabled| settings.sftp.speed_limit_enabled = enabled,
                cx,
            ));

        if settings.sftp.speed_limit_enabled {
            bandwidth_group = bandwidth_group.child(self.setting_row(
                "settings_view.sftp.speed_limit",
                "",
                self.settings_text_input_control(
                    SettingsInput::SftpSpeedLimitKbps,
                    settings.sftp.speed_limit_kbps.to_string(),
                    self.i18n.t("settings_view.sftp.unlimited_placeholder"),
                    self.tokens.metrics.settings_select_width,
                    cx,
                ),
                cx,
            ));
        }

        let performance_rows = vec![
            self.setting_row(
                "settings_view.sftp.concurrent",
                "settings_view.sftp.concurrent_hint",
                self.sftp_select_control(
                    SettingsSelect::SftpConcurrent,
                    sftp_transfer_count_label(self.i18n, settings.sftp.max_concurrent_transfers),
                    cx,
                ),
                cx,
            ),
            self.setting_row(
                "settings_view.sftp.directory_parallelism",
                "settings_view.sftp.directory_parallelism_hint",
                self.sftp_select_control(
                    SettingsSelect::SftpDirectoryParallelism,
                    sftp_transfer_count_label(self.i18n, settings.sftp.directory_parallelism),
                    cx,
                ),
                cx,
            ),
            bandwidth_group.into_any_element(),
        ];

        self.settings_card(
            "settings_view.sftp.performance",
            "",
            self.separated_settings_rows(performance_rows),
        )
    }

    fn sftp_select_control(
        &self,
        select_id: SettingsSelect,
        value: String,
        cx: &App,
    ) -> AnyElement {
        self.settings_select_control(
            select_id,
            value,
            false,
            Some(self.tokens.metrics.settings_select_width),
            cx,
        )
    }
}

pub fn sftp_presentation_label(
    preference: oxideterm_settings::SftpPresentationPreference,
    i18n: &I18n,
) -> String {
    let key = match preference {
        SftpPresentationPreference::Ask => "settings_view.sftp.presentation_ask",
        SftpPresentationPreference::Tab => "settings_view.sftp.presentation_tab",
        SftpPresentationPreference::Sidebar => "settings_view.sftp.presentation_sidebar",
    };
    i18n.t(key)
}
