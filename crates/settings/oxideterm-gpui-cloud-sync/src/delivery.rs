// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Cloud Sync operation delivery adapters.
//!
//! Workers translate service results, rollback backups, and keychain hints
//! into messages consumed by the panel controller.

use std::{
    collections::BTreeMap,
    fmt,
    time::{Duration, Instant},
};

use chrono::Utc;
use oxideterm_cloud_sync::{
    CloudSyncSettings, StructuredSectionRevisions,
    backend::{CloudSyncBackend, GithubDeviceTokenPoll, MicrosoftDeviceTokenPoll},
    operation::{
        ApplyLegacyPreviewOutcome, ApplyStructuredPreviewOutcome, CloudSyncOperationService,
        LegacyPreview, StructuredPreview, UploadOptions, UploadOutcome,
    },
    progress::{CloudSyncProgress, CloudSyncProgressSink, CloudSyncProgressStage},
    secret_keys,
    secrets::{
        CloudSyncKeychainSecretProvider, CloudSyncSecretValue, SecretReadMode, get_action_secrets,
    },
    state::{CloudSyncRollbackBackup, CloudSyncRollbackBackupMetadata},
};
use oxideterm_connections::{
    ConnectionStore,
    oxide_file::{
        ImportConflictStrategy, OxideExportOptions, OxideForwardRecord,
        preview_oxide_import_with_progress,
    },
};
use oxideterm_forwarding::{ForwardType, ForwardingRegistry};
use oxideterm_settings::SettingsStore;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use zeroize::Zeroizing;

use crate::{
    CloudSyncPendingPreview, CloudSyncPreviewSelection, CloudSyncPreviewSource,
    cloud_sync_apply_total_units, non_empty_secret,
};

pub struct CausalPreview {
    pub(crate) prepared: oxideterm_cloud_sync::operation::PreparedSync,
    pub(crate) summary: oxideterm_cloud_sync::operation::SyncPlanSummary,
    pub(crate) previews: Vec<oxideterm_cloud_sync::operation::SyncConflictPreview>,
}

impl fmt::Debug for CausalPreview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CausalPreview").finish_non_exhaustive()
    }
}

impl CausalPreview {
    pub(crate) fn build(
        prepared: oxideterm_cloud_sync::operation::PreparedSync,
    ) -> anyhow::Result<Self> {
        let (summary, previews) = prepared.preview()?;
        Ok(Self {
            prepared,
            summary,
            previews,
        })
    }
}

#[derive(Debug)]
pub enum CloudSyncDelivery {
    CausalPrepared {
        action: CloudSyncActionResult<CausalPreview>,
        automatic: bool,
    },
    CausalPlanned(Result<Box<oxideterm_cloud_sync::operation::SyncApplyPlan>, String>),
    CausalFinished(CloudSyncActionResult<oxideterm_cloud_sync::operation::SyncOutcome>),
    Progress(CloudSyncProgress),
    RollbackBackupCreated(CloudSyncRollbackBackup),
    CheckFinished(CloudSyncActionResult<Option<oxideterm_cloud_sync::backend::RemoteMetadata>>),
    UploadFinished {
        action: CloudSyncUploadActionResult,
        automatic: bool,
    },
    UploadPreviewFinished(CloudSyncActionResult<CloudSyncPendingPreview>),
    PullPreviewFinished(CloudSyncActionResult<CloudSyncPendingPreview>),
    RestoreBackupPreviewFinished(CloudSyncActionResult<CloudSyncPendingPreview>),
    ApplyPreviewFinished(CloudSyncActionResult<CloudSyncApplyUiOutcome>),
    GithubOauthCode(CloudSyncOauthDevicePrompt),
    GithubOauthFinished(CloudSyncActionResult<()>),
    MicrosoftOauthCode(CloudSyncOauthDevicePrompt),
    MicrosoftOauthFinished(CloudSyncActionResult<()>),
    GoogleOauthUrl(CloudSyncOauthBrowserPrompt),
    GoogleOauthFinished(CloudSyncActionResult<()>),
}

pub async fn deliver_causal_sync(
    tx: impl CloudSyncDeliverySink,
    service: CloudSyncOperationService,
    mut connections: ConnectionStore,
    forwards: ForwardingRegistry,
    mut settings_store: SettingsStore,
    settings: CloudSyncSettings,
    hints: BTreeMap<String, bool>,
    scope: oxideterm_cloud_sync::SyncScope,
    filter: oxideterm_cloud_sync::operation::StructuredUploadItemFilter,
    automatic: bool,
    changing_password: bool,
    direction: oxideterm_cloud_sync::operation::SyncDirection,
) {
    let mut provider = CloudSyncKeychainSecretProvider::new(hints);
    let result = service
        .prepare_sync_with_direction(
            &mut connections,
            &forwards,
            &mut settings_store,
            &settings,
            &mut provider,
            scope,
            filter,
            // The GUI offers directional previews, so it needs the complete remote view.
            oxideterm_cloud_sync::operation::SyncDirection::Download,
        )
        .await
        .and_then(|mut prepared| {
            use oxideterm_cloud_sync::operation::SyncDirection;
            prepared.set_direction(if !changing_password && !prepared.has_remote() {
                SyncDirection::Upload
            } else if !changing_password && prepared.first_sync() {
                SyncDirection::Download
            } else {
                direction
            });
            CausalPreview::build(prepared)
        })
        .map_err(|error| error.to_string());
    let _ = tx.send(CloudSyncDelivery::CausalPrepared {
        action: CloudSyncActionResult {
            result,
            secret_hints: provider.hints().clone(),
        },
        automatic,
    });
}

/// Sends Cloud Sync worker results without prescribing how the UI is woken.
///
/// The GPUI app implements this trait with an active-delivery sender so worker
/// completion wakes the owning Entity immediately. Tests and non-GPUI callers
/// may continue to use a standard channel.
pub trait CloudSyncDeliverySink: Clone + Send + Sync + 'static {
    fn send(&self, delivery: CloudSyncDelivery) -> Result<(), Box<CloudSyncDelivery>>;
}

impl CloudSyncDeliverySink for std::sync::mpsc::Sender<CloudSyncDelivery> {
    fn send(&self, delivery: CloudSyncDelivery) -> Result<(), Box<CloudSyncDelivery>> {
        std::sync::mpsc::Sender::send(self, delivery).map_err(|error| Box::new(error.0))
    }
}

#[derive(Debug)]
pub struct CloudSyncActionResult<T> {
    pub result: Result<T, String>,
    pub secret_hints: BTreeMap<String, bool>,
}

#[derive(Debug)]
pub struct CloudSyncOauthDevicePrompt {
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
}

#[derive(Debug)]
pub struct CloudSyncOauthBrowserPrompt {
    pub authorization_url: String,
    pub expires_in: u64,
}

