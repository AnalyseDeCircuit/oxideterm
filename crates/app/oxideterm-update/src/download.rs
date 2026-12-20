// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use futures_util::StreamExt as _;
use oxideterm_settings::{UpdateChannel, UpdateProxySettings, UpdateSource};
use reqwest::{
    StatusCode,
    header::{
        ACCEPT, ACCEPT_ENCODING, CONTENT_LENGTH, CONTENT_RANGE, ETAG, HeaderValue, IF_RANGE,
        IF_UNMODIFIED_SINCE, LAST_MODIFIED, RANGE,
    },
};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use crate::{
    ATOMGIT_BETA_UPDATE_ENDPOINT, ATOMGIT_LATEST_RELEASE_API_URL, InstallFlavor,
    NativeUpdateManifest, NativeUpdatePackage, NativeUpdateStage, PersistedUpdateState,
    PlatformTarget, ResumableUpdateStatus, TauriUpdaterEvent,
    channel::atomgit_manifest_url_from_latest_release, current_platform_target,
    endpoint_for_channel, integrity::verify_minisign_signature_and_sha256_file,
    rewrite_download_url_for_source, state::now_millis,
};

const STATE_FILE_NAME: &str = "state.json";
const PART_FILE_NAME: &str = "package.part";
const MAX_DOWNLOAD_ATTEMPTS: u32 = 3;
const BASE_RETRY_DELAY_MS: u64 = 1_500;
const MAX_RETRY_DELAY_MS: u64 = 12_000;
const DOWNLOAD_TIMEOUT_MS: u64 = 120_000;
const SAVE_STATE_INTERVAL_BYTES: u64 = 256 * 1024;
const MAX_RETAINED_RESUMABLE_UPDATE_DIRS: usize = 2;

#[derive(Debug, thiserror::Error)]
pub enum NativeUpdateError {
    #[error("Update error: {0}")]
    General(String),

    #[error("Network error: {0}")]
    Network(String),

    #[error("Integrity error: {0}")]
    Integrity(String),

    #[error("State error: {0}")]
    State(String),

