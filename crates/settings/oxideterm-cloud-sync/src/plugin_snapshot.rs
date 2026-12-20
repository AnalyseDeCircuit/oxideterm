// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Only these allowlisted fields cross the plugin boundary. Keep the
//! persisted state and storage credentials out of the Host API crate.
use serde_json::{Value, json};

/// Removes operational errors and remote revisions from Cloud Sync history.
pub fn native_plugin_cloud_sync_history(history: &[crate::state::CloudSyncHistoryEntry]) -> Value {
    Value::Array(
        history
            .iter()
            .map(|entry| {
                json!({
                    "id": &entry.id,
                    "action": &entry.action,
                    "timestamp": &entry.timestamp,
                    "success": entry.success,
                    "summary": &entry.summary,
                })
            })
            .collect(),
    )
}

/// Projects Cloud Sync state through an explicit allowlist so remote locations,
/// credentials, error details, and synchronized content never reach plugins.
pub fn native_plugin_cloud_sync_summary(
    state: &crate::state::CloudSyncPersistedState,
    active_action: Option<&str>,
    progress: Option<&crate::progress::CloudSyncProgress>,
) -> Value {
    let progress = progress.map(|progress| {
        let percent =
            if progress.total.is_finite() && progress.current.is_finite() && progress.total > 0.0 {
                (progress.current / progress.total * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
        json!({
            "stage": native_plugin_cloud_sync_progress_stage(progress.stage),
            "percent": percent,
        })
    });

    json!({
        "autoUploadEnabled": state.settings.auto_upload_enabled,
        "backend": native_plugin_cloud_sync_backend(&state.settings.backend_type),
        "configured": native_plugin_cloud_sync_is_configured(state),
        "status": native_plugin_cloud_sync_status(&state.status),
        "activeAction": active_action,
        "progress": progress,
        "dirty": state.local_dirty,
        "conflict": matches!(state.status, crate::CloudSyncStatus::Conflict)
            || state.auto_upload_blocked_by_conflict
            || state.conflict_details.is_some(),
        "historyCount": state.sync_history.len(),
        "lastSuccessAt": state.last_sync_at,
    })
}

fn native_plugin_cloud_sync_is_configured(state: &crate::state::CloudSyncPersistedState) -> bool {
    use crate::{AuthMode, BackendType, secret_keys};

    let settings = &state.settings;
    let has_secret = |key: &str| state.secret_hints.get(key).copied().unwrap_or(false);
    let namespace_configured = !settings.namespace.trim().is_empty()
        || matches!(
            settings.backend_type,
            BackendType::S3 | BackendType::Git | BackendType::GithubGist | BackendType::GoogleDrive
        );
    let backend_configured = match settings.backend_type {
        BackendType::Webdav | BackendType::HttpJson => {
            let auth_configured = match settings.auth_mode {
                AuthMode::Bearer => has_secret(secret_keys::TOKEN),
                AuthMode::Basic => {
                    has_secret(secret_keys::BASIC_USERNAME)
                        && has_secret(secret_keys::BASIC_PASSWORD)
                }
                AuthMode::None => true,
            };
            !settings.endpoint.trim().is_empty() && auth_configured
        }
        BackendType::Dropbox => has_secret(secret_keys::TOKEN),
        BackendType::OneDrive => {
            !settings.microsoft_oauth_client_id.trim().is_empty()
                && has_secret(secret_keys::MICROSOFT_REFRESH_TOKEN)
        }
        BackendType::GoogleDrive => {
            !settings.google_oauth_client_id.trim().is_empty()
                && has_secret(secret_keys::GOOGLE_REFRESH_TOKEN)
        }
        BackendType::GithubGist => {
            !settings.git_repository.trim().is_empty() && has_secret(secret_keys::GIT_TOKEN)
        }
        BackendType::S3 => {
            !settings.endpoint.trim().is_empty()
                && !settings.s3_bucket.trim().is_empty()
                && !settings.s3_region.trim().is_empty()
                && has_secret(secret_keys::ACCESS_KEY_ID)
                && has_secret(secret_keys::SECRET_ACCESS_KEY)
        }
        BackendType::Git => {
            !settings.git_repository.trim().is_empty() && has_secret(secret_keys::GIT_TOKEN)
        }
    };

    namespace_configured && backend_configured && has_secret(secret_keys::SYNC_PASSWORD)
}

fn native_plugin_cloud_sync_backend(backend: &crate::BackendType) -> &'static str {
    use crate::BackendType;

    match backend {
        BackendType::Webdav => "webdav",
        BackendType::HttpJson => "http-json",
        BackendType::Dropbox => "dropbox",
        BackendType::OneDrive => "one-drive",
        BackendType::GoogleDrive => "google-drive",
        BackendType::GithubGist => "github-gist",
        BackendType::S3 => "s3",
        BackendType::Git => "git",
    }
}

fn native_plugin_cloud_sync_status(status: &crate::CloudSyncStatus) -> &'static str {
    use crate::CloudSyncStatus;

    match status {
        CloudSyncStatus::Idle => "idle",
        CloudSyncStatus::Uploading => "uploading",
        CloudSyncStatus::Checking => "checking",
        CloudSyncStatus::RemoteUpdate => "remote-update",
        CloudSyncStatus::Conflict => "conflict",
        CloudSyncStatus::Error => "error",
    }
}

