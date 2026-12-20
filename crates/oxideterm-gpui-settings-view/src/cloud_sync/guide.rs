// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Quick-start guide copy model for Cloud Sync backends.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GuideBackend {
    Webdav,
    HttpJson,
    Dropbox,
    OneDrive,
    GoogleDrive,
    GithubGist,
    Git,
    S3,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CloudSyncGuideSpec {
    pub title_key: &'static str,
    pub description_key: &'static str,
    pub examples: Vec<CloudSyncGuideExampleSpec>,
    pub warning_key: Option<&'static str>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CloudSyncGuideExampleSpec {
    pub label_key: &'static str,
    pub value_key: &'static str,
}

pub const CLOUD_SYNC_GUIDE_STEP_KEYS: &[&str] = &[
    "plugin.cloud_sync.guide.step_choose_backend",
    "plugin.cloud_sync.guide.step_fill_fields",
    "plugin.cloud_sync.guide.step_save",
    "plugin.cloud_sync.guide.step_check",
    "plugin.cloud_sync.guide.step_upload",
    "plugin.cloud_sync.guide.step_pull",
];

pub fn cloud_sync_guide_spec(backend_type: &GuideBackend) -> CloudSyncGuideSpec {
    match backend_type {
        GuideBackend::Webdav => CloudSyncGuideSpec {
            title_key: "plugin.cloud_sync.guide.webdav_title",
            description_key: "plugin.cloud_sync.guide.webdav_description",
            examples: vec![
                CloudSyncGuideExampleSpec {
                    label_key: "plugin.cloud_sync.settings.endpoint",
                    value_key: "plugin.cloud_sync.guide.webdav_example_endpoint",
                },
                CloudSyncGuideExampleSpec {
                    label_key: "plugin.cloud_sync.settings.namespace",
                    value_key: "plugin.cloud_sync.guide.webdav_example_namespace",
                },
                CloudSyncGuideExampleSpec {
                    label_key: "plugin.cloud_sync.settings.basic_username",
                    value_key: "plugin.cloud_sync.guide.webdav_example_username",
                },
                CloudSyncGuideExampleSpec {
                    label_key: "plugin.cloud_sync.settings.basic_password",
                    value_key: "plugin.cloud_sync.guide.webdav_example_password",
                },
            ],
            warning_key: Some("plugin.cloud_sync.guide.webdav_duplicate_warning"),
        },
        GuideBackend::HttpJson => CloudSyncGuideSpec {
            title_key: "plugin.cloud_sync.guide.http_json_title",
            description_key: "plugin.cloud_sync.guide.http_json_description",
            examples: vec![
                CloudSyncGuideExampleSpec {
                    label_key: "plugin.cloud_sync.settings.endpoint",
                    value_key: "plugin.cloud_sync.guide.http_json_example_endpoint",
                },
                CloudSyncGuideExampleSpec {
                    label_key: "plugin.cloud_sync.settings.namespace",
                    value_key: "plugin.cloud_sync.guide.http_json_example_namespace",
                },
            ],
            warning_key: None,
        },
        GuideBackend::Dropbox => backend_notes_spec(
            "plugin.cloud_sync.backend.dropbox",
            "plugin.cloud_sync.notes.backend_dropbox",
        ),
        GuideBackend::OneDrive => CloudSyncGuideSpec {
            title_key: "plugin.cloud_sync.guide.onedrive_title",
            description_key: "plugin.cloud_sync.guide.onedrive_description",
            examples: vec![
                CloudSyncGuideExampleSpec {
                    label_key: "plugin.cloud_sync.guide.onedrive_example_account_type_label",
                    value_key: "plugin.cloud_sync.guide.onedrive_example_account_type",
                },
                CloudSyncGuideExampleSpec {
                    label_key: "plugin.cloud_sync.guide.onedrive_example_permission_label",
                    value_key: "plugin.cloud_sync.guide.onedrive_example_permission",
                },
                CloudSyncGuideExampleSpec {
                    label_key: "plugin.cloud_sync.guide.onedrive_example_public_client_label",
                    value_key: "plugin.cloud_sync.guide.onedrive_example_public_client",
                },
                CloudSyncGuideExampleSpec {
                    label_key: "plugin.cloud_sync.guide.onedrive_example_storage_label",
                    value_key: "plugin.cloud_sync.guide.onedrive_example_storage",
                },
            ],
            warning_key: Some("plugin.cloud_sync.guide.onedrive_permission_warning"),
        },
        GuideBackend::GoogleDrive => CloudSyncGuideSpec {
            title_key: "plugin.cloud_sync.guide.google_drive_title",
            description_key: "plugin.cloud_sync.guide.google_drive_description",
            examples: vec![
                CloudSyncGuideExampleSpec {
                    label_key: "plugin.cloud_sync.guide.google_drive_example_client_type_label",
                    value_key: "plugin.cloud_sync.guide.google_drive_example_client_type",
                },
                CloudSyncGuideExampleSpec {
                    label_key: "plugin.cloud_sync.guide.google_drive_example_scope_label",
                    value_key: "plugin.cloud_sync.guide.google_drive_example_scope",
                },
                CloudSyncGuideExampleSpec {
                    label_key: "plugin.cloud_sync.guide.google_drive_example_api_label",
                    value_key: "plugin.cloud_sync.guide.google_drive_example_api",
                },
                CloudSyncGuideExampleSpec {
                    label_key: "plugin.cloud_sync.guide.google_drive_example_storage_label",
                    value_key: "plugin.cloud_sync.guide.google_drive_example_storage",
                },
            ],
            warning_key: Some("plugin.cloud_sync.guide.google_drive_permission_warning"),
        },
        GuideBackend::GithubGist => backend_notes_spec(
            "plugin.cloud_sync.backend.github_gist",
            "plugin.cloud_sync.notes.backend_github_gist",
        ),
        GuideBackend::Git => backend_notes_spec(
            "plugin.cloud_sync.backend.git",
            "plugin.cloud_sync.notes.backend_git",
        ),
        GuideBackend::S3 => backend_notes_spec(
            "plugin.cloud_sync.backend.s3",
            "plugin.cloud_sync.notes.backend_s3",
        ),
    }
}

fn backend_notes_spec(
    title_key: &'static str,
    description_key: &'static str,
) -> CloudSyncGuideSpec {
    CloudSyncGuideSpec {
        title_key,
        description_key,
        examples: Vec::new(),
        warning_key: None,
    }
}