    #[error("Failed to build update HTTP client: {0}")]
    Client(#[source] reqwest::Error),

    #[error("Failed to fetch update manifest: {0}")]
    ManifestFetch(#[source] reqwest::Error),

    #[error("Update manifest returned HTTP {status}: {url}")]
    ManifestStatus {
        status: reqwest::StatusCode,
        url: String,
    },

    #[error("Failed to parse update manifest: {0}")]
    ManifestJson(#[source] serde_json::Error),

    #[error("Failed to fetch release history: {0}")]
    ReleaseHistoryFetch(#[source] reqwest::Error),

    #[error("Release history returned HTTP {status}: {url}")]
    ReleaseHistoryStatus {
        status: reqwest::StatusCode,
        url: String,
    },

    #[error("Failed to parse release history: {0}")]
    ReleaseHistoryJson(#[source] serde_json::Error),

    #[error("No update package found for platform {os}/{arch}")]
    UnsupportedPlatform {
        os: &'static str,
        arch: &'static str,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeUpdateRequest {
    pub channel: UpdateChannel,
    pub source: UpdateSource,
    pub current_version: String,
    pub target: PlatformTarget,
    pub install_flavor: InstallFlavor,
}

impl NativeUpdateRequest {
    pub fn current(
        channel: UpdateChannel,
        current_version: impl Into<String>,
        install_flavor: InstallFlavor,
    ) -> Self {
        Self {
            channel,
            source: UpdateSource::default(),
            current_version: current_version.into(),
            target: current_platform_target(),
            install_flavor,
        }
    }

    pub fn with_source(mut self, source: UpdateSource) -> Self {
        self.source = source;
        self
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NativeUpdateStatus {
    UpToDate,
    ManagedByNix,
    Available(NativeUpdatePackage),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NativeUpdateDownload {
    pub package: NativeUpdatePackage,
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
    pub status: ResumableUpdateStatus,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DownloadProgress {
    pub event: TauriUpdaterEvent,
    pub status: ResumableUpdateStatus,
}

#[derive(Clone)]
pub struct NativeUpdateClient {
    pub(super) http: reqwest::Client,
}

impl NativeUpdateClient {
    pub fn new() -> Result<Self, NativeUpdateError> {
        Self::with_update_proxy(&UpdateProxySettings::default())
    }

    pub fn with_update_proxy(proxy: &UpdateProxySettings) -> Result<Self, NativeUpdateError> {
        let http = build_update_http_client(proxy)?;
        Ok(Self { http })
    }

    async fn resolve_manifest_url(
        &self,
        channel: UpdateChannel,
        source: UpdateSource,
    ) -> Result<String, NativeUpdateError> {
        match (source, channel) {
            (UpdateSource::Auto | UpdateSource::Github, _) => {
                Ok(endpoint_for_channel(channel).url.to_string())
            }
            (UpdateSource::Atomgit, UpdateChannel::Beta) => {
                Ok(ATOMGIT_BETA_UPDATE_ENDPOINT.to_string())
            }
            (UpdateSource::Atomgit, UpdateChannel::Stable) => {
                let response = self
                    .http
                    .get(ATOMGIT_LATEST_RELEASE_API_URL)
                    .header(ACCEPT, "application/json")
                    .send()
                    .await
                    .map_err(NativeUpdateError::ManifestFetch)?;
                if !response.status().is_success() {
                    return Err(NativeUpdateError::ManifestStatus {
                        status: response.status(),
                        url: ATOMGIT_LATEST_RELEASE_API_URL.to_string(),
                    });
                }
                let bytes = response
                    .bytes()
                    .await
                    .map_err(NativeUpdateError::ManifestFetch)?;
                atomgit_manifest_url_from_latest_release(&bytes).map_err(NativeUpdateError::General)
            }
        }
    }

    pub async fn check(
        &self,
        request: NativeUpdateRequest,
    ) -> Result<NativeUpdateStatus, NativeUpdateError> {
        if request.install_flavor == InstallFlavor::LinuxNix {
            return Ok(NativeUpdateStatus::ManagedByNix);
        }

        match request.source {
            UpdateSource::Github | UpdateSource::Atomgit => {
                self.check_single_source(&request, request.source).await
            }
            UpdateSource::Auto => {
                match self
                    .check_single_source(&request, UpdateSource::Github)
                    .await
                {
                    Ok(status) => Ok(status),
                    Err(primary_error) if is_fallback_eligible_manifest_error(&primary_error) => {
                        tracing::warn!(
                            channel = ?request.channel,
                            error = %primary_error,
                            "Primary GitHub update source unreachable in Auto mode; falling back to AtomGit"
                        );
                        match self
                            .check_single_source(&request, UpdateSource::Atomgit)
                            .await
                        {
                            Ok(status) => Ok(status),
                            Err(fallback_error) => Err(NativeUpdateError::Network(format!(
                                "GitHub: {primary_error}; AtomGit: {fallback_error}"
                            ))),
                        }
                    }
                    Err(primary_error) => Err(primary_error),
                }
            }
        }
    }

    async fn check_single_source(
        &self,
        request: &NativeUpdateRequest,
        source: UpdateSource,
    ) -> Result<NativeUpdateStatus, NativeUpdateError> {
        let manifest_url = self.resolve_manifest_url(request.channel, source).await?;
        tracing::debug!(
            channel = ?request.channel,
            source = ?source,
            current_version = %request.current_version,
            install_flavor = ?request.install_flavor,
            manifest_url = %manifest_url,
            "Checking for native update manifest"
        );
        let response = self.http.get(&manifest_url).send().await.map_err(|error| {
            tracing::warn!(
                channel = ?request.channel,
                source = ?source,
                manifest_url = %manifest_url,
                error = %error,
                "Update manifest fetch failed"
            );
            NativeUpdateError::ManifestFetch(error)
        })?;
        if !response.status().is_success() {
            let status = response.status();
            tracing::warn!(
                channel = ?request.channel,
                source = ?source,
                status = status.as_u16(),
                manifest_url = %manifest_url,
                "Update manifest endpoint returned non-success status"
            );
            return Err(NativeUpdateError::ManifestStatus {
                status,
                url: manifest_url,
            });
        }

        let bytes = response
            .bytes()
            .await
            .map_err(NativeUpdateError::ManifestFetch)?;
        let manifest: NativeUpdateManifest = serde_json::from_slice(&bytes).map_err(|error| {
            tracing::warn!(
                channel = ?request.channel,
                source = ?source,
                error = %error,
                "Failed to parse update manifest JSON"
            );
            NativeUpdateError::ManifestJson(error)
        })?;

        match manifest.select_package(
            &request.current_version,
            &request.target,
            request.install_flavor,
        ) {
            Some(mut package) => {
                // Rewrite against the concrete source that answered so downloads use the reachable mirror.
                package.url = rewrite_download_url_for_source(&package.url, source);
                tracing::info!(
                    channel = ?request.channel,
                    source = ?source,
                    version = %package.version,
                    platform_key = %package.platform_key,
                    "Update package available"
                );
                Ok(NativeUpdateStatus::Available(package))
            }
            None if manifest.platforms.is_empty() => Ok(NativeUpdateStatus::UpToDate),
            None if crate::is_update_newer(&manifest.version, &request.current_version) => {
                tracing::warn!(
                    version = %manifest.version,
                    os = request.target.os(),
                    arch = request.target.arch(),
                    install_flavor = ?request.install_flavor,
                    "Newer update manifest has no package matching current platform"
                );
                Err(NativeUpdateError::UnsupportedPlatform {
                    os: request.target.os(),
                    arch: request.target.arch(),
                })
            }
            None => {
                tracing::debug!(
                    current_version = %request.current_version,
                    manifest_version = %manifest.version,
                    "Application is up to date"
                );
                Ok(NativeUpdateStatus::UpToDate)
            }
        }
    }

    pub async fn download_package<F>(
        &self,
        package: NativeUpdatePackage,
        directory: &Path,
        progress: F,
    ) -> Result<NativeUpdateDownload, NativeUpdateError>
    where
        F: FnMut(DownloadProgress) + Send,
    {
        self.download_resumable_package(
            package,
            directory,
            Arc::new(AtomicBool::new(false)),
            progress,
        )
        .await
    }

    pub async fn download_resumable_package<F>(
        &self,
        package: NativeUpdatePackage,
        cache_root: &Path,
        cancel: Arc<AtomicBool>,
        mut progress: F,
    ) -> Result<NativeUpdateDownload, NativeUpdateError>
    where
        F: FnMut(DownloadProgress) + Send,
    {
        tokio::fs::create_dir_all(cache_root)
            .await
            .map_err(|error| {
                NativeUpdateError::State(format!("create update root failed: {error}"))
            })?;
        let version_dir = cache_root.join(sanitize_path_segment(&package.version));
        tokio::fs::create_dir_all(&version_dir)
            .await
            .map_err(|error| {
                NativeUpdateError::State(format!("create update dir failed: {error}"))
            })?;

        let mut persisted = load_state_file(&version_dir)
            .await?
            .unwrap_or_else(|| new_persisted_state(&package));

        if persisted.status.stage.is_terminal()
            || persisted.download_url != package.url
            || persisted.signature != package.signature
        {
            clear_version_cache(&version_dir).await?;
            persisted = new_persisted_state(&package);
        }

        let is_resumed = persisted.status.downloaded_bytes > 0;
        tracing::info!(
            version = %package.version,
            platform_key = %package.platform_key,
            resumed = is_resumed,
            resumed_bytes = persisted.status.downloaded_bytes,
            "Starting update package download"
        );
        set_stage(&mut persisted.status, NativeUpdateStage::Downloading);
        save_state_file(&version_dir, &persisted).await?;
        emit_progress(
            &mut progress,
            if is_resumed {
                TauriUpdaterEvent::Resumed
            } else {
                TauriUpdaterEvent::Started
            },
            &persisted.status,
        );

        self.download_with_retries(&version_dir, &mut persisted, &cancel, &mut progress)
            .await?;

        ensure_not_cancelled(&cancel)?;
        set_stage(&mut persisted.status, NativeUpdateStage::Verifying);
        save_state_file(&version_dir, &persisted).await?;
        emit_progress(
            &mut progress,
            TauriUpdaterEvent::Verifying,
            &persisted.status,
        );

        let part_path = version_dir.join(PART_FILE_NAME);
        let signature = package
            .signature
            .as_deref()
            .ok_or_else(|| NativeUpdateError::Integrity("release signature missing".to_string()))?;
        let (bytes, sha256) = verify_minisign_signature_and_sha256_file(
            &part_path,
            persisted.status.total_bytes,
            signature,
            &cancel,
        )
        .await
        .inspect_err(|error| {
            tracing::error!(
                version = %package.version,
                error = %error,
                "Update package verification failed"
            );
        })?;
        tracing::info!(
            version = %package.version,
            bytes,
            "Update package verified and ready to install"
        );

        let final_path = version_dir.join(package_file_name(&package));
        tokio::fs::rename(&part_path, &final_path)
            .await
            .map_err(|error| {
                NativeUpdateError::State(format!("finalize update package failed: {error}"))
            })?;

        set_stage(&mut persisted.status, NativeUpdateStage::Ready);
        save_state_file(&version_dir, &persisted).await?;
        emit_progress(&mut progress, TauriUpdaterEvent::Ready, &persisted.status);
        let _ = prune_resumable_update_cache(cache_root, Some(&package.version)).await;

        Ok(NativeUpdateDownload {
            package,
            path: final_path,
            bytes,
            sha256,
            status: persisted.status,
        })
    }

    async fn download_with_retries<F>(
        &self,
        version_dir: &Path,
        persisted: &mut PersistedUpdateState,
        cancel: &Arc<AtomicBool>,
        progress: &mut F,
    ) -> Result<(), NativeUpdateError>
    where
        F: FnMut(DownloadProgress) + Send,
    {
        let part_path = version_dir.join(PART_FILE_NAME);
        let mut next_attempt = persisted.status.attempt.max(1);

        while next_attempt <= MAX_DOWNLOAD_ATTEMPTS {
            ensure_not_cancelled(cancel)?;
            persisted.status.attempt = next_attempt;
            persisted.status.retry_delay_ms = None;
            set_stage(&mut persisted.status, NativeUpdateStage::Downloading);
            save_state_file(version_dir, persisted).await?;

            if next_attempt > 1 {
                let retry_delay_ms = compute_retry_delay(next_attempt - 1);
                persisted.status.retry_delay_ms = Some(retry_delay_ms);
                save_state_file(version_dir, persisted).await?;
                emit_progress(progress, TauriUpdaterEvent::Retrying, &persisted.status);
                tokio::time::sleep(Duration::from_millis(retry_delay_ms)).await;
            }

            match self
                .download_once(version_dir, persisted, &part_path, cancel, progress)
                .await
            {
                Ok(()) => return Ok(()),
                Err(error) => {
                    ensure_not_cancelled(cancel)?;
                    if next_attempt >= MAX_DOWNLOAD_ATTEMPTS {
                        tracing::error!(
                            attempt = next_attempt,
                            max_attempts = MAX_DOWNLOAD_ATTEMPTS,
                            downloaded_bytes = persisted.status.downloaded_bytes,
                            error = %error,
                            "Update download failed after exhausting retries"
                        );
                        return Err(error);
                    }
                    let delay_ms = compute_retry_delay(next_attempt);
                    tracing::warn!(
                        attempt = next_attempt,
                        max_attempts = MAX_DOWNLOAD_ATTEMPTS,
                        retry_delay_ms = delay_ms,
                        downloaded_bytes = persisted.status.downloaded_bytes,
                        error = %error,
                        "Update download attempt failed; backing off before retry"
                    );
                    persisted.status.retry_delay_ms = Some(delay_ms);
                    persisted.status.timestamp = now_millis();
                    save_state_file(version_dir, persisted).await?;
                    emit_progress(progress, TauriUpdaterEvent::Retrying, &persisted.status);
                    tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                    next_attempt += 1;
                }
            }
        }

        Err(NativeUpdateError::Network(
            "download retry exhausted".to_string(),
        ))
    }

    async fn download_once<F>(
        &self,
        version_dir: &Path,
        persisted: &mut PersistedUpdateState,
        part_path: &Path,
        cancel: &Arc<AtomicBool>,
        progress: &mut F,
    ) -> Result<(), NativeUpdateError>
    where
        F: FnMut(DownloadProgress) + Send,
    {
        let existing_len = tokio::fs::metadata(part_path)
            .await
            .map(|metadata| metadata.len())
            .unwrap_or(0);
        if existing_len != persisted.status.downloaded_bytes {
            persisted.status.downloaded_bytes = existing_len;
        }

        let mut range_requested = existing_len > 0;
        let mut request = self
            .http
            .get(&persisted.download_url)
            .header(ACCEPT, HeaderValue::from_static("application/octet-stream"))
            .header(ACCEPT_ENCODING, HeaderValue::from_static("identity"));

        if range_requested {
            request = request.header(RANGE, format!("bytes={existing_len}-"));
            if let Some(etag) = persisted.etag.as_ref() {
                request = request.header(IF_RANGE, etag);
            } else if let Some(last_modified) = persisted.last_modified.as_ref() {
                request = request.header(IF_UNMODIFIED_SINCE, last_modified);
            }
        }

        let response = request.send().await.map_err(|error| {
            NativeUpdateError::Network(format!("download request failed: {error}"))
        })?;
        let status = response.status();
        persisted.status.last_http_status = Some(status.as_u16());

        if should_restart_full_download(range_requested, status) {
            if status == StatusCode::OK {
                range_requested = false;
                persisted.status.resumable = false;
                persisted.status.downloaded_bytes = 0;
                tokio::fs::write(part_path, &[] as &[u8])
                    .await
                    .map_err(|error| {
                        NativeUpdateError::State(format!("reset partial package failed: {error}"))
                    })?;
            } else {
                persisted.status.downloaded_bytes = 0;
                persisted.status.resumable = false;
                tokio::fs::write(part_path, &[] as &[u8])
                    .await
                    .map_err(|error| {
                        NativeUpdateError::State(format!(
                            "truncate partial package failed: {error}"
                        ))
                    })?;
                save_state_file(version_dir, persisted).await?;
                return Err(NativeUpdateError::Network(format!(
                    "resume rejected by server: http {}",
                    status.as_u16()
                )));
            }
        }

        if !status.is_success() {
            return Err(NativeUpdateError::Network(format!(
                "download request failed with status {}",
                status.as_u16()
            )));
        }

        let headers = response.headers().clone();
        let current_etag = headers
            .get(ETAG)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);
        let current_last_modified = headers
            .get(LAST_MODIFIED)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string);

        if range_requested
            && let (Some(old), Some(new_value)) = (persisted.etag.as_ref(), current_etag.as_ref())
            && old != new_value
        {
            persisted.status.downloaded_bytes = 0;
            persisted.status.resumable = false;
            tokio::fs::write(part_path, &[] as &[u8])
                .await
                .map_err(|error| {
                    NativeUpdateError::State(format!("truncate for etag reset failed: {error}"))
                })?;
            save_state_file(version_dir, persisted).await?;
            return Err(NativeUpdateError::Network(
                "updater resource changed (etag)".to_string(),
            ));
        }

        if current_etag.is_some() {
            persisted.etag = current_etag;
        }
        if current_last_modified.is_some() {
            persisted.last_modified = current_last_modified;
        }

        let total_bytes = if status == StatusCode::PARTIAL_CONTENT {
            persisted.status.resumable = true;
            headers
                .get(CONTENT_RANGE)
                .and_then(|value| value.to_str().ok())
                .and_then(parse_content_range_total)
                .or(persisted.status.total_bytes)
        } else {
            if range_requested {
                persisted.status.resumable = false;
            }
            headers
                .get(CONTENT_LENGTH)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<u64>().ok())
        };
        persisted.status.total_bytes = total_bytes;

        let mut downloaded = if status == StatusCode::PARTIAL_CONTENT {
            existing_len
        } else {
            0
        };
        let mut file = if status == StatusCode::PARTIAL_CONTENT {
            tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(part_path)
                .await
                .map_err(|error| {
                    NativeUpdateError::State(format!("open part file failed: {error}"))
                })?
        } else {
            tokio::fs::OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .open(part_path)
                .await
                .map_err(|error| {
                    NativeUpdateError::State(format!("open package file failed: {error}"))
                })?
        };

        let mut bytes_since_last_save = 0_u64;
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            ensure_not_cancelled(cancel)?;
            let chunk = chunk.map_err(|error| {
                NativeUpdateError::Network(format!("error decoding response body: {error}"))
            })?;
            file.write_all(&chunk).await.map_err(|error| {
                NativeUpdateError::State(format!("write update chunk failed: {error}"))
            })?;
            downloaded = downloaded.saturating_add(chunk.len() as u64);
            bytes_since_last_save = bytes_since_last_save.saturating_add(chunk.len() as u64);
            persisted.status.downloaded_bytes = downloaded;
            persisted.status.timestamp = now_millis();
            persisted.status.error_code = None;
            persisted.status.error_message = None;

            emit_progress(progress, TauriUpdaterEvent::Progress, &persisted.status);

            if bytes_since_last_save >= SAVE_STATE_INTERVAL_BYTES {
                save_state_file(version_dir, persisted).await?;
                bytes_since_last_save = 0;
            }
        }

        file.flush().await.map_err(|error| {
            NativeUpdateError::State(format!("flush update package failed: {error}"))
        })?;
        save_state_file(version_dir, persisted).await?;

        if let Some(total) = persisted.status.total_bytes
            && persisted.status.downloaded_bytes < total
        {
            return Err(NativeUpdateError::Network(format!(
                "download incomplete: got {}, expected {total}",
                persisted.status.downloaded_bytes
            )));
        }

        Ok(())
    }
}

fn is_fallback_eligible_manifest_error(error: &NativeUpdateError) -> bool {
    match error {
        NativeUpdateError::ManifestFetch(_) => true,
        NativeUpdateError::ManifestStatus { status, .. } => {
            status.is_server_error()
                || *status == StatusCode::REQUEST_TIMEOUT
                || *status == StatusCode::TOO_MANY_REQUESTS
        }
        _ => false,
    }
}

fn build_update_http_client(
    proxy: &UpdateProxySettings,
) -> Result<reqwest::Client, NativeUpdateError> {
    let builder = reqwest::Client::builder()
        .timeout(Duration::from_millis(DOWNLOAD_TIMEOUT_MS))
        .user_agent(format!(
            "OxideTerm/{}",
            oxideterm_environment::app_version()
        ));
    let builder = oxideterm_network_proxy::configure_update_http_client_builder(builder, proxy)
        .map_err(|error| NativeUpdateError::General(error.to_string()))?;
    builder.build().map_err(NativeUpdateError::Client)
}

fn emit_progress(
    progress: &mut impl FnMut(DownloadProgress),
    event: TauriUpdaterEvent,
    status: &ResumableUpdateStatus,
) {
    progress(DownloadProgress {
        event,
        status: status.clone(),
    });
}

fn new_persisted_state(package: &NativeUpdatePackage) -> PersistedUpdateState {
    let status = ResumableUpdateStatus {
        task_id: Uuid::new_v4().to_string(),
        version: package.version.clone(),
        attempt: 1,
        downloaded_bytes: 0,
        total_bytes: None,
        resumable: true,
        stage: NativeUpdateStage::Downloading,
        status: NativeUpdateStage::Downloading,
        error_code: None,
        error_message: None,
        timestamp: now_millis(),
        retry_delay_ms: None,
        last_http_status: None,
        can_resume_after_restart: true,
    };

    PersistedUpdateState {
        status,
        download_url: package.url.clone(),
        signature: package.signature.clone(),
        etag: None,
        last_modified: None,
    }
}

fn set_stage(status: &mut ResumableUpdateStatus, stage: NativeUpdateStage) {
    status.stage = stage;
    status.status = stage;
    status.timestamp = now_millis();
    status.error_code = None;
    status.error_message = None;
}

fn ensure_not_cancelled(cancel: &Arc<AtomicBool>) -> Result<(), NativeUpdateError> {
    if cancel.load(Ordering::Relaxed) {
        Err(NativeUpdateError::General("update cancelled".to_string()))
    } else {
        Ok(())
    }
}

async fn load_state_file(
    version_dir: &Path,
) -> Result<Option<PersistedUpdateState>, NativeUpdateError> {
    let path = version_dir.join(STATE_FILE_NAME);
    if !path.exists() {
        return Ok(None);
    }
    let raw = tokio::fs::read_to_string(&path)
        .await
        .map_err(|error| NativeUpdateError::State(format!("read state file failed: {error}")))?;
    let state = serde_json::from_str::<PersistedUpdateState>(&raw)
        .map_err(|error| NativeUpdateError::State(format!("parse state file failed: {error}")))?;
    Ok(Some(state))
}

async fn save_state_file(
    version_dir: &Path,
    state: &PersistedUpdateState,
) -> Result<(), NativeUpdateError> {
    let path = version_dir.join(STATE_FILE_NAME);
    let body = serde_json::to_string_pretty(state)
        .map_err(|error| NativeUpdateError::State(format!("serialize state failed: {error}")))?;
    tokio::fs::write(path, body)
        .await
        .map_err(|error| NativeUpdateError::State(format!("write state file failed: {error}")))?;
    Ok(())
}

async fn clear_version_cache(version_dir: &Path) -> Result<(), NativeUpdateError> {
    if !version_dir.exists() {
        return Ok(());
    }
    let part_path = version_dir.join(PART_FILE_NAME);
    if part_path.exists() {
        tokio::fs::remove_file(&part_path).await.map_err(|error| {
            NativeUpdateError::State(format!("remove part file failed: {error}"))
        })?;
    }
    let state_path = version_dir.join(STATE_FILE_NAME);
    if state_path.exists() {
        tokio::fs::remove_file(&state_path).await.map_err(|error| {
            NativeUpdateError::State(format!("remove state file failed: {error}"))
        })?;
    }
    Ok(())
}

pub async fn prune_resumable_update_cache(
    cache_root: &Path,
    keep_version: Option<&str>,
) -> Result<(), NativeUpdateError> {
    if !cache_root.exists() {
        return Ok(());
    }

    let keep_segment = keep_version.map(sanitize_path_segment);
    let mut resumable_dirs: Vec<(i64, PathBuf)> = Vec::new();
    let mut removable_dirs = Vec::new();
    let mut entries = tokio::fs::read_dir(cache_root)
        .await
        .map_err(|error| NativeUpdateError::State(format!("read updates dir failed: {error}")))?;

    while let Some(entry) = entries
        .next_entry()
        .await
        .map_err(|error| NativeUpdateError::State(format!("scan updates dir failed: {error}")))?
    {
        let file_type = entry.file_type().await.map_err(|error| {
            NativeUpdateError::State(format!("read update entry type failed: {error}"))
        })?;
        if !file_type.is_dir() {
            continue;
        }

        let path = entry.path();
        if keep_segment.as_ref().is_some_and(|segment| {
            path.file_name().and_then(|name| name.to_str()) == Some(segment.as_str())
        }) {
            continue;
        }

        // Match Tauri's cache contract: only non-terminal downloads are useful
        // for resume; completed/cancelled/error/no-state directories are stale.
        match load_state_file(&path).await {
            Ok(Some(state)) if !state.status.stage.is_terminal() => {
                resumable_dirs.push((state.status.timestamp, path));
            }
            _ => removable_dirs.push(path),
        }
    }

    resumable_dirs.sort_by_key(|entry| std::cmp::Reverse(entry.0));
    removable_dirs.extend(
        resumable_dirs
            .into_iter()
            .skip(MAX_RETAINED_RESUMABLE_UPDATE_DIRS)
            .map(|(_, path)| path),
    );

    for dir in removable_dirs {
        tokio::fs::remove_dir_all(&dir).await.map_err(|error| {
            NativeUpdateError::State(format!("remove update cache dir failed: {error}"))
        })?;
    }

    Ok(())
}

fn package_file_name(package: &NativeUpdatePackage) -> String {
    let source_name = package
        .url
        .rsplit('/')
        .next()
        .map(|name| name.split(['?', '#']).next().unwrap_or(name))
        .filter(|name| !name.trim().is_empty())
        .unwrap_or("oxideterm-update");
    let sanitized = source_name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .collect::<String>();
    format!("{}-{}", package.version, sanitized)
}

fn sanitize_path_segment(segment: &str) -> String {
    segment
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

fn parse_content_range_total(content_range: &str) -> Option<u64> {
    let (_, total_part) = content_range.split_once('/')?;
    if total_part == "*" {
        return None;
    }
    total_part.parse::<u64>().ok()
}

fn should_restart_full_download(range_requested: bool, status: StatusCode) -> bool {
    range_requested
        && matches!(
            status,
            StatusCode::OK | StatusCode::PRECONDITION_FAILED | StatusCode::RANGE_NOT_SATISFIABLE
        )
}

fn compute_retry_delay(attempt: u32) -> u64 {
    let exp = BASE_RETRY_DELAY_MS.saturating_mul(2_u64.saturating_pow(attempt.saturating_sub(1)));
    exp.min(MAX_RETRY_DELAY_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn nix_install_flavor_skips_remote_update_check() {
        // Pointing the client at a loopback mock proxy ensures no external network
        // is contacted, while allowing deterministic verification that non-Nix requests
        // attempt network I/O.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let proxy_settings = UpdateProxySettings {
            mode: oxideterm_settings::UpdateProxyMode::Custom,
            protocol: oxideterm_settings::UpdateProxyProtocol::Http,
            host: "127.0.0.1".to_string(),
            port,
            no_proxy: String::new(),
            extra: oxideterm_settings::ExtraFields::default(),
        };
        let client = NativeUpdateClient::with_update_proxy(&proxy_settings).unwrap();

        // The Nix install flavor must short-circuit without attempting network I/O.
        let result = client
            .check(NativeUpdateRequest {
                channel: oxideterm_settings::UpdateChannel::Stable,
                source: oxideterm_settings::UpdateSource::Github,
                current_version: "1.0.0".into(),
                target: PlatformTarget::new("linux", "x86_64"),
                install_flavor: InstallFlavor::LinuxNix,
            })
            .await
            .unwrap();

        assert_eq!(result, NativeUpdateStatus::ManagedByNix);

        // Verify that the listener received zero connections for the Nix request.
        let connection_attempt =
            tokio::time::timeout(Duration::from_millis(50), listener.accept()).await;
        assert!(
            connection_attempt.is_err(),
            "Nix check must not connect to proxy"
        );

        // Counter-check: a non-Nix flavor does attempt network I/O and connects to the proxy.
        let client_clone = client.clone();
        let non_nix_task = tokio::spawn(async move {
            client_clone
                .check(NativeUpdateRequest {
                    channel: oxideterm_settings::UpdateChannel::Stable,
                    source: oxideterm_settings::UpdateSource::Github,
                    current_version: "1.0.0".into(),
                    target: PlatformTarget::new("linux", "x86_64"),
                    install_flavor: InstallFlavor::LinuxDeb,
                })
                .await
        });

        let accept_result = tokio::time::timeout(Duration::from_secs(2), listener.accept()).await;
        let (stream, _) = accept_result
            .expect("non-nix check must attempt network connection")
            .expect("listener accept succeeded");
        drop(stream);

        let non_nix_result = non_nix_task.await.unwrap();
        assert!(non_nix_result.is_err());
    }

    #[test]
    fn package_file_name_keeps_version_and_removes_path_unsafe_chars() {
        let name = package_file_name(&NativeUpdatePackage {
            version: "1.2.0-beta.1".into(),
            current_version: "1.2.0-beta.0".into(),
            body: None,
            date: None,
            platform_key: "darwin-aarch64".into(),
            url: "https://example.invalid/download/OxideTerm Preview.dmg?token=secret".into(),
            signature: None,
        });

        assert!(name.starts_with("1.2.0-beta.1-"));
        assert!(!name.contains('/'));
        assert!(!name.contains('?'));
    }

    #[tokio::test]
    async fn auto_source_falls_back_to_atomgit_while_explicit_github_stays_locked() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        async fn read_connect_target(listener: &tokio::net::TcpListener) -> String {
            let (mut stream, _) = tokio::time::timeout(Duration::from_secs(2), listener.accept())
                .await
                .expect("expected proxy connection")
                .expect("accept failed");
            let mut buf = [0u8; 512];
            let n = stream.read(&mut buf).await.unwrap_or(0);
            let _ = stream
                .write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n")
                .await;
            let request_line = String::from_utf8_lossy(&buf[..n])
                .lines()
                .next()
                .unwrap_or_default()
                .to_string();
            request_line
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let proxy_settings = UpdateProxySettings {
            mode: oxideterm_settings::UpdateProxyMode::Custom,
            protocol: oxideterm_settings::UpdateProxyProtocol::Http,
            host: "127.0.0.1".to_string(),
            port,
            no_proxy: String::new(),
            extra: oxideterm_settings::ExtraFields::default(),
        };
        let client = NativeUpdateClient::with_update_proxy(&proxy_settings).unwrap();

        // Auto mode tries GitHub first, then falls back to AtomGit when GitHub fails.
        let auto_client = client.clone();
        let auto_task = tokio::spawn(async move {
            auto_client
                .check(NativeUpdateRequest {
                    channel: oxideterm_settings::UpdateChannel::Stable,
                    source: oxideterm_settings::UpdateSource::Auto,
                    current_version: "1.0.0".into(),
                    target: PlatformTarget::new("windows", "x86_64"),
                    install_flavor: InstallFlavor::Portable,
                })
                .await
        });

        let first = read_connect_target(&listener).await;
        let second = read_connect_target(&listener).await;
        assert!(
            first.contains("github.com:443"),
            "Auto mode must try GitHub first, got: {first}"
        );
        assert!(
            second.contains("api.atomgit.com:443"),
            "Auto mode must fall back to AtomGit after GitHub fails, got: {second}"
        );
        let auto_err = auto_task.await.unwrap().unwrap_err().to_string();
        assert!(
            auto_err.contains("GitHub:") && auto_err.contains("AtomGit:"),
            "Combined fallback failure must report both sources, got: {auto_err}"
        );

        // Explicit GitHub selection must remain locked and never contact AtomGit.
        let locked_client = client.clone();
        let locked_task = tokio::spawn(async move {
            locked_client
                .check(NativeUpdateRequest {
                    channel: oxideterm_settings::UpdateChannel::Stable,
                    source: oxideterm_settings::UpdateSource::Github,
                    current_version: "1.0.0".into(),
                    target: PlatformTarget::new("windows", "x86_64"),
                    install_flavor: InstallFlavor::Portable,
                })
                .await
        });

        let only_request = read_connect_target(&listener).await;
        assert!(
            only_request.contains("github.com:443"),
            "Explicit GitHub source must request GitHub, got: {only_request}"
        );
        assert!(locked_task.await.unwrap().is_err());
        let unexpected_second =
            tokio::time::timeout(Duration::from_millis(80), listener.accept()).await;
        assert!(
            unexpected_second.is_err(),
            "Explicit GitHub source must not fall back to AtomGit"
        );
    }
}
