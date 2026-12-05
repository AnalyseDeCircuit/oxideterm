use gpui::{AnyElement, App, div, prelude::*};
use oxideterm_gpui_ui::switch::{SwitchOptions, switch_with};
use oxideterm_settings_model::SettingsSectionId;

use crate::{SettingsSelect, components::SettingsControls, select_menu::language_label};

#[cfg(not(target_family = "wasm"))]
mod desktop;
#[cfg(not(target_family = "wasm"))]
mod device;
#[cfg(not(target_family = "wasm"))]
pub use desktop::*;
#[cfg(not(target_family = "wasm"))]
pub use device::render_data_directory_confirm;

impl SettingsControls<'_> {
    pub(crate) fn general_preference_section(
        &self,
        section: SettingsSectionId,
        show_close_to_background: bool,
        cx: &App,
    ) -> AnyElement {
        let settings = self.settings;
        match section {
            SettingsSectionId::GeneralLanguage => self.settings_card(
                "settings_view.general.language",
                "",
                vec![self.select_setting_row(
                    "settings_view.general.language",
                    "settings_view.general.language_hint",
                    SettingsSelect::Language,
                    language_label(settings.general.language),
                    self.tokens.metrics.settings_select_width,
                    cx,
                )],
            ),
            SettingsSectionId::GeneralOfflineMode => {
                let forced = oxideterm_settings::offline_mode_env_override();
                let effective = forced.unwrap_or(settings.general.offline_mode);
                let hint_key = if forced.is_some() {
                    "settings_view.general.offline_mode_env_hint"
                } else {
                    "settings_view.general.offline_mode_hint"
                };
                let row = if forced.is_some() {
                    self.setting_row(
                        "settings_view.general.offline_mode",
                        hint_key,
                        switch_with(
                            &self.tokens,
                            "settings-offline-mode",
                            self.i18n.t("settings_view.general.offline_mode"),
                            effective,
                            SwitchOptions {
                                disabled: true,
                                ..SwitchOptions::default()
                            },
                        )
                        .into_any_element(),
                        cx,
                    )
                } else {
                    self.bool_row(
                        "settings_view.general.offline_mode",
                        hint_key,
                        effective,
                        |settings, enabled| settings.general.offline_mode = enabled,
                        cx,
                    )
                };
                self.settings_card("settings_view.general.offline_mode", "", vec![row])
            }
            SettingsSectionId::GeneralExternalConnectionUris => self.settings_card(
                "settings_view.general.connection_uri_integration",
                "settings_view.general.connection_uri_integration_hint",
                vec![self.bool_row(
                    "settings_view.general.external_connection_uris",
                    "settings_view.general.external_connection_uris_hint",
                    settings.general.external_connection_uris_enabled,
                    |settings, enabled| settings.general.external_connection_uris_enabled = enabled,
                    cx,
                )],
            ),
            SettingsSectionId::GeneralWindowBehavior => {
                let mut rows = Vec::new();
                if show_close_to_background {
                    let (label_key, hint_key) = close_to_background_label_keys();
                    rows.push(self.bool_row(
                        label_key,
                        hint_key,
                        settings.general.minimize_to_tray_on_close,
                        |settings, enabled| settings.general.minimize_to_tray_on_close = enabled,
                        cx,
                    ));
                }
                rows.push(self.bool_row(
                    "settings_view.general.wrap_tab_switching",
                    "settings_view.general.wrap_tab_switching_hint",
                    settings.general.wrap_tab_switching,
                    |settings, enabled| settings.general.wrap_tab_switching = enabled,
                    cx,
                ));
                self.settings_card(
                    "settings_view.general.window_behavior",
                    "settings_view.general.window_behavior_hint",
                    self.separated_settings_rows(rows),
                )
            }
            _ => div().into_any_element(),
        }
    }
}

fn close_to_background_label_keys() -> (&'static str, &'static str) {
    if cfg!(target_os = "macos") {
        (
            "settings_view.general.keep_running_on_close",
            "settings_view.general.keep_running_on_close_hint",
        )
    } else {
        (
            "settings_view.general.minimize_to_tray_on_close",
            "settings_view.general.minimize_to_tray_on_close_hint",
        )
    }
}
