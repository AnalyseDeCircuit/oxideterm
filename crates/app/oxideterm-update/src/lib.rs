// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Native updater compatibility layer.
//!
//! OxideTerm's Tauri build reads release manifests through
//! `tauri-plugin-updater`. The GPUI/native build cannot rely on that runtime,
//! so this crate owns the shared channel endpoints, manifest parsing, platform
//! package selection, version comparison, and package download plan. UI code
//! should only trigger these operations and render their results.

mod channel;
mod download;
mod history;
mod install;
mod integrity;
mod manifest;
mod platform;
mod portable_update_helper;
mod state;
mod version;
mod windows_update_helper;

pub use channel::{
    ATOMGIT_BETA_UPDATE_ENDPOINT, ATOMGIT_LATEST_RELEASE_API_URL, ATOMGIT_RELEASE_DOWNLOAD_PREFIX,
    BETA_UPDATE_ENDPOINT, GITHUB_RELEASE_DOWNLOAD_PREFIX, STABLE_UPDATE_ENDPOINT, UpdateEndpoint,
    endpoint_for_channel, rewrite_download_url_for_source,
};
pub use download::{
    DownloadProgress, NativeUpdateClient, NativeUpdateDownload, NativeUpdateError,
    NativeUpdateRequest, NativeUpdateStatus, prune_resumable_update_cache,
};
pub use history::{
    ATOMGIT_RELEASE_TAG_PREFIX, ATOMGIT_RELEASES_API_URL, DEFAULT_RELEASE_HISTORY_PAGE_SIZE,
    GITHUB_RELEASE_TAG_PREFIX, GITHUB_RELEASES_API_URL, ReleaseHistoryEntry, ReleaseHistoryPage,
};
pub use install::{
    InstallActionKind, InstallPackageKind, InstallStrategy, NativeInstallContext,
    NativeInstallDetail, NativeInstallOutcome, NativeInstallPlan, NativeInstallStatus,
    execute_install_plan, plan_native_install,
};
pub use manifest::{NativeUpdateAsset, NativeUpdateManifest, NativeUpdatePackage};
pub use platform::{InstallFlavor, PlatformTarget, current_platform_target};
pub use portable_update_helper::{
    PORTABLE_UPDATE_BACKUP_DIR, PORTABLE_UPDATE_HELPER_SUBCOMMAND,
    PORTABLE_UPDATE_MANIFEST_FILENAME, PORTABLE_UPDATE_STAGING_DIR, PortableUpdateHelperOptions,
    PortableUpdateManifest, apply_staged_portable_update, confirm_applied_portable_update,
    execute_portable_update, parse_portable_update_helper_options,
    portable_update_helper_arguments, portable_update_root, run_portable_update_helper,
};
pub use state::{
    NativeUpdateStage, PersistedUpdateState, ResumableUpdateStatus, TauriUpdaterEvent,
};
pub use version::{VersionOrdering, compare_versions, is_update_newer};
pub use windows_update_helper::{
    WINDOWS_UPDATE_HELPER_RELATIVE, WINDOWS_UPDATE_OLD_DIR, WINDOWS_UPDATE_STAGING_DIR,
    WindowsUpdateHelperOptions, apply_staged_windows_update, confirm_applied_windows_update,
    parse_windows_update_helper_options, run_windows_update_helper,
    windows_update_helper_arguments, windows_update_helper_path,
};