#[derive(Debug)]
pub struct CloudSyncUploadActionResult {
    pub result: Result<UploadOutcome, String>,
    pub remote_metadata: Option<oxideterm_cloud_sync::backend::RemoteMetadata>,
    pub revision_sequence_consumed: Option<u64>,
    pub secret_hints: BTreeMap<String, bool>,
}

pub struct CloudSyncApplyUiOutcome {
    pub connection_store: ConnectionStore,
    pub settings_store: SettingsStore,
    pub outcome: CloudSyncApplyOutcome,
    pub legacy_import_audit: Option<PendingLegacyImportAudit>,
}

pub struct PendingLegacyImportAudit(Option<oxideterm_audit::AuditOperation>);

impl PendingLegacyImportAudit {
    pub fn finish(mut self, summary: &str, outcome: oxideterm_audit::AuditOutcome) {
        if let Some(mut audit) = self.0.take() {
            audit.summary(summary);
            audit.finish(
                outcome,
                oxideterm_audit::AuditEvidence::Protocol,
                None,
                None,
            );
        }
    }
}

impl Drop for PendingLegacyImportAudit {
    fn drop(&mut self) {
        if let Some(audit) = self.0.take() {
            audit.finish(
                oxideterm_audit::AuditOutcome::Partial,
                oxideterm_audit::AuditEvidence::Lifecycle,
                None,
                None,
            );
        }
    }
}

impl std::fmt::Debug for CloudSyncApplyUiOutcome {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CloudSyncApplyUiOutcome")
            .field("outcome", &self.outcome)
            .field("legacy_import_audit", &self.legacy_import_audit.is_some())
            .finish()
    }
}

#[derive(Debug)]
pub enum CloudSyncApplyOutcome {
    Structured(ApplyStructuredPreviewOutcome),
    Legacy {
        preview: LegacyPreview,
        source: CloudSyncPreviewSource,
        selection: CloudSyncPreviewSelection,
        outcome: ApplyLegacyPreviewOutcome,
    },
}

pub async fn deliver_cloud_sync_check(
    tx: impl CloudSyncDeliverySink,
    service: CloudSyncOperationService,
    settings: CloudSyncSettings,
    hints: BTreeMap<String, bool>,
    skip_if_busy: bool,
) {
    let mut provider = CloudSyncKeychainSecretProvider::new(hints);
    let progress_tx = tx.clone();
    let mut progress = move |progress| {
        let _ = progress_tx.send(CloudSyncDelivery::Progress(progress));
    };
    let result = service
        .check_remote(
            &settings,
            &mut provider,
            skip_if_busy,
            false,
            Some(&mut progress),
        )
        .await
        .map_err(|error| error.to_string());
    send_action_result(tx, CloudSyncDelivery::CheckFinished, result, &provider);
}

pub async fn deliver_cloud_sync_github_oauth(
    tx: impl CloudSyncDeliverySink,
    client_id: String,
    hints: BTreeMap<String, bool>,
) {
    let mut provider = CloudSyncKeychainSecretProvider::new(hints);
    let backend = CloudSyncBackend::new();
    let result = async {
        let device = backend.start_github_device_flow(&client_id).await?;
        let _ = tx.send(CloudSyncDelivery::GithubOauthCode(
            CloudSyncOauthDevicePrompt {
                user_code: device.user_code.clone(),
                verification_uri: device.verification_uri.clone(),
                expires_in: device.expires_in,
            },
        ));
        let deadline = Instant::now() + Duration::from_secs(device.expires_in);
        let mut interval = device.interval.max(1);
        loop {
            if Instant::now() >= deadline {
                anyhow::bail!("github_oauth_expired: GitHub device code expired");
            }
            tokio::time::sleep(Duration::from_secs(interval)).await;
            match backend
                .poll_github_device_flow(&client_id, &device.device_code, interval)
                .await?
            {
                GithubDeviceTokenPoll::Pending { interval: next } => {
                    interval = next.max(1);
                }
                GithubDeviceTokenPoll::SlowDown { interval: next } => {
                    interval = next.max(1);
                }
                GithubDeviceTokenPoll::Token { access_token } => {
                    // Store the zeroizing OAuth token at the keychain boundary;
                    // never echo it back to the UI or progress messages.
                    provider.store_secret(secret_keys::GIT_TOKEN, Some(access_token.as_str()))?;
                    return Ok(());
                }
            }
        }
    }
    .await
    .map_err(|error: anyhow::Error| error.to_string());
    send_action_result(
        tx,
        CloudSyncDelivery::GithubOauthFinished,
        result,
        &provider,
    );
}

pub async fn deliver_cloud_sync_microsoft_oauth(
    tx: impl CloudSyncDeliverySink,
    client_id: String,
    hints: BTreeMap<String, bool>,
) {
    let mut provider = CloudSyncKeychainSecretProvider::new(hints);
    let backend = CloudSyncBackend::new();
    let result = async {
        let device = backend.start_microsoft_device_flow(&client_id).await?;
        let _ = tx.send(CloudSyncDelivery::MicrosoftOauthCode(
            CloudSyncOauthDevicePrompt {
                user_code: device.user_code.clone(),
                verification_uri: device.verification_uri.clone(),
                expires_in: device.expires_in,
            },
        ));
        let deadline = Instant::now() + Duration::from_secs(device.expires_in);
        let mut interval = device.interval.max(1);
        loop {
            if Instant::now() >= deadline {
                anyhow::bail!("microsoft_oauth_expired: Microsoft device code expired");
            }
            tokio::time::sleep(Duration::from_secs(interval)).await;
            match backend
                .poll_microsoft_device_flow(&client_id, &device.device_code, interval)
                .await?
            {
                MicrosoftDeviceTokenPoll::Pending { interval: next } => {
                    interval = next.max(1);
                }
                MicrosoftDeviceTokenPoll::SlowDown { interval: next } => {
                    interval = next.max(1);
                }
                MicrosoftDeviceTokenPoll::Token {
                    access_token,
                    refresh_token,
                } => {
                    // Store Microsoft OAuth tokens at the keychain boundary;
                    // neither token is displayed or copied into UI state.
                    provider.store_secret(secret_keys::TOKEN, Some(access_token.as_str()))?;
                    provider.store_secret(
                        secret_keys::MICROSOFT_REFRESH_TOKEN,
                        Some(refresh_token.as_str()),
                    )?;
                    return Ok(());
                }
            }
        }
    }
    .await
    .map_err(|error: anyhow::Error| error.to_string());
    send_action_result(
        tx,
        CloudSyncDelivery::MicrosoftOauthFinished,
        result,
        &provider,
    );
}

