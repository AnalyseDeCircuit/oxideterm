// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Quick-start guide copy model for Cloud Sync backends.

use oxideterm_cloud_sync::BackendType;
use oxideterm_gpui_settings_view::cloud_sync::guide::{self, GuideBackend};
pub use oxideterm_gpui_settings_view::cloud_sync::guide::{
    CLOUD_SYNC_GUIDE_STEP_KEYS, CloudSyncGuideExampleSpec, CloudSyncGuideSpec,
};

pub fn cloud_sync_guide_spec(backend_type: &BackendType) -> CloudSyncGuideSpec {
    guide::cloud_sync_guide_spec(&match backend_type {
        BackendType::Webdav => GuideBackend::Webdav,
        BackendType::HttpJson => GuideBackend::HttpJson,
        BackendType::Dropbox => GuideBackend::Dropbox,
        BackendType::OneDrive => GuideBackend::OneDrive,
        BackendType::GoogleDrive => GuideBackend::GoogleDrive,
        BackendType::GithubGist => GuideBackend::GithubGist,
        BackendType::Git => GuideBackend::Git,
        BackendType::S3 => GuideBackend::S3,
    })
}
