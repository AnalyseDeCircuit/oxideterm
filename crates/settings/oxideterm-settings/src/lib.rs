// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

mod background_images;
mod host_tool_preferences;
mod model;
mod normalize;
mod oxide_snapshot;
mod session_log_template;
#[cfg(not(target_family = "wasm"))]
mod store;

pub use background_images::{
    background_images_directory, clear_background_images, ensure_bundled_background_image,
    import_background_images, import_background_pack, is_managed_background_image,
    is_supported_background_image, list_background_images, remove_background_image,
};
pub use host_tool_preferences::*;
pub use model::*;
pub use normalize::{SanitizedSettings, sanitize_settings_value};
pub use oxide_snapshot::{
    ALL_OXIDE_SETTINGS_SECTIONS, DEFAULT_OXIDE_SETTINGS_SECTIONS, OXIDE_SETTINGS_FORMAT,
    OXIDE_SETTINGS_VERSION, OxideSettingsMerge, export_oxide_settings_snapshot_json,
    merge_oxide_settings_snapshot, migrate_legacy_theme_selection, oxide_settings_section,
};
#[cfg(not(target_family = "wasm"))]
pub use oxideterm_portable_runtime as portable_runtime;
pub use session_log_template::*;
#[cfg(not(target_family = "wasm"))]
pub use store::{
    DataDirectoryCheck, DataDirectoryInfo, DiscoverySaveOutcome, DiscoverySecretBinding,
    SETTINGS_FILENAME, SettingsLoadResult, SettingsSaveResult, SettingsStore,
    SettingsStoreCheckpoint, check_data_directory, data_directory_info, default_settings_path,
    reset_data_directory, save_settings_to_path, set_data_directory,
};