pub async fn deliver_cloud_sync_google_oauth(
    tx: impl CloudSyncDeliverySink,
    client_id: String,
    hints: BTreeMap<String, bool>,
) {
    let mut provider = CloudSyncKeychainSecretProvider::new(hints);
    let backend = CloudSyncBackend::new();
    let result = async {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(|error| {
            anyhow::anyhow!(
                "google_oauth_redirect_failed: failed to start local OAuth listener: {error}"
            )
        })?;
        let local_addr = listener.local_addr().map_err(|error| {
            anyhow::anyhow!(
                "google_oauth_redirect_failed: failed to read local OAuth listener address: {error}"
            )
        })?;
        let redirect_uri = format!(
            "http://127.0.0.1:{}/oauth/google/callback",
            local_addr.port()
        );
        let flow = backend.start_google_oauth_flow(&client_id, &redirect_uri)?;
        let _ = tx.send(CloudSyncDelivery::GoogleOauthUrl(
            CloudSyncOauthBrowserPrompt {
                authorization_url: flow.authorization_url.clone(),
                expires_in: 300,
            },
        ));
        let callback = tokio::time::timeout(Duration::from_secs(300), async {
            let (mut stream, _) = listener.accept().await.map_err(|error| {
                anyhow::anyhow!(
                    "google_oauth_redirect_failed: failed to accept OAuth redirect: {error}"
                )
            })?;
            // The localhost redirect contains a short-lived OAuth code. Keep
            // the raw request buffer zeroized after parsing so the browser
            // handoff has the same transient secret boundary as keychain reads.
            let mut buffer = Zeroizing::new(vec![0u8; 8192]);
            let bytes_read = stream.read(&mut buffer[..]).await.map_err(|error| {
                anyhow::anyhow!(
                    "google_oauth_redirect_failed: failed to read OAuth redirect: {error}"
                )
            })?;
            let request = String::from_utf8_lossy(&buffer[..bytes_read]);
            let callback = parse_google_oauth_callback(&request)?;
            let callback_success = callback.error.is_none()
                && callback.state.as_deref() == Some(flow.state.as_str())
                && callback
                    .code
                    .as_ref()
                    .is_some_and(|code| !code.trim().is_empty());
            // The browser only needs an acknowledgement; the authorization
            // code itself stays inside this background task until exchange.
            write_google_oauth_callback_response(&mut stream, callback_success).await?;
            Ok::<_, anyhow::Error>(callback)
        })
        .await
        .map_err(|_| anyhow::anyhow!("google_oauth_timeout: Google OAuth login timed out"))??;

        if callback.state.as_deref() != Some(flow.state.as_str()) {
            anyhow::bail!("google_oauth_invalid_state: Google OAuth state did not match");
        }
        if let Some(error) = callback.error.as_deref() {
            return Err(google_oauth_callback_error(
                error,
                callback.error_description.as_deref(),
            ));
        }
        let code = callback.code.as_ref().ok_or_else(|| {
            anyhow::anyhow!(
                "google_oauth_empty_response: Google did not return an authorization code"
            )
        })?;
        let tokens = backend
            .exchange_google_authorization_code(
                &client_id,
                code.as_str(),
                flow.code_verifier.as_str(),
                &redirect_uri,
            )
            .await?;
        provider.store_secret(secret_keys::TOKEN, Some(tokens.access_token.as_str()))?;
        if let Some(refresh_token) = tokens.refresh_token.as_ref() {
            provider.store_secret(
                secret_keys::GOOGLE_REFRESH_TOKEN,
                Some(refresh_token.as_str()),
            )?;
        }
        Ok(())
    }
    .await
    .map_err(|error: anyhow::Error| error.to_string());
    send_action_result(
        tx,
        CloudSyncDelivery::GoogleOauthFinished,
        result,
        &provider,
    );
}

#[allow(clippy::too_many_arguments)]
pub async fn deliver_cloud_sync_upload(
    tx: impl CloudSyncDeliverySink,
    service: CloudSyncOperationService,
    connection_store: ConnectionStore,
    forwarding_registry: ForwardingRegistry,
    settings_store: SettingsStore,
    settings: CloudSyncSettings,
    hints: BTreeMap<String, bool>,
    options: UploadOptions,
    automatic: bool,
) {
    let mut audit = oxideterm_audit::AuditOperation::begin(
        oxideterm_audit::AuditCategory::Configuration,
        "cloud_sync_upload",
        None,
        None,
    );
    audit.summary(&format!(
        "provider={:?},automatic={automatic},direction=upload",
        settings.backend_type
    ));
    let mut provider = CloudSyncKeychainSecretProvider::new(hints);
    let progress_tx = tx.clone();
    let mut progress = move |progress| {
        let _ = progress_tx.send(CloudSyncDelivery::Progress(progress));
    };
    let (result, remote_metadata, revision_sequence_consumed) = match service
        .upload_now(
            &connection_store,
            &forwarding_registry,
            &settings_store,
            &settings,
            &mut provider,
            options,
            Some(&mut progress),
        )
        .await
    {
        Ok(Some(outcome)) => (Ok(outcome), None, None),
        Ok(None) => {
            audit.finish(
                oxideterm_audit::AuditOutcome::Unchanged,
                oxideterm_audit::AuditEvidence::Protocol,
                None,
                None,
            );
            return;
        }
        Err(error) => (
            Err(error.to_string()),
            error.remote_metadata.map(|metadata| *metadata),
            error.revision_sequence_consumed,
        ),
    };
    if let Ok(outcome) = &result {
        let scope = &outcome.local_snapshot.scope;
        let selected_kinds = [
            scope.sync_connections,
            scope.sync_forwards,
            scope.sync_quick_commands,
            scope.sync_serial_profiles,
            scope.sync_container_profiles,
            scope.sync_ble_profiles,
            scope.sync_telnet_profiles,
            scope.sync_mosh_profiles,
            scope.sync_et_profiles,
            scope.sync_remote_desktop_profiles,
            scope.sync_app_settings,
            scope.sync_plugin_settings,
        ]
        .into_iter()
        .filter(|selected| *selected)
        .count();
        audit.summary(&format!("provider={:?},automatic={automatic},direction=upload,scope_kinds={selected_kinds},sensitive_credentials={}", settings.backend_type, scope.sync_sensitive_credentials));
    }
    audit.finish(
        if result.is_ok() {
            oxideterm_audit::AuditOutcome::Succeeded
        } else if revision_sequence_consumed.is_some() {
            oxideterm_audit::AuditOutcome::Unknown
        } else {
            oxideterm_audit::AuditOutcome::Failed
        },
        oxideterm_audit::AuditEvidence::Protocol,
        None,
        None,
    );
    let _ = tx.send(CloudSyncDelivery::UploadFinished {
        action: CloudSyncUploadActionResult {
            result,
            remote_metadata,
            revision_sequence_consumed,
            secret_hints: provider.hints().clone(),
        },
        automatic,
    });
}