fn native_plugin_cloud_sync_progress_stage(
    stage: crate::progress::CloudSyncProgressStage,
) -> &'static str {
    use crate::progress::CloudSyncProgressStage;

    match stage {
        CloudSyncProgressStage::FetchMetadata => "fetch-metadata",
        CloudSyncProgressStage::Preflight => "preflight",
        CloudSyncProgressStage::Exporting => "exporting",
        CloudSyncProgressStage::UploadingBlob => "uploading-blob",
        CloudSyncProgressStage::Downloading => "downloading",
        CloudSyncProgressStage::Validating => "validating",
        CloudSyncProgressStage::PreviewingImport => "previewing-import",
        CloudSyncProgressStage::Importing => "importing",
        CloudSyncProgressStage::CreatingBackup => "creating-backup",
        CloudSyncProgressStage::Done => "done",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cloud_sync_summary_exposes_status_without_private_configuration_or_content() {
        use crate::{
            AuthMode, CloudSyncStatus,
            progress::{CloudSyncProgress, CloudSyncProgressStage},
            secret_keys,
            state::{
                CloudSyncConflictDetails, CloudSyncHistoryEntry, CloudSyncHistorySummary,
                CloudSyncPersistedState, CloudSyncRollbackBackup,
            },
        };

        let mut state = CloudSyncPersistedState::default();
        state.settings.auth_mode = AuthMode::None;
        state.settings.auto_upload_enabled = true;
        state.settings.endpoint = "https://private-sync.example.test/secret-path".to_string();
        state.settings.namespace = "private-account/private-bucket".to_string();
        state
            .secret_hints
            .insert(secret_keys::SYNC_PASSWORD.to_string(), true);
        state.status = CloudSyncStatus::Conflict;
        state.local_dirty = true;
        state.last_sync_at = Some("2026-07-22T08:00:00Z".to_string());
        state.last_error = Some("private error detail with bearer-secret".to_string());
        state.last_known_remote_revision = Some("private-remote-revision".to_string());
        state.remote_device_id = Some("private-account-id".to_string());
        state.conflict_details = Some(CloudSyncConflictDetails {
            revision: Some("private-conflict-revision".to_string()),
            device_id: Some("private-conflict-device".to_string()),
            updated_at: Some("private-conflict-time".to_string()),
        });
        state.sync_history.push(CloudSyncHistoryEntry::new(
            "private-action-detail",
            CloudSyncHistorySummary::default(),
            false,
            Some("private-history-error".to_string()),
            Some("private-history-revision".to_string()),
        ));
        state.rollback_backups.push(CloudSyncRollbackBackup {
            id: "private-backup-id".to_string(),
            created_at: "private-backup-time".to_string(),
            source_revision: Some("private-backup-revision".to_string()),
            size_bytes: 12,
            bytes_base64: "private-snapshot-content".to_string(),
            file_path: None,
            metadata: None,
        });
        let progress = CloudSyncProgress {
            stage: CloudSyncProgressStage::UploadingBlob,
            current: 1.0,
            total: 4.0,
            message: Some("private-progress-message".to_string()),
        };

        let summary = native_plugin_cloud_sync_summary(&state, Some("upload"), Some(&progress));
        assert_eq!(summary["autoUploadEnabled"], true);
        assert_eq!(summary["configured"], true);
        assert_eq!(summary["status"], "conflict");
        assert_eq!(summary["progress"]["stage"], "uploading-blob");
        assert_eq!(summary["progress"]["percent"], 25.0);
        assert_eq!(summary["historyCount"], 1);
        assert_eq!(summary["lastSuccessAt"], "2026-07-22T08:00:00Z");

        let serialized = summary.to_string();
        for private_value in [
            "private-sync.example.test",
            "private-account/private-bucket",
            "bearer-secret",
            "private-remote-revision",
            "private-account-id",
            "private-conflict-revision",
            "private-history-error",
            "private-backup-id",
            "private-snapshot-content",
            "private-progress-message",
        ] {
            assert!(!serialized.contains(private_value));
        }
        for forbidden_key in [
            "endpoint",
            "namespace",
            "bucket",
            "account",
            "token",
            "password",
            "header",
            "error",
            "snapshot",
            "message",
        ] {
            assert!(!serialized.to_ascii_lowercase().contains(forbidden_key));
        }
    }
}