pub async fn deliver_cloud_sync_upload_preview(
    tx: impl CloudSyncDeliverySink,
    service: CloudSyncOperationService,
    connection_store: ConnectionStore,
    settings: CloudSyncSettings,
    hints: BTreeMap<String, bool>,
    previous_remote_sections: Option<StructuredSectionRevisions>,
) {
    let mut provider = CloudSyncKeychainSecretProvider::new(hints);
    let progress_tx = tx.clone();
    let mut progress = move |progress| {
        let _ = progress_tx.send(CloudSyncDelivery::Progress(progress));
    };
    let result = match service
        .pull_structured_preview(
            &connection_store,
            &settings,
            &mut provider,
            previous_remote_sections.as_ref(),
            Some(&mut progress),
        )
        .await
    {
        Ok(Some(preview)) => Ok(CloudSyncPendingPreview::Structured(preview)),
        Ok(None) => service
            .pull_legacy_preview(
                &connection_store,
                &settings,
                &mut provider,
                settings.default_conflict_strategy.clone(),
                Some(&mut progress),
            )
            .await
            .map(|preview| CloudSyncPendingPreview::Legacy {
                preview,
                source: CloudSyncPreviewSource::Remote,
            }),
        Err(error) => Err(error),
    }
    .map_err(|error| error.to_string());
    send_action_result(
        tx,
        CloudSyncDelivery::UploadPreviewFinished,
        result,
        &provider,
    );
}

pub async fn deliver_cloud_sync_pull_preview(
    tx: impl CloudSyncDeliverySink,
    service: CloudSyncOperationService,
    connection_store: ConnectionStore,
    settings: CloudSyncSettings,
    hints: BTreeMap<String, bool>,
    previous_remote_sections: Option<StructuredSectionRevisions>,
) {
    let mut audit = oxideterm_audit::AuditOperation::begin(
        oxideterm_audit::AuditCategory::Configuration,
        "cloud_sync_download",
        None,
        None,
    );
    audit.summary(&format!(
        "provider={:?},direction=download",
        settings.backend_type
    ));
    let mut provider = CloudSyncKeychainSecretProvider::new(hints);
    let progress_tx = tx.clone();
    let mut progress = move |progress| {
        let _ = progress_tx.send(CloudSyncDelivery::Progress(progress));
    };
    let result = match service
        .pull_structured_preview(
            &connection_store,
            &settings,
            &mut provider,
            previous_remote_sections.as_ref(),
            Some(&mut progress),
        )
        .await
    {
        Ok(Some(preview)) => Ok(CloudSyncPendingPreview::Structured(preview)),
        Ok(None) => service
            .pull_legacy_preview(
                &connection_store,
                &settings,
                &mut provider,
                settings.default_conflict_strategy.clone(),
                Some(&mut progress),
            )
            .await
            .map(|preview| CloudSyncPendingPreview::Legacy {
                preview,
                source: CloudSyncPreviewSource::Remote,
            }),
        Err(error) => Err(error),
    }
    .map_err(|error| error.to_string());
    audit.finish(
        if result.is_ok() {
            oxideterm_audit::AuditOutcome::Succeeded
        } else {
            oxideterm_audit::AuditOutcome::Failed
        },
        oxideterm_audit::AuditEvidence::Protocol,
        None,
        None,
    );
    send_action_result(
        tx,
        CloudSyncDelivery::PullPreviewFinished,
        result,
        &provider,
    );
}

pub async fn deliver_cloud_sync_restore_backup_preview(
    tx: impl CloudSyncDeliverySink,
    connection_store: ConnectionStore,
    settings: CloudSyncSettings,
    hints: BTreeMap<String, bool>,
    backup: CloudSyncRollbackBackup,
) {
    let mut provider = CloudSyncKeychainSecretProvider::new(hints);
    let progress_tx = tx.clone();
    let mut progress = move |progress| {
        let _ = progress_tx.send(CloudSyncDelivery::Progress(progress));
    };
    progress(CloudSyncProgress {
        stage: CloudSyncProgressStage::Validating,
        current: 1.0,
        total: 2.0,
        message: None,
    });
    let result = match get_action_secrets(&settings, &mut provider, true, SecretReadMode::Prompt) {
        Ok(secrets) => {
            let password = secrets.sync_password.unwrap_or_default();
            if non_empty_secret(&password).is_none() {
                Err("missing_sync_password: cloud sync password is required".to_string())
            } else {
                preview_cloud_sync_rollback_backup(
                    &connection_store,
                    backup.clone(),
                    &password,
                    Some(&mut progress),
                )
                .map(|preview| CloudSyncPendingPreview::Legacy {
                    preview,
                    source: CloudSyncPreviewSource::Backup {
                        id: backup.id,
                        created_at: backup.created_at,
                    },
                })
                .map_err(|error| error.to_string())
            }
        }
        Err(error) => Err(error.to_string()),
    };
    progress(CloudSyncProgress {
        stage: CloudSyncProgressStage::Done,
        current: 2.0,
        total: 2.0,
        message: None,
    });
    send_action_result(
        tx,
        CloudSyncDelivery::RestoreBackupPreviewFinished,
        result,
        &provider,
    );
}

#[allow(clippy::too_many_arguments)]
pub async fn deliver_cloud_sync_apply_preview(
    tx: impl CloudSyncDeliverySink,
    service: CloudSyncOperationService,
    mut connection_store: ConnectionStore,
    forwarding_registry: ForwardingRegistry,
    mut settings_store: SettingsStore,
    settings: CloudSyncSettings,
    hints: BTreeMap<String, bool>,
    source_revision: Option<String>,
    preview: std::sync::Arc<CloudSyncPendingPreview>,
    selection: CloudSyncPreviewSelection,
    create_rollback_backup: bool,
) {
    let mut legacy_import_audit = match preview.as_ref() {
        CloudSyncPendingPreview::Legacy {
            source: CloudSyncPreviewSource::Backup { .. },
            ..
        } => {
            let mut audit = oxideterm_audit::AuditOperation::begin(
                oxideterm_audit::AuditCategory::Configuration,
                "backup_restore",
                None,
                Some("cloud_sync_rollback"),
            );
            audit.summary("mode=legacy_backup");
            Some(audit)
        }
        CloudSyncPendingPreview::Legacy {
            source: CloudSyncPreviewSource::LocalFile,
            ..
        } => {
            let mut audit = oxideterm_audit::AuditOperation::begin(
                oxideterm_audit::AuditCategory::Configuration,
                "cloud_sync_local_import",
                None,
                Some("oxide_file"),
            );
            audit.summary("mode=legacy_local_file,direction=import");
            Some(audit)
        }
        _ => None,
    };
    let apply_total_units =
        cloud_sync_apply_total_units(&preview, &selection, create_rollback_backup);
    let mut provider = CloudSyncKeychainSecretProvider::new(hints);
    let progress_tx = tx.clone();
    let progress = move |progress| {
        let _ = progress_tx.send(CloudSyncDelivery::Progress(progress));
    };
    let Some(sync_password) = read_apply_sync_password(
        &tx,
        &settings,
        &mut provider,
        &preview,
        &selection,
        create_rollback_backup,
    ) else {
        if let Some(audit) = legacy_import_audit.take() {
            audit.finish(
                oxideterm_audit::AuditOutcome::Failed,
                oxideterm_audit::AuditEvidence::Protocol,
                None,
                None,
            );
        }
        return;
    };
    if create_rollback_backup {
        progress(CloudSyncProgress {
            stage: CloudSyncProgressStage::CreatingBackup,
            current: 0.1,
            total: apply_total_units,
            message: None,
        });
        match create_cloud_sync_rollback_backup(
            &connection_store,
            &forwarding_registry,
            &settings_store,
            source_revision,
            sync_password.as_ref().map(|password| password.as_str()),
        ) {
            Ok(Some(backup)) => {
                let _ = tx.send(CloudSyncDelivery::RollbackBackupCreated(backup));
            }
            Ok(None) => {}
            Err(error) => {
                if let Some(audit) = legacy_import_audit.take() {
                    audit.finish(
                        oxideterm_audit::AuditOutcome::Failed,
                        oxideterm_audit::AuditEvidence::Protocol,
                        None,
                        None,
                    );
                }
                send_action_result(
                    tx,
                    CloudSyncDelivery::ApplyPreviewFinished,
                    Err(error.to_string()),
                    &provider,
                );
                return;
            }
        }
        progress(CloudSyncProgress {
            stage: CloudSyncProgressStage::CreatingBackup,
            current: 1.0,
            total: apply_total_units,
            message: None,
        });
    }
    let mut apply_progress = |update: CloudSyncProgress| {
        let offset = if create_rollback_backup { 1.0 } else { 0.0 };
        progress(CloudSyncProgress {
            stage: update.stage,
            current: (offset + update.current).min(apply_total_units),
            total: apply_total_units,
            message: update.message,
        });
    };
    // The UI retains the original for retries; only the worker mutates the working records.
    let result = match std::sync::Arc::unwrap_or_clone(preview) {
        CloudSyncPendingPreview::Structured(mut preview) => {
            let structured_selection = selection.structured_selection(&preview);
            filter_structured_preview_for_selection(&mut preview, &selection);
            service
                .apply_structured_preview(
                    &mut connection_store,
                    &forwarding_registry,
                    &mut settings_store,
                    &settings,
                    preview,
                    structured_selection,
                    selection.conflict_strategy.clone(),
                    sync_password.as_ref().map(|password| password.as_str()),
                    Some(&mut apply_progress),
                )
                .map(|outcome| {
                    CloudSyncApplyOutcome::Structured(
                        outcome.expect("cloud sync structured apply unexpectedly skipped"),
                    )
                })
        }
        CloudSyncPendingPreview::Legacy { preview, source } => {
            let summary = crate::preview::legacy_preview_summary(&preview);
            let options = crate::cloud_sync_legacy_import_options(&summary, &selection);
            service
                .apply_legacy_preview_with_options(
                    &mut connection_store,
                    &preview,
                    sync_password.as_ref().map(|password| password.as_str()),
                    options.oxide_options,
                    Some(&mut apply_progress),
                )
                .map(|outcome| CloudSyncApplyOutcome::Legacy {
                    preview,
                    source,
                    selection: selection.clone(),
                    outcome: outcome.expect("cloud sync legacy apply unexpectedly skipped"),
                })
        }
    }
    .map(|outcome| CloudSyncApplyUiOutcome {
        connection_store,
        settings_store,
        outcome,
        legacy_import_audit: legacy_import_audit
            .take()
            .map(|audit| PendingLegacyImportAudit(Some(audit))),
    })
    .map_err(|error| error.to_string());
    if result.is_err() {
        if let Some(audit) = legacy_import_audit.take() {
            audit.finish(
                oxideterm_audit::AuditOutcome::Failed,
                oxideterm_audit::AuditEvidence::Protocol,
                None,
                None,
            );
        }
    }
    send_action_result(
        tx,
        CloudSyncDelivery::ApplyPreviewFinished,
        result,
        &provider,
    );
}

fn filter_structured_preview_for_selection(
    preview: &mut StructuredPreview,
    selection: &CloudSyncPreviewSelection,
) {
    // Apply only selected structured records while preserving the downloaded preview metadata.
    if let Some(snapshot) = preview.connections_snapshot.as_mut() {
        snapshot
            .plugin_profiles
            .retain(|p| selection.selected_connection_ids.contains(&p.id));
        snapshot
            .plugin_tombstones
            .retain(|p| selection.selected_connection_ids.contains(&p.id));
        snapshot
            .local_terminal_profiles
            .retain(|p| selection.selected_connection_ids.contains(&p.id));
        snapshot
            .local_terminal_tombstones
            .retain(|p| selection.selected_connection_ids.contains(&p.id));
        snapshot
            .records
            .retain(|record| selection.selected_connection_ids.contains(&record.id));
    }
    if let Some(snapshot) = preview.forwards_snapshot.as_mut() {
        snapshot
            .records
            .retain(|record| selection.selected_forward_ids.contains(&record.id));
    }
    if let Some(json) = preview.quick_commands_snapshot_json.as_mut()
        && let Ok(mut snapshot) = oxideterm_quick_commands::decode_snapshot_json(json)
    {
        snapshot
            .commands
            .retain(|command| selection.selected_quick_command_ids.contains(&command.id));
        if let Ok(next_json) = oxideterm_quick_commands::encode_snapshot_json(&snapshot) {
            *json = next_json;
        }
    }
    if let Some(snapshot) = preview.serial_profiles_snapshot.as_mut() {
        snapshot
            .records
            .retain(|profile| selection.selected_serial_profile_ids.contains(&profile.id));
        snapshot.tombstones.retain(|tombstone| {
            selection
                .selected_serial_profile_ids
                .contains(&tombstone.id)
        });
    }
    if let Some(snapshot) = preview.standalone_sftp_profiles_snapshot.as_mut() {
        snapshot
            .tombstones
            .retain(|tombstone| selection.selected_connection_ids.contains(&tombstone.id));
    }
    if let Some(snapshot) = preview.ble_profiles_snapshot.as_mut() {
        snapshot
            .records
            .retain(|profile| selection.selected_ble_profile_ids.contains(&profile.id));
        snapshot
            .tombstones
            .retain(|tombstone| selection.selected_ble_profile_ids.contains(&tombstone.id));
    }
    if let Some(snapshot) = preview.telnet_profiles_snapshot.as_mut() {
        snapshot
            .records
            .retain(|profile| selection.selected_telnet_profile_ids.contains(&profile.id));
        snapshot.tombstones.retain(|tombstone| {
            selection
                .selected_telnet_profile_ids
                .contains(&tombstone.id)
        });
    }
    if let Some(snapshot) = preview.mosh_profiles_snapshot.as_mut() {
        snapshot
            .records
            .retain(|profile| selection.selected_mosh_profile_ids.contains(&profile.id));
        snapshot
            .tombstones
            .retain(|tombstone| selection.selected_mosh_profile_ids.contains(&tombstone.id));
    }
    if let Some(snapshot) = preview.et_profiles_snapshot.as_mut() {
        snapshot
            .records
            .retain(|profile| selection.selected_et_profile_ids.contains(&profile.id));
        snapshot
            .tombstones
            .retain(|tombstone| selection.selected_et_profile_ids.contains(&tombstone.id));
    }
    if let Some(snapshot) = preview.remote_desktop_profiles_snapshot.as_mut() {
        snapshot.records.retain(|profile| {
            selection
                .selected_remote_desktop_profile_ids
                .contains(&profile.id)
        });
        snapshot.tombstones.retain(|tombstone| {
            selection
                .selected_remote_desktop_profile_ids
                .contains(&tombstone.id)
        });
    }
}

fn read_apply_sync_password(
    tx: &impl CloudSyncDeliverySink,
    settings: &CloudSyncSettings,
    provider: &mut CloudSyncKeychainSecretProvider,
    preview: &CloudSyncPendingPreview,
    selection: &CloudSyncPreviewSelection,
    create_rollback_backup: bool,
) -> Option<Option<CloudSyncSecretValue>> {
    let apply_requires_password = match preview {
        CloudSyncPendingPreview::Structured(preview) => {
            // Only selected encrypted structured sections require the sync password.
            selection.import_sensitive_credentials && preview.sensitive_credentials_entry.is_some()
                || selection
                    .selected_app_settings_sections
                    .iter()
                    .any(|section_id| preview.app_settings_entries.contains_key(section_id))
                || selection
                    .selected_plugin_ids
                    .iter()
                    .any(|plugin_id| preview.plugin_settings_entries.contains_key(plugin_id))
        }
        CloudSyncPendingPreview::Legacy { .. } => true,
    };
    let needs_sync_password = apply_requires_password || create_rollback_backup;
    let secret_result = if matches!(
        preview,
        CloudSyncPendingPreview::Legacy {
            source: CloudSyncPreviewSource::LocalFile,
            ..
        }
    ) {
        use oxideterm_cloud_sync::secrets::CloudSyncSecretProvider;
        provider
            .get_secret(secret_keys::SYNC_PASSWORD, SecretReadMode::Prompt)
            .map(
                |sync_password| oxideterm_cloud_sync::secrets::CloudSyncSecrets {
                    sync_password,
                    ..Default::default()
                },
            )
    } else {
        get_action_secrets(
            settings,
            provider,
            needs_sync_password,
            SecretReadMode::Prompt,
        )
    };
    match (secret_result, needs_sync_password) {
        (Ok(secrets), true) => {
            let password = secrets.sync_password.unwrap_or_default();
            if non_empty_secret(&password).is_some() {
                Some(Some(password))
            } else {
                let _ = tx.send(CloudSyncDelivery::ApplyPreviewFinished(
                    CloudSyncActionResult {
                        result: Err(
                            "missing_sync_password: cloud sync password is required".to_string()
                        ),
                        secret_hints: provider.hints().clone(),
                    },
                ));
                None
            }
        }
        (Ok(_), false) => Some(None),
        (Err(error), _) => {
            let _ = tx.send(CloudSyncDelivery::ApplyPreviewFinished(
                CloudSyncActionResult {
                    result: Err(error.to_string()),
                    secret_hints: provider.hints().clone(),
                },
            ));
            None
        }
    }
}

#[derive(Default)]
struct GoogleOauthCallback {
    code: Option<Zeroizing<String>>,
    state: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

impl fmt::Debug for GoogleOauthCallback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The callback can hold an OAuth authorization code. Redact it from
        // Debug so diagnostics and test failures cannot expose bearer material.
        f.debug_struct("GoogleOauthCallback")
            .field("code", &self.code.as_ref().map(|_| "<redacted>"))
            .field("state", &self.state)
            .field("error", &self.error)
            .field("error_description", &self.error_description)
            .finish()
    }
}

fn parse_google_oauth_callback(request: &str) -> anyhow::Result<GoogleOauthCallback> {
    let request_line = request
        .lines()
        .next()
        .ok_or_else(|| anyhow::anyhow!("google_oauth_redirect_failed: empty OAuth redirect"))?;
    let path = request_line
        .split_whitespace()
        .nth(1)
        .ok_or_else(|| anyhow::anyhow!("google_oauth_redirect_failed: malformed OAuth redirect"))?;
    let query = path.split_once('?').map(|(_, query)| query).unwrap_or("");
    let mut callback = GoogleOauthCallback::default();
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let key = percent_decode_component(key);
        let value = percent_decode_component(value);
        match key.as_str() {
            "code" => callback.code = Some(Zeroizing::new(value)),
            "state" => callback.state = Some(value),
            "error" => callback.error = Some(value),
            "error_description" => callback.error_description = Some(value),
            _ => {}
        }
    }
    Ok(callback)
}

fn google_oauth_callback_error(error: &str, description: Option<&str>) -> anyhow::Error {
    let code = match error {
        "access_denied" => "google_oauth_denied",
        "admin_policy_enforced" => "google_oauth_admin_policy",
        "invalid_client" | "unauthorized_client" => "google_oauth_bad_client",
        "invalid_scope" => "google_oauth_missing_scope",
        "consent_required" | "interaction_required" => "google_oauth_consent_required",
        "invalid_request" => "google_oauth_invalid_request",
        _ => "google_oauth_exchange_failed",
    };
    let message = description.unwrap_or("Google OAuth browser authorization failed");
    anyhow::anyhow!("{code}: {message}")
}

async fn write_google_oauth_callback_response(
    stream: &mut tokio::net::TcpStream,
    success: bool,
) -> anyhow::Result<()> {
    let title = if success {
        "OxideTerm Google Drive login finished"
    } else {
        "OxideTerm Google Drive login failed"
    };
    let body = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>{title}</title><body><h1>{title}</h1><p>You can return to OxideTerm now.</p></body>"
    );
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    stream.write_all(response.as_bytes()).await?;
    let _ = stream.shutdown().await;
    Ok(())
}

fn percent_decode_component(value: &str) -> String {
    let normalized = value.replace('+', " ");
    let bytes = normalized.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) =
                (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
        {
            output.push((high << 4) | low);
            index += 3;
        } else {
            output.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&output).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_desktop_restore_filters_unselected_profiles_before_credentials_apply() {
        use oxideterm_cloud_sync::{ConflictStrategy, SyncScope, create_manifest_base};
        use oxideterm_connections::{RemoteDesktopProfile, SavedConnectionsSyncSnapshot};
        let first = RemoteDesktopProfile::new(
            "first",
            serde_json::from_str("\"rdp\"").unwrap(),
            "first.test",
            3389,
        );
        let second = RemoteDesktopProfile::new(
            "second",
            serde_json::from_str("\"vnc\"").unwrap(),
            "second.test",
            5900,
        );
        let manifest = create_manifest_base(
            "revision",
            "2026-09-07T00:00:00Z",
            "device",
            SyncScope::default(),
        );
        let preview = CloudSyncPendingPreview::Structured(StructuredPreview {
            remote_metadata: Default::default(),
            manifest,
            connections_snapshot: Some(SavedConnectionsSyncSnapshot {
                plugin_profiles: ["kept", "excluded"].into_iter().map(|id| serde_json::from_value(serde_json::json!({
                    "id":id, "plugin_id":"missing.provider", "type_id":"custom", "name":id, "group":null,
                    "config":{}, "credential_refs":{}, "created_at":"2026-09-07T00:00:00Z", "updated_at":"2026-09-07T00:00:00Z", "last_used_at":null
                })).unwrap()).collect(),
                plugin_tombstones: ["delete-kept", "delete-excluded"].into_iter().map(|id| oxideterm_connections::DeletedConnectionTombstone { id:id.into(), deleted_at:chrono::Utc::now() }).collect(),
                ssh_login_credentials: Vec::new(),
                totp_credentials: Vec::new(),
                local_terminal_profiles: Vec::new(),
                local_terminal_tombstones: Vec::new(),
                revision: "empty-connections".to_string(),
                exported_at: "2026-08-21T00:00:00Z".to_string(),
                records: Vec::new(),
            }),
            forwards_snapshot: None,
            quick_commands_snapshot_json: None,
            serial_profiles_snapshot: None,
            container_profiles_snapshot: None,
            ble_profiles_snapshot: None,
            telnet_profiles_snapshot: None,
            mosh_profiles_snapshot: None,
            et_profiles_snapshot: None,
            standalone_sftp_profiles_snapshot: None,
            remote_desktop_profiles_snapshot: Some(
                oxideterm_connections::RemoteDesktopProfilesSyncSnapshot {
                    revision: "desktops".into(),
                    exported_at: "2026-09-07T00:00:00Z".into(),
                    records: vec![first.clone()],
                    tombstones: vec![oxideterm_connections::DeletedConnectionTombstone {
                        id: second.id.clone(),
                        deleted_at: second.updated_at + chrono::Duration::seconds(1),
                    }],
                },
            ),
            base_connections_snapshot: None,
            base_forwards_snapshot: None,
            base_quick_commands_snapshot_json: None,
            base_serial_profiles_snapshot: None,
            base_container_profiles_snapshot: None,
            base_ble_profiles_snapshot: None,
            base_telnet_profiles_snapshot: None,
            base_mosh_profiles_snapshot: None,
            base_et_profiles_snapshot: None,
            base_standalone_sftp_profiles_snapshot: None,
            base_remote_desktop_profiles_snapshot: None,
            sensitive_credentials_entry: None,
            sensitive_credentials_preview: None,
            app_settings_entries: Default::default(),
            app_settings_sections: Default::default(),
            plugin_settings_entries: Default::default(),
            plugin_settings_counts: Default::default(),
        });
        let mut selection =
            CloudSyncPreviewSelection::from_preview(&preview, ConflictStrategy::Merge);
        assert_eq!(
            selection.selected_remote_desktop_profile_ids,
            [first.id.clone(), second.id.clone()].into()
        );
        let path = std::env::temp_dir().join(format!(
            "oxideterm-selected-deletions-{}.json",
            uuid::Uuid::new_v4()
        ));
        let mut store = oxideterm_connections::ConnectionStore::load(&path).unwrap();
        let local = oxideterm_connections::RemoteDesktopProfilesSyncSnapshot {
            revision: "local".into(),
            exported_at: "2026-09-07T00:00:00Z".into(),
            records: vec![second.clone()],
            tombstones: Vec::new(),
        };
        store
            .apply_remote_desktop_profiles_snapshot(local.clone())
            .unwrap();
        let differences = crate::cloud_sync_apply_field_diff_items(
            &preview,
            &selection,
            &crate::CloudSyncLocalFieldDiffSnapshot {
                remote_desktop_profiles: Some(local),
                ..Default::default()
            },
        );
        assert!(differences.iter().any(|item| item.item_key == second.id
            && item.status == crate::CloudSyncFieldDiffStatus::Deleted));
        let unfiltered_preview = preview.clone();
        selection.selected_remote_desktop_profile_ids =
            std::collections::BTreeSet::from([first.id.clone()]);
        assert_eq!(
            selection.selected_connection_ids,
            ["kept", "excluded", "delete-kept", "delete-excluded"]
                .map(str::to_string)
                .into()
        );
        selection.selected_connection_ids = ["kept", "delete-kept"].map(str::to_string).into();
        let CloudSyncPendingPreview::Structured(mut preview) = preview else {
            unreachable!()
        };
        filter_structured_preview_for_selection(&mut preview, &selection);
        let snapshot = preview.connections_snapshot.unwrap();
        assert_eq!(
            snapshot
                .plugin_profiles
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            vec!["kept"]
        );
        assert_eq!(
            snapshot
                .plugin_tombstones
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            vec!["delete-kept"]
        );
        store
            .apply_remote_desktop_profiles_snapshot(
                preview.remote_desktop_profiles_snapshot.unwrap(),
            )
            .unwrap();
        assert_eq!(
            store
                .remote_desktop_profiles()
                .iter()
                .map(|p| p.id.as_str())
                .collect::<std::collections::BTreeSet<_>>(),
            [second.id.as_str(), first.id.as_str()].into()
        );

        selection.selected_remote_desktop_profile_ids = [second.id.clone()].into();
        let CloudSyncPendingPreview::Structured(mut preview) = unfiltered_preview else {
            unreachable!()
        };
        filter_structured_preview_for_selection(&mut preview, &selection);
        store
            .apply_remote_desktop_profiles_snapshot(
                preview.remote_desktop_profiles_snapshot.unwrap(),
            )
            .unwrap();
        assert_eq!(
            store
                .remote_desktop_profiles()
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            vec![first.id.as_str()]
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn google_oauth_callback_code_debug_is_redacted() {
        let callback = parse_google_oauth_callback(
            "GET /oauth/google/callback?code=secret-code&state=state-1 HTTP/1.1\r\n\r\n",
        )
        .expect("callback");
        let debug = format!("{callback:?}");

        assert_eq!(
            callback.code.as_ref().map(|code| code.as_str()),
            Some("secret-code")
        );
        assert!(debug.contains("redacted"));
        assert!(!debug.contains("secret-code"));
    }
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn send_action_result<T>(
    tx: impl CloudSyncDeliverySink,
    wrap: impl FnOnce(CloudSyncActionResult<T>) -> CloudSyncDelivery,
    result: Result<T, String>,
    provider: &CloudSyncKeychainSecretProvider,
) {
    let _ = tx.send(wrap(CloudSyncActionResult {
        result,
        secret_hints: provider.hints().clone(),
    }));
}

fn preview_cloud_sync_rollback_backup(
    connection_store: &ConnectionStore,
    backup: CloudSyncRollbackBackup,
    password: &str,
    progress: Option<&mut dyn CloudSyncProgressSink>,
) -> anyhow::Result<LegacyPreview> {
    let bytes = backup.load_bytes()?;
    let mut noop = |_| {};
    let progress = progress.unwrap_or(&mut noop);
    let preview = preview_oxide_import_with_progress(
        connection_store,
        &bytes,
        password,
        ImportConflictStrategy::Replace,
        |_stage, current, total| {
            let fraction = if total == 0 {
                0.0
            } else {
                (current as f64 / total as f64).clamp(0.0, 1.0)
            };
            progress.report(CloudSyncProgress {
                stage: CloudSyncProgressStage::PreviewingImport,
                current: (1.0 + fraction).min(2.0),
                total: 2.0,
                message: None,
            });
        },
    )
    .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    let metadata = preview.metadata.clone();
    Ok(LegacyPreview {
        remote_metadata: oxideterm_cloud_sync::backend::RemoteMetadata::default(),
        bytes: bytes.into(),
        metadata,
        preview: preview.into(),
    })
}

fn create_cloud_sync_rollback_backup(
    connection_store: &ConnectionStore,
    forwarding_registry: &ForwardingRegistry,
    settings_store: &SettingsStore,
    source_revision: Option<String>,
    sync_password: Option<&str>,
) -> anyhow::Result<Option<CloudSyncRollbackBackup>> {
    let app_settings_json = oxideterm_settings::export_oxide_settings_snapshot_json(
        settings_store.settings(),
        None,
        true,
    )?;
    let plugin_settings =
        oxideterm_cloud_sync::plugin_settings::load_plugin_settings(settings_store.path())
            .map_err(anyhow::Error::msg)?;
    let saved_forwards = forwarding_registry.list_all_saved_forwards();
    // Rollback coverage must include settings-only local state, not just connections.
    let has_local_data = !connection_store.connections().is_empty()
        || !connection_store.et_profiles().is_empty()
        || !saved_forwards.is_empty()
        || !app_settings_json.trim().is_empty()
        || !plugin_settings.is_empty();
    if !has_local_data {
        return Ok(None);
    }
    let Some(password) = sync_password.and_then(non_empty_secret) else {
        anyhow::bail!("missing_sync_password: cloud sync password is required");
    };
    let connection_ids = connection_store
        .connections()
        .iter()
        .map(|connection| connection.id.clone())
        .collect::<Vec<_>>();
    let selected_ids = connection_ids
        .iter()
        .cloned()
        .collect::<std::collections::HashSet<_>>();
    let forwards = saved_forwards
        .into_iter()
        .filter_map(|forward| {
            let owner_id = forward.owner_connection_id?;
            selected_ids
                .contains(&owner_id)
                .then(|| OxideForwardRecord {
                    id: Some(forward.id),
                    connection_id: owner_id,
                    forward_type: match forward.forward_type {
                        ForwardType::Local => "local".to_string(),
                        ForwardType::Remote => "remote".to_string(),
                        ForwardType::Dynamic => "dynamic".to_string(),
                    },
                    bind_address: forward.rule.bind_address,
                    bind_port: forward.rule.bind_port,
                    target_host: forward.rule.target_host,
                    target_port: forward.rule.target_port,
                    description: Some(forward.rule.description),
                    auto_start: forward.auto_start,
                    tunnel: forward.tunnel.map(|profile| {
                        oxideterm_connections::oxide_file::OxideTunnelProfile {
                            name: profile.name,
                            group: profile.group,
                            connect_on_startup: profile.connect_on_startup,
                        }
                    }),
                })
        })
        .collect::<Vec<_>>();
    // Rollback backups must cover every profile family: after a bad pull
    // replaces local data, BLE profiles have no source to recover from.
    let ble_profiles_json = serde_json::to_string(
        &connection_store
            .export_ble_profiles_snapshot()
            .map_err(|error| anyhow::anyhow!(error.to_string()))?,
    )
    .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    let bytes = oxideterm_connections::oxide_file::export_connections_to_oxide_with_progress(
        connection_store,
        &connection_ids,
        password,
        OxideExportOptions {
            description: Some("Oxide Cloud Sync rollback backup".to_string()),
            embed_keys: false,
            ble_profiles_json: Some(ble_profiles_json),
            et_profiles_snapshot: Some(connection_store.export_et_profiles_snapshot()?),
            app_settings_json: Some(app_settings_json),
            plugin_settings,
            forwards,
            ..OxideExportOptions::default()
        },
        |_stage, _current, _total| {},
    )
    .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    let preview = preview_oxide_import_with_progress(
        connection_store,
        &bytes,
        password,
        ImportConflictStrategy::Replace,
        |_stage, _current, _total| {},
    )
    .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    let metadata = preview.metadata.clone();
    let id = uuid::Uuid::new_v4().to_string();
    let file_path = oxideterm_cloud_sync::state::write_rollback_backup_file(
        settings_store.path(),
        &id,
        &bytes,
    )?;
    Ok(Some(CloudSyncRollbackBackup {
        id,
        created_at: Utc::now().to_rfc3339(),
        source_revision,
        size_bytes: bytes.len(),
        bytes_base64: String::new(),
        file_path: Some(file_path.to_string_lossy().into_owned()),
        metadata: Some(CloudSyncRollbackBackupMetadata {
            num_connections: metadata.num_connections,
            connection_names: metadata.connection_names,
            has_app_settings: metadata
                .has_app_settings
                .unwrap_or(preview.has_app_settings),
            plugin_settings_count: preview.plugin_settings_count,
            forwards: preview.total_forwards,
            quick_commands: metadata.quick_commands_count.unwrap_or(0),
            serial_profiles: metadata.serial_profiles_count.unwrap_or(0),
            container_profiles: metadata.container_profiles_count.unwrap_or(0),
            ble_profiles: metadata.ble_profiles_count.unwrap_or(0),
            telnet_profiles: metadata.telnet_profiles_count.unwrap_or(0),
            mosh_profiles: metadata.mosh_profiles_count.unwrap_or(0),
            et_profiles: metadata.et_profiles_count.unwrap_or(0),
            remote_desktop_profiles: metadata.remote_desktop_profiles_count.unwrap_or(0),
            sensitive_credentials: metadata.portable_secret_count.unwrap_or(0),
        }),
    }))
}
