// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Unified cloud backend interface, provider dispatch, and shared HTTP execution.

use std::{collections::BTreeSet, fmt, future::Future, pin::Pin, sync::Arc, time::Duration};

use anyhow::{Context, Result, bail};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD as BASE64, URL_SAFE_NO_PAD},
};
use chrono::{DateTime, Utc};
use rand::RngCore;
use reqwest::{
    IntoUrl, Method, StatusCode, Url,
    header::{
        ACCEPT, AUTHORIZATION, CONTENT_LENGTH, CONTENT_TYPE, ETAG, HeaderMap, HeaderName,
        HeaderValue, RETRY_AFTER, USER_AGENT,
    },
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::{
    BackendType, CloudSyncSettings, OXIDE_CONTENT_TYPE, StructuredManifestSections,
    StructuredSectionRevisions,
    secrets::{CloudSyncSecrets, backend_uses_basic, backend_uses_token},
    sync_v3::PublicationId,
};

const CLOUD_REQUEST_MAX_RETRY_ATTEMPTS: usize = 3;
const CLOUD_REQUEST_MAX_RETRY_AFTER: Duration = Duration::from_secs(30);

type HttpExecuteFuture<'a> =
    Pin<Box<dyn Future<Output = Result<HttpResponseSnapshot>> + Send + 'a>>;

/// Executes an owned, replayable HTTP request without exposing reqwest types to providers.
trait HttpExecutor: Send + Sync {
    fn execute(&self, request: HttpRequestSpec) -> HttpExecuteFuture<'_>;
}

#[derive(Clone)]
struct HttpRequestSpec {
    method: Method,
    url: Url,
    headers: HeaderMap,
    body: HttpRequestBody,
}

#[derive(Clone, Default)]
enum HttpRequestBody {
    #[default]
    Empty,
    Bytes(Zeroizing<Vec<u8>>),
    Form(Vec<(Zeroizing<String>, Zeroizing<String>)>),
}

impl fmt::Debug for HttpRequestSpec {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let header_names = self
            .headers
            .keys()
            .map(HeaderName::as_str)
            .collect::<Vec<_>>();
        let body = match &self.body {
            HttpRequestBody::Empty => "empty".to_string(),
            HttpRequestBody::Bytes(bytes) => format!("bytes({})", bytes.len()),
            HttpRequestBody::Form(fields) => format!("form({} fields)", fields.len()),
        };
        formatter
            .debug_struct("HttpRequestSpec")
            .field("method", &self.method)
            .field("url", &redacted_request_url(&self.url))
            .field("header_names", &header_names)
            .field("body", &body)
            .finish()
    }
}

struct HttpResponseSnapshot {
    status: StatusCode,
    headers: HeaderMap,
    body: Zeroizing<Vec<u8>>,
}

impl HttpResponseSnapshot {
    fn new(status: StatusCode, headers: HeaderMap, body: Vec<u8>) -> Self {
        Self {
            status,
            headers,
            body: Zeroizing::new(body),
        }
    }

    fn status(&self) -> StatusCode {
        self.status
    }

    fn headers(&self) -> &HeaderMap {
        &self.headers
    }

    async fn json<T: DeserializeOwned>(self) -> serde_json::Result<T> {
        serde_json::from_slice(self.body.as_slice())
    }

    async fn bytes(mut self) -> Result<Vec<u8>> {
        Ok(std::mem::take(&mut *self.body))
    }

    async fn text(self) -> Result<String> {
        Ok(String::from_utf8_lossy(self.body.as_slice()).into_owned())
    }
}

impl fmt::Debug for HttpResponseSnapshot {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let header_names = self
            .headers
            .keys()
            .map(HeaderName::as_str)
            .collect::<Vec<_>>();
        formatter
            .debug_struct("HttpResponseSnapshot")
            .field("status", &self.status)
            .field("header_names", &header_names)
            .field("body_len", &self.body.len())
            .finish()
    }
}

#[derive(Clone)]
struct CloudHttpClient {
    executor: Arc<dyn HttpExecutor>,
}

impl CloudHttpClient {
    fn new(executor: Arc<dyn HttpExecutor>) -> Self {
        Self { executor }
    }

    fn get<U: IntoUrl>(&self, url: U) -> PendingHttpRequest {
        self.request(Method::GET, url)
    }

    fn post<U: IntoUrl>(&self, url: U) -> PendingHttpRequest {
        self.request(Method::POST, url)
    }

    fn put<U: IntoUrl>(&self, url: U) -> PendingHttpRequest {
        self.request(Method::PUT, url)
    }

    fn patch<U: IntoUrl>(&self, url: U) -> PendingHttpRequest {
        self.request(Method::PATCH, url)
    }

    fn delete<U: IntoUrl>(&self, url: U) -> PendingHttpRequest {
        self.request(Method::DELETE, url)
    }

    fn request<U: IntoUrl>(&self, method: Method, url: U) -> PendingHttpRequest {
        let request = url
            .into_url()
            .map(|url| HttpRequestSpec {
                method,
                url,
                headers: HeaderMap::new(),
                body: HttpRequestBody::Empty,
            })
            .map_err(normalize_network_error);
        PendingHttpRequest {
            executor: Arc::clone(&self.executor),
            request,
        }
    }
}

struct PendingHttpRequest {
    executor: Arc<dyn HttpExecutor>,
    request: Result<HttpRequestSpec>,
}

impl PendingHttpRequest {
    fn headers(mut self, headers: HeaderMap) -> Self {
        if let Ok(request) = &mut self.request {
            request.headers.extend(headers);
        }
        self
    }

    fn header<N, V>(mut self, name: N, value: V) -> Self
    where
        N: IntoHttpHeaderName,
        V: IntoHttpHeaderValue,
    {
        self.request = self.request.and_then(|mut request| {
            let name = name.into_http_header_name()?;
            let mut value = value.into_http_header_value()?;
            if name == AUTHORIZATION {
                value.set_sensitive(true);
            }
            request.headers.insert(name, value);
            Ok(request)
        });
        self
    }

    fn body(mut self, body: Vec<u8>) -> Self {
        if let Ok(request) = &mut self.request {
            // Request bodies may contain OAuth credentials or encrypted snapshots;
            // every replay copy therefore retains zeroizing ownership.
            request.body = HttpRequestBody::Bytes(Zeroizing::new(body));
        }
        self
    }

    fn form(mut self, fields: &[(&str, &str)]) -> Self {
        if let Ok(request) = &mut self.request {
            request
                .headers
                .entry(CONTENT_TYPE)
                .or_insert(HeaderValue::from_static(
                    "application/x-www-form-urlencoded",
                ));
            // OAuth form values can be authorization codes or refresh tokens, so
            // the replayable representation zeroizes every owned field.
            request.body = HttpRequestBody::Form(
                fields
                    .iter()
                    .map(|(name, value)| {
                        (
                            Zeroizing::new((*name).to_string()),
                            Zeroizing::new((*value).to_string()),
                        )
                    })
                    .collect(),
            );
        }
        self
    }

    fn query(mut self, pairs: &[(&str, &str)]) -> Self {
        if let Ok(request) = &mut self.request {
            request
                .url
                .query_pairs_mut()
                .extend_pairs(pairs.iter().copied());
        }
        self
    }

    fn into_parts(self) -> Result<(Arc<dyn HttpExecutor>, HttpRequestSpec)> {
        Ok((self.executor, self.request?))
    }
}

trait IntoHttpHeaderName {
    fn into_http_header_name(self) -> Result<HeaderName>;
}

impl IntoHttpHeaderName for HeaderName {
    fn into_http_header_name(self) -> Result<HeaderName> {
        Ok(self)
    }
}

impl IntoHttpHeaderName for &str {
    fn into_http_header_name(self) -> Result<HeaderName> {
        Ok(HeaderName::from_bytes(self.as_bytes())?)
    }
}

trait IntoHttpHeaderValue {
    fn into_http_header_value(self) -> Result<HeaderValue>;
}

impl IntoHttpHeaderValue for HeaderValue {
    fn into_http_header_value(self) -> Result<HeaderValue> {
        Ok(self)
    }
}

impl IntoHttpHeaderValue for &str {
    fn into_http_header_value(self) -> Result<HeaderValue> {
        Ok(HeaderValue::from_str(self)?)
    }
}

impl IntoHttpHeaderValue for String {
    fn into_http_header_value(self) -> Result<HeaderValue> {
        Ok(HeaderValue::from_str(&self)?)
    }
}

struct ReqwestHttpExecutor;

impl HttpExecutor for ReqwestHttpExecutor {
    fn execute(&self, request: HttpRequestSpec) -> HttpExecuteFuture<'_> {
        Box::pin(async move {
            let HttpRequestSpec {
                method,
                url,
                headers,
                body,
            } = request;
            let client = oxideterm_network_proxy::application_http_client()
                .map_err(|error| anyhow::anyhow!(error.to_string()))?;
            let mut request = client.request(method, url).headers(headers);
            request = match body {
                HttpRequestBody::Empty => request,
                HttpRequestBody::Bytes(mut bytes) => request.body(std::mem::take(&mut *bytes)),
                HttpRequestBody::Form(fields) => {
                    let fields = fields
                        .iter()
                        .map(|(name, value)| (name.as_str(), value.as_str()))
                        .collect::<Vec<_>>();
                    request.form(&fields)
                }
            };
            let response = request
                .timeout(Duration::from_secs(30))
                .send()
                .await
                .map_err(normalize_network_error)?;
            let status = response.status();
            let headers = response.headers().clone();
            let body = response
                .bytes()
                .await
                .map_err(normalize_network_error)?
                .to_vec();
            Ok(HttpResponseSnapshot::new(status, headers, body))
        })
    }
}

fn redacted_request_url(url: &Url) -> String {
    // Origin excludes user info while path-only formatting excludes query and
    // fragment credentials without cloning the original secret-bearing URL.
    format!("{}{}", url.origin().ascii_serialization(), url.path())
}

mod auth;
mod dropbox;
mod git;
mod github_gist;
mod google_drive;
mod http_json;
mod onedrive;
mod publications;
pub(crate) use publications::PublicationReads;
mod s3;
mod webdav;

pub use auth::{
    GithubDeviceCode, GithubDeviceTokenPoll, GoogleOauthStart, GoogleTokenRefresh,
    MicrosoftDeviceCode, MicrosoftDeviceTokenPoll, MicrosoftTokenRefresh,
};

#[derive(Clone)]
pub struct CloudSyncBackend {
    client: CloudHttpClient,
}

impl fmt::Debug for CloudSyncBackend {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("CloudSyncBackend").finish()
    }
}

impl Default for CloudSyncBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl CloudSyncBackend {
    pub fn new() -> Self {
        Self {
            client: CloudHttpClient::new(Arc::new(ReqwestHttpExecutor)),
        }
    }

    #[cfg(test)]
    fn with_http_executor(executor: Arc<dyn HttpExecutor>) -> Self {
        Self {
            client: CloudHttpClient::new(executor),
        }
    }

    pub async fn fetch_remote_metadata(
        &self,
        config: &CloudSyncSettings,
        secrets: &CloudSyncSecrets,
    ) -> Result<RemoteMetadata> {
        validate_namespace(config)?;
        match config.backend_type {
            BackendType::HttpJson => self.fetch_http_json_metadata(config, secrets).await,
            BackendType::Dropbox => self.fetch_dropbox_metadata(config, secrets).await,
            BackendType::OneDrive => self.fetch_onedrive_metadata(config, secrets).await,
            BackendType::GoogleDrive => self.fetch_google_drive_metadata(config, secrets).await,
            BackendType::GithubGist => self.fetch_gist_metadata(config, secrets).await,
            BackendType::Git => self.fetch_git_metadata(config, secrets).await,
            BackendType::S3 => self.fetch_s3_metadata(config, secrets).await,
            BackendType::Webdav => self.fetch_webdav_metadata(config, secrets).await,
        }
    }

    pub async fn upload_remote_snapshot(
        &self,
        config: &CloudSyncSettings,
        secrets: &CloudSyncSecrets,
        payload: RemoteSnapshotUpload,
    ) -> Result<RemoteWriteResult> {
        match config.backend_type {
            BackendType::HttpJson => {
                self.upload_http_json_snapshot(config, secrets, payload)
                    .await
            }
            BackendType::Dropbox => self.upload_dropbox_snapshot(config, secrets, payload).await,
            BackendType::OneDrive => {
                self.upload_onedrive_snapshot(config, secrets, payload)
                    .await
            }
            BackendType::GoogleDrive => {
                self.upload_google_drive_snapshot(config, secrets, payload)
                    .await
            }
            BackendType::GithubGist => self.upload_gist_snapshot(config, secrets, payload).await,
            BackendType::Git => self.upload_git_snapshot(config, secrets, payload).await,
            BackendType::S3 => self.upload_s3_snapshot(config, secrets, payload).await,
            BackendType::Webdav => self.upload_webdav_snapshot(config, secrets, payload).await,
        }
    }

    pub async fn write_remote_object(
        &self,
        config: &CloudSyncSettings,
        secrets: &CloudSyncSecrets,
        relative_path: &str,
        bytes: Vec<u8>,
        content_type: Option<&str>,
    ) -> Result<RemoteWriteResult> {
        match config.backend_type {
            BackendType::HttpJson => {
                self.write_http_json_object(config, secrets, relative_path, bytes, content_type)
                    .await
            }
            BackendType::Dropbox => {
                self.write_dropbox_object(config, secrets, relative_path, bytes, content_type)
                    .await
            }
            BackendType::OneDrive => {
                self.write_onedrive_object(
                    config,
                    secrets,
                    relative_path,
                    bytes,
                    content_type,
                    None,
                )
                .await
            }
            BackendType::GoogleDrive => {
                self.write_google_drive_object(
                    config,
                    secrets,
                    relative_path,
                    bytes,
                    content_type,
                    None,
                )
                .await
            }
            BackendType::GithubGist => {
                self.write_gist_object(config, secrets, relative_path, bytes)
                    .await
            }
            BackendType::Git => {
                self.write_git_object(config, secrets, relative_path, bytes)
                    .await
            }
            BackendType::S3 => {
                self.write_s3_object(config, secrets, relative_path, bytes, content_type)
                    .await
            }
            BackendType::Webdav => {
                self.write_webdav_object(config, secrets, relative_path, bytes, content_type)
                    .await
            }
        }
    }

    pub async fn read_remote_object(
        &self,
        config: &CloudSyncSettings,
        secrets: &CloudSyncSecrets,
        relative_path: &str,
    ) -> Result<Option<RemoteObject>> {
        match config.backend_type {
            BackendType::HttpJson => {
                self.read_http_json_object(config, secrets, relative_path)
                    .await
            }
            BackendType::Dropbox => {
                self.read_dropbox_object(config, secrets, relative_path)
                    .await
            }
            BackendType::OneDrive => {
                self.read_onedrive_object(config, secrets, relative_path)
                    .await
            }
            BackendType::GoogleDrive => {
                self.read_google_drive_object(config, secrets, relative_path)
                    .await
            }
            BackendType::GithubGist => self.read_gist_object(config, secrets, relative_path).await,
            BackendType::Git => self.read_git_object(config, secrets, relative_path).await,
            BackendType::S3 => self.read_s3_object(config, secrets, relative_path).await,
            BackendType::Webdav => {
                self.read_webdav_object(config, secrets, relative_path)
                    .await
            }
        }
    }

    pub async fn write_remote_metadata(
        &self,
        config: &CloudSyncSettings,
        secrets: &CloudSyncSecrets,
        metadata: &Value,
        expected_etag: Option<&str>,
    ) -> Result<RemoteWriteResult> {
        match config.backend_type {
            BackendType::HttpJson => {
                self.write_http_json_metadata(config, secrets, metadata)
                    .await
            }
            BackendType::OneDrive => {
                self.write_onedrive_metadata(config, secrets, metadata, expected_etag)
                    .await
            }
            BackendType::GoogleDrive => {
                self.write_google_drive_metadata(config, secrets, metadata, expected_etag)
                    .await
            }
            BackendType::GithubGist => {
                self.write_gist_metadata(config, secrets, metadata, expected_etag)
                    .await
            }
            _ => {
                self.write_remote_object(
                    config,
                    secrets,
                    "latest.json",
                    serde_json::to_vec(metadata)?,
                    Some("application/json"),
                )
                .await
            }
        }
    }

    pub async fn download_remote_snapshot(
        &self,
        config: &CloudSyncSettings,
        secrets: &CloudSyncSecrets,
    ) -> Result<RemoteSnapshotDownload> {
        let metadata = self.fetch_remote_metadata(config, secrets).await?;
        if !metadata.exists {
            bail!("remote_not_found: no remote snapshot found");
        }
        let metadata_source = match config.backend_type {
            BackendType::HttpJson => "HTTP JSON metadata",
            BackendType::Dropbox => "Dropbox metadata",
            BackendType::OneDrive => "OneDrive metadata",
            BackendType::GoogleDrive => "Google Drive metadata",
            BackendType::GithubGist => "GitHub Gist metadata",
            BackendType::Git => "Git metadata",
            BackendType::S3 => "S3 metadata",
            BackendType::Webdav => "WebDAV metadata",
        };
        assert_snapshot_size(metadata.content_length.unwrap_or(0), metadata_source)?;
        let object = match config.backend_type {
            BackendType::HttpJson => {
                self.download_http_json_snapshot_object(config, secrets)
                    .await?
            }
            BackendType::Dropbox => {
                self.download_dropbox_snapshot_object(config, secrets)
                    .await?
            }
            BackendType::OneDrive => {
                self.download_onedrive_snapshot_object(config, secrets, &metadata)
                    .await?
            }
            BackendType::GoogleDrive => {
                self.download_google_drive_snapshot_object(config, secrets, &metadata)
                    .await?
            }
            BackendType::GithubGist => {
                self.download_gist_snapshot_object(config, secrets, &metadata)
                    .await?
            }
            BackendType::Git => {
                self.download_git_snapshot_object(config, secrets, &metadata)
                    .await?
            }
            BackendType::S3 => {
                self.download_s3_snapshot_object(config, secrets, &metadata)
                    .await?
            }
            BackendType::Webdav => {
                self.download_webdav_snapshot_object(config, secrets)
                    .await?
            }
        };
        Ok(RemoteSnapshotDownload {
            metadata,
            bytes: object.bytes,
            response_etag: object.etag,
            last_modified: object.last_modified,
        })
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteMetadata {
    pub exists: bool,
    pub format: Option<String>,
    pub revision: Option<String>,
    pub etag: Option<String>,
    pub content_hash: Option<String>,
    pub uploaded_at: Option<String>,
    pub device_id: Option<String>,
    pub content_length: Option<u64>,
    pub section_revisions: Option<StructuredSectionRevisions>,
    pub scope: Option<crate::SyncScope>,
    pub sections: Option<Value>,
    pub content_type: Option<String>,
    pub blob_path: Option<String>,
    pub blob_key: Option<String>,
}

#[derive(Clone, Debug)]
pub struct RemoteUploadObject {
    pub path: String,
    pub bytes: Vec<u8>,
}

impl RemoteMetadata {
    pub fn missing() -> Self {
        Self {
            exists: false,
            content_length: Some(0),
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug)]
pub struct RemoteSnapshotUpload {
    pub revision: String,
    pub device_id: String,
    pub uploaded_at: String,
    pub bytes: Vec<u8>,
    pub etag: Option<String>,
    pub previous_etag: Option<String>,
    pub section_revisions: Option<StructuredSectionRevisions>,
}

impl RemoteSnapshotUpload {
    fn metadata_json(&self) -> Value {
        json!({
            "revision": self.revision,
            "etag": self.etag,
            "deviceId": self.device_id,
            "uploadedAt": self.uploaded_at,
            "contentLength": self.bytes.len(),
            "sectionRevisions": self.section_revisions,
            "contentType": OXIDE_CONTENT_TYPE,
            "encryption": { "scheme": "oxide-v1" },
        })
    }

    fn metadata_json_with_blob_path(&self, blob_path: &str) -> Value {
        let mut metadata = self.metadata_json();
        metadata["blobPath"] = Value::String(blob_path.to_string());
        metadata
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RemoteWriteResult {
    pub revision: String,
    pub etag: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RemoteObject {
    pub bytes: Vec<u8>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub content_type: Option<String>,
}

#[derive(Clone, Debug)]
pub struct RemoteSnapshotDownload {
    pub metadata: RemoteMetadata,
    pub bytes: Vec<u8>,
    pub response_etag: Option<String>,
    pub last_modified: Option<String>,
}

fn validate_namespace(config: &CloudSyncSettings) -> Result<()> {
    if config.namespace.trim().is_empty()
        && !matches!(
            config.backend_type,
            BackendType::S3 | BackendType::Git | BackendType::GithubGist | BackendType::GoogleDrive
        )
    {
        bail!("missing_namespace: cloud sync namespace is not configured");
    }
    Ok(())
}

fn require_endpoint(config: &CloudSyncSettings) -> Result<()> {
    if config.endpoint.trim().is_empty() {
        bail!("missing_endpoint: cloud sync endpoint is not configured");
    }
    Ok(())
}

fn normalize_remote_metadata(value: Value, etag: Option<String>) -> Result<RemoteMetadata> {
    let explicit_section_revisions = value
        .get("sectionRevisions")
        .cloned()
        .map(serde_json::from_value)
        .transpose()?;
    let section_revisions =
        normalize_structured_section_revisions(explicit_section_revisions, value.get("sections"));
    Ok(RemoteMetadata {
        exists: value.get("exists").and_then(Value::as_bool).unwrap_or(true),
        format: value
            .get("format")
            .and_then(Value::as_str)
            .map(str::to_string),
        revision: value
            .get("revision")
            .and_then(Value::as_str)
            .map(str::to_string),
        etag: etag.or_else(|| {
            value
                .get("etag")
                .and_then(Value::as_str)
                .map(str::to_string)
        }),
        content_hash: value
            .get("etag")
            .and_then(Value::as_str)
            .map(str::to_string),
        uploaded_at: value
            .get("uploadedAt")
            .and_then(Value::as_str)
            .map(str::to_string),
        device_id: value
            .get("deviceId")
            .and_then(Value::as_str)
            .map(str::to_string),
        content_length: value.get("contentLength").and_then(Value::as_u64),
        section_revisions,
        scope: value
            .get("scope")
            .cloned()
            .map(serde_json::from_value)
            .transpose()?,
        sections: value.get("sections").cloned(),
        content_type: value
            .get("contentType")
            .and_then(Value::as_str)
            .map(str::to_string),
        blob_path: value
            .get("blobPath")
            .and_then(Value::as_str)
            .map(str::to_string),
        blob_key: value
            .get("blobKey")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

fn normalize_structured_section_revisions(
    explicit: Option<StructuredSectionRevisions>,
    sections: Option<&Value>,
) -> Option<StructuredSectionRevisions> {
    let manifest_sections = sections
        .cloned()
        .and_then(|value| serde_json::from_value::<StructuredManifestSections>(value).ok());
    if explicit.is_none() && manifest_sections.is_none() {
        return None;
    }

    let mut revisions = explicit.unwrap_or_default();
    let Some(sections) = manifest_sections else {
        return Some(revisions);
    };

    // Older HTTP JSON servers retained only a subset of sectionRevisions, while the full
    // structured manifest remained available in sections. Recover only missing values so an
    // explicit provider revision always wins.
    revisions.connections = revisions
        .connections
        .or_else(|| sections.connections.map(|entry| entry.revision));
    revisions.forwards = revisions
        .forwards
        .or_else(|| sections.forwards.map(|entry| entry.revision));
    revisions.quick_commands = revisions
        .quick_commands
        .or_else(|| sections.quick_commands.map(|entry| entry.revision));
    revisions.serial_profiles = revisions
        .serial_profiles
        .or_else(|| sections.serial_profiles.map(|entry| entry.revision));
    revisions.container_profiles = revisions
        .container_profiles
        .or_else(|| sections.container_profiles.map(|entry| entry.revision));
    revisions.ble_profiles = revisions
        .ble_profiles
        .or_else(|| sections.ble_profiles.map(|entry| entry.revision));
    revisions.telnet_profiles = revisions
        .telnet_profiles
        .or_else(|| sections.telnet_profiles.map(|entry| entry.revision));
    revisions.mosh_profiles = revisions
        .mosh_profiles
        .or_else(|| sections.mosh_profiles.map(|entry| entry.revision));
    revisions.et_profiles = revisions
        .et_profiles
        .or_else(|| sections.et_profiles.map(|entry| entry.revision));
    revisions.remote_desktop_profiles = revisions
        .remote_desktop_profiles
        .or_else(|| sections.remote_desktop_profiles.map(|entry| entry.revision));
    revisions.sensitive_credentials = revisions
        .sensitive_credentials
        .or_else(|| sections.sensitive_credentials.map(|entry| entry.revision));
    for (section_id, entry) in sections.app_settings {
        revisions
            .app_settings
            .entry(section_id)
            .or_insert(entry.revision);
    }
    for (plugin_id, entry) in sections.plugin_settings {
        revisions
            .plugin_settings
            .entry(plugin_id)
            .or_insert(entry.revision);
    }
    Some(revisions)
}

async fn response_to_object(response: HttpResponseSnapshot, source: &str) -> Result<RemoteObject> {
    if let Some(content_length) = response
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
    {
        assert_snapshot_size(content_length, source)?;
    }
    let etag = response
        .headers()
        .get(ETAG)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let last_modified = response
        .headers()
        .get("Last-Modified")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let bytes = response.bytes().await?.to_vec();
    assert_snapshot_size(bytes.len() as u64, source)?;
    Ok(RemoteObject {
        bytes,
        etag,
        last_modified,
        content_type,
    })
}

async fn execute_cloud_request(request: PendingHttpRequest) -> Result<HttpResponseSnapshot> {
    let (executor, request) = request.into_parts()?;
    for attempt in 0..CLOUD_REQUEST_MAX_RETRY_ATTEMPTS {
        let response = executor.execute(request.clone()).await?;
        if !cloud_response_should_retry(response.status()) {
            return Ok(response);
        }
        if attempt + 1 >= CLOUD_REQUEST_MAX_RETRY_ATTEMPTS {
            return Ok(response);
        }
        let delay = cloud_retry_delay(&response, attempt);
        tokio::time::sleep(delay).await;
    }
    unreachable!("cloud request retry loop always returns");
}

fn normalize_network_error(error: reqwest::Error) -> anyhow::Error {
    // Remote endpoints can be user-provided and may contain credential-bearing
    // query strings; strip URLs before surfacing reqwest transport errors.
    let error = error.without_url();
    if error.is_connect() || error.is_timeout() || error.is_request() {
        anyhow::anyhow!("network_request_failed: {}", error)
    } else {
        anyhow::Error::new(error)
    }
}

fn cloud_response_should_retry(status: StatusCode) -> bool {
    matches!(
        status,
        StatusCode::TOO_MANY_REQUESTS
            | StatusCode::SERVICE_UNAVAILABLE
            | StatusCode::GATEWAY_TIMEOUT
    )
}

fn cloud_retry_delay(response: &HttpResponseSnapshot, attempt: usize) -> Duration {
    response
        .headers()
        .get(RETRY_AFTER)
        .and_then(|value| value.to_str().ok())
        .and_then(parse_retry_after)
        .unwrap_or_else(|| Duration::from_secs(1 << attempt))
        .min(CLOUD_REQUEST_MAX_RETRY_AFTER)
}

fn parse_retry_after(value: &str) -> Option<Duration> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    let retry_at = DateTime::parse_from_rfc2822(value)
        .ok()?
        .with_timezone(&Utc);
    let now = Utc::now();
    if retry_at <= now {
        return Some(Duration::ZERO);
    }
    retry_at.signed_duration_since(now).to_std().ok()
}

async fn response_write_result(response: HttpResponseSnapshot) -> RemoteWriteResult {
    RemoteWriteResult {
        revision: String::new(),
        etag: response
            .headers()
            .get(ETAG)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string),
    }
}

fn assert_snapshot_size(size: u64, source: &str) -> Result<()> {
    if size > crate::MAX_REMOTE_SNAPSHOT_BYTES as u64 {
        bail!(
            "snapshot_too_large: remote snapshot from {source} is too large ({size} bytes, max {} bytes)",
            crate::MAX_REMOTE_SNAPSHOT_BYTES
        );
    }
    Ok(())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

fn insert_header(headers: &mut HeaderMap, name: &str, value: &str) -> Result<()> {
    let name = HeaderName::from_bytes(name.as_bytes())?;
    let mut value = HeaderValue::from_str(value)?;
    if name == AUTHORIZATION {
        // Mark auth values sensitive so even incidental HeaderMap Debug output
        // redacts credentials before the request-spec boundary takes ownership.
        value.set_sensitive(true);
    }
    headers.insert(name, value);
    Ok(())
}

fn digest_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn insert_bearer_auth_header(headers: &mut HeaderMap, token: &str) -> Result<()> {
    // Authorization headers must be copied into reqwest's HeaderMap, but the
    // formatted bearer string should not remain in a plain temporary String.
    let value = Zeroizing::new(format!("Bearer {token}"));
    insert_header(headers, AUTHORIZATION.as_str(), value.as_str())
}

fn insert_basic_auth_header(headers: &mut HeaderMap, username: &str, password: &str) -> Result<()> {
    // Basic auth material briefly combines username and password before base64
    // encoding; keep both staging strings zeroized after HeaderMap takes a copy.
    let credentials = Zeroizing::new(format!("{username}:{password}"));
    let encoded = Zeroizing::new(BASE64.encode(credentials.as_bytes()));
    let value = Zeroizing::new(format!("Basic {}", encoded.as_str()));
    insert_header(headers, AUTHORIZATION.as_str(), value.as_str())
}

fn trim_trailing_slash(value: &str) -> String {
    value.trim_end_matches('/').to_string()
}

fn trim_slashes(value: &str) -> String {
    value.trim_matches('/').to_string()
}

fn join_url(base: &str, path: &str) -> String {
    format!(
        "{}/{}",
        trim_trailing_slash(base),
        path.trim_start_matches('/')
    )
}

fn encode_component(value: &str) -> String {
    value
        .bytes()
        .flat_map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                vec![byte as char]
            }
            _ => format!("%{byte:02X}").chars().collect(),
        })
        .collect()
}

fn encode_path_segments(path: &str) -> String {
    trim_slashes(path)
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(encode_component)
        .collect::<Vec<_>>()
        .join("/")
}

fn sanitize_remote_object_name(value: &str) -> String {
    // OneDrive and Google Drive both encode revision identifiers as portable
    // object names, so the normalization rule belongs to their shared boundary.
    let sanitized = value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.') {
                character
            } else {
                '-'
            }
        })
        .collect::<String>();
    if sanitized.is_empty() {
        "snapshot".to_string()
    } else {
        sanitized
    }
}

fn google_drive_query_literal(value: &str) -> String {
    let escaped = value.replace('\\', "\\\\").replace('\'', "\\'");
    format!("'{escaped}'")
}

fn provider_http_auth_headers(
    config: &CloudSyncSettings,
    secrets: &CloudSyncSecrets,
) -> Result<HeaderMap> {
    let mut headers = HeaderMap::new();
    if backend_uses_token(&config.backend_type, &config.auth_mode)
        && let Some(token) = secrets.token.as_ref().map(|value| value.as_str())
    {
        insert_bearer_auth_header(&mut headers, token)?;
    }
    if backend_uses_basic(&config.backend_type, &config.auth_mode)
        && let (Some(username), Some(password)) = (
            secrets.basic_username.as_ref().map(|value| value.as_str()),
            secrets.basic_password.as_ref().map(|value| value.as_str()),
        )
    {
        insert_basic_auth_header(&mut headers, username, password)?;
    }
    Ok(headers)
}

#[cfg(test)]
mod tests {
    use std::{collections::VecDeque, sync::Mutex};

    use super::*;

    #[tokio::test]
    async fn oss_s3_sync_lists_pages_publishes_verifies_and_deletes_in_the_bucket_host() {
        let bytes = b"encrypted-publication-fixture".to_vec();
        let pending = crate::sync_v3::PendingPublication {
            path: format!(
                "sync-v3/{}/2-{}.oxide-v4",
                uuid::Uuid::from_u128(1),
                sha256_hex(&bytes).trim_start_matches("sha256:")
            ),
            bytes: bytes.clone(),
        };
        let old_path = format!(
            "sync-v3/{}/1-{}.oxide",
            uuid::Uuid::from_u128(1),
            "a".repeat(64)
        );
        let xml_response = |xml: String| {
            HttpResponseSnapshot::new(StatusCode::OK, HeaderMap::new(), xml.into_bytes())
        };
        let executor = Arc::new(FakeHttpExecutor::new([
            xml_response(format!(
                "<ListBucketResult><Contents><Key>team/default/{old_path}</Key></Contents><IsTruncated>true</IsTruncated><NextContinuationToken>page/2+token=</NextContinuationToken></ListBucketResult>"
            )),
            xml_response(format!(
                "<ListBucketResult><Contents><Key>team/default/{}</Key></Contents><IsTruncated>false</IsTruncated></ListBucketResult>",
                pending.path
            )),
            response(StatusCode::NOT_FOUND, HeaderMap::new(), Value::Null),
            response(StatusCode::OK, HeaderMap::new(), Value::Null),
            HttpResponseSnapshot::new(StatusCode::OK, HeaderMap::new(), bytes.clone()),
            response(StatusCode::NO_CONTENT, HeaderMap::new(), Value::Null),
        ]));
        let backend = CloudSyncBackend::with_http_executor(executor.clone());
        let config = CloudSyncSettings {
            backend_type: BackendType::S3,
            endpoint: "https://s3.oss-cn-hangzhou.aliyuncs.com".into(),
            s3_bucket: "oxide-test".into(),
            s3_region: "cn-hangzhou".into(),
            namespace: "team/default".into(),
            ..Default::default()
        };
        let secrets = CloudSyncSecrets {
            access_key_id: Some(Zeroizing::new("oss-test-access-key".into())),
            secret_access_key: Some(Zeroizing::new("oss-test-secret-key".into())),
            session_token: Some(Zeroizing::new("oss-test-session-token".into())),
            ..Default::default()
        };
        assert_eq!(
            backend
                .list_publications(&config, &secrets)
                .await
                .unwrap()
                .iter()
                .map(|id| id.path())
                .collect::<Vec<_>>(),
            [old_path.clone(), pending.path.clone()]
        );
        backend
            .publish_replica(&config, &secrets, &pending)
            .await
            .unwrap();
        backend
            .delete_publication(
                &config,
                &secrets,
                &crate::sync_v3::PublicationId::parse(&old_path).unwrap(),
            )
            .await
            .unwrap();
        let requests = executor.requests();
        assert_eq!(
            requests
                .iter()
                .map(|request| request.method.clone())
                .collect::<Vec<_>>(),
            [
                Method::GET,
                Method::GET,
                Method::GET,
                Method::PUT,
                Method::GET,
                Method::DELETE
            ]
        );
        for request in &requests {
            assert_eq!(
                request.url.host_str(),
                Some("oxide-test.s3.oss-cn-hangzhou.aliyuncs.com")
            );
            assert_eq!(
                request.headers["x-amz-security-token"],
                "oss-test-session-token"
            );
        }
        assert_eq!(requests[0].url.path(), "/");
        assert_eq!(
            requests[0].url.query_pairs().collect::<Vec<_>>(),
            [
                ("list-type".into(), "2".into()),
                ("prefix".into(), "team/default/sync-v3/".into())
            ]
        );
        assert_eq!(
            requests[1].url.query_pairs().collect::<Vec<_>>(),
            [
                ("list-type".into(), "2".into()),
                ("prefix".into(), "team/default/sync-v3/".into()),
                ("continuation-token".into(), "page/2+token=".into())
            ]
        );
        for request in &requests[2..5] {
            assert_eq!(
                request.url.path(),
                format!("/team/default/{}", pending.path)
            );
        }
        assert_eq!(requests[5].url.path(), format!("/team/default/{old_path}"));
        // The expected canonical request fixes OSS's host, root listing path,
        // and encoded query independently of the URL/signing implementation.
        use hmac::Mac;
        let amz_date = requests[0].headers["x-amz-date"].to_str().unwrap();
        let date = &amz_date[..8];
        let empty_hash = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let signed_headers = "host;x-amz-content-sha256;x-amz-date;x-amz-security-token";
        let canonical = format!(
            "GET\n/\nlist-type=2&prefix=team%2Fdefault%2Fsync-v3%2F\nhost:oxide-test.s3.oss-cn-hangzhou.aliyuncs.com\nx-amz-content-sha256:{empty_hash}\nx-amz-date:{amz_date}\nx-amz-security-token:oss-test-session-token\n\n{signed_headers}\n{empty_hash}"
        );
        let scope = format!("{date}/cn-hangzhou/s3/aws4_request");
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
            sha256_hex(canonical.as_bytes()).trim_start_matches("sha256:")
        );
        let mut key = Zeroizing::new(b"AWS4oss-test-secret-key".to_vec());
        for message in [date, "cn-hangzhou", "s3", "aws4_request", &string_to_sign] {
            let mut mac = hmac::Hmac::<Sha256>::new_from_slice(key.as_slice()).unwrap();
            mac.update(message.as_bytes());
            key = Zeroizing::new(mac.finalize().into_bytes().to_vec());
        }
        let signature = key
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let expected_authorization = Zeroizing::new(format!(
            "AWS4-HMAC-SHA256 Credential=oss-test-access-key/{scope}, SignedHeaders={signed_headers}, Signature={signature}"
        ));
        assert_eq!(
            requests[0].headers[AUTHORIZATION],
            expected_authorization.as_str()
        );
        match &requests[3].body {
            HttpRequestBody::Bytes(body) => assert_eq!(body.as_slice(), bytes),
            _ => panic!("publication must upload the encrypted bytes"),
        }
    }

    #[tokio::test]
    async fn v3_enumeration_follows_pages_and_publication_verifies_bytes_after_write_error() {
        let path = format!(
            "sync-v3/{}/1-{}.oxide",
            uuid::Uuid::from_u128(1),
            "a".repeat(64)
        );
        let bytes = b"encrypted-publication-fixture".to_vec();
        let pending = crate::sync_v3::PendingPublication {
            path: format!(
                "sync-v3/{}/2-{}.oxide",
                uuid::Uuid::from_u128(1),
                sha256_hex(&bytes).trim_start_matches("sha256:")
            ),
            bytes: bytes.clone(),
        };
        let executor = Arc::new(FakeHttpExecutor::new([
            response(
                StatusCode::OK,
                HeaderMap::new(),
                json!({"objects":[{"path":path}], "nextCursor":"page/2"}),
            ),
            response(
                StatusCode::OK,
                HeaderMap::new(),
                json!({"objects":[{"path":pending.path}]}),
            ),
            response(StatusCode::NOT_FOUND, HeaderMap::new(), Value::Null),
            response(
                StatusCode::BAD_REQUEST,
                HeaderMap::new(),
                json!({"error":{"message":"response lost after storage"}}),
            ),
            HttpResponseSnapshot::new(StatusCode::OK, HeaderMap::new(), bytes.clone()),
        ]));
        let backend = CloudSyncBackend::with_http_executor(executor.clone());
        let config = CloudSyncSettings {
            backend_type: BackendType::HttpJson,
            endpoint: "https://sync.test".into(),
            namespace: "team".into(),
            auth_mode: crate::AuthMode::None,
            ..Default::default()
        };
        let secrets = CloudSyncSecrets::default();
        assert_eq!(
            backend
                .list_publications(&config, &secrets)
                .await
                .unwrap()
                .iter()
                .map(|id| id.path())
                .collect::<Vec<_>>(),
            [path, pending.path.clone()]
        );
        backend
            .publish_replica(&config, &secrets, &pending)
            .await
            .unwrap();
        let requests = executor.requests();
        assert!(
            requests[1]
                .url
                .query_pairs()
                .any(|(key, value)| key == "cursor" && value == "page/2")
        );
        assert_eq!(
            requests
                .iter()
                .map(|request| request.method.clone())
                .collect::<Vec<_>>(),
            [
                Method::GET,
                Method::GET,
                Method::GET,
                Method::PUT,
                Method::GET
            ]
        );
        match &requests[3].body {
            HttpRequestBody::Bytes(body) => assert_eq!(body.as_slice(), bytes),
            _ => panic!("expected publication bytes"),
        }
        assert!(requests[3].url.path().ends_with(&pending.path));
    }

    #[tokio::test]
    async fn v3_http_json_requires_listing_and_webdav_reads_writer_directories() {
        let writer = uuid::Uuid::from_u128(12);
        let filename = format!("1-{}.oxide", "b".repeat(64));
        let executor = Arc::new(FakeHttpExecutor::new([
            response(StatusCode::NOT_FOUND, HeaderMap::new(), Value::Null),
            HttpResponseSnapshot::new(StatusCode::MULTI_STATUS, HeaderMap::new(), format!("<d:multistatus xmlns:d='DAV:'><d:response><d:href>/team/sync-v3/</d:href></d:response><d:response><d:href>/team/sync-v3/{writer}/</d:href></d:response></d:multistatus>").into_bytes()),
            HttpResponseSnapshot::new(StatusCode::MULTI_STATUS, HeaderMap::new(), format!("<d:multistatus xmlns:d='DAV:'><d:response><d:href>/team/sync-v3/{writer}/{filename}</d:href></d:response></d:multistatus>").into_bytes()),
        ]));
        let backend = CloudSyncBackend::with_http_executor(executor.clone());
        let mut config = CloudSyncSettings {
            backend_type: BackendType::HttpJson,
            endpoint: "https://sync.test".into(),
            namespace: "team".into(),
            auth_mode: crate::AuthMode::None,
            ..Default::default()
        };
        let secrets = CloudSyncSecrets::default();
        assert!(
            backend
                .list_publications(&config, &secrets)
                .await
                .unwrap_err()
                .to_string()
                .starts_with("sync_protocol_upgrade_required:")
        );
        config.backend_type = BackendType::Webdav;
        assert_eq!(
            backend.list_publications(&config, &secrets).await.unwrap()[0].path(),
            format!("sync-v3/{writer}/{filename}")
        );
        let requests = executor.requests();
        assert_eq!(requests[1].headers["Depth"], "1");
        assert_eq!(requests[2].url.path(), format!("/team/sync-v3/{writer}/"));
    }

    #[tokio::test]
    async fn webdav_first_publication_recovers_from_missing_namespace_conflict() {
        for namespace in ["team", "team/nested"] {
            let bytes = b"first encrypted publication".to_vec();
            let pending = crate::sync_v3::PendingPublication {
                path: format!(
                    "sync-v3/{}/1-{}.oxide",
                    uuid::Uuid::from_u128(1),
                    sha256_hex(&bytes).trim_start_matches("sha256:")
                ),
                bytes: bytes.clone(),
            };
            let mut statuses = vec![StatusCode::CONFLICT];
            if namespace.contains('/') {
                statuses.push(StatusCode::CONFLICT);
            }
            statuses.push(StatusCode::NOT_FOUND);
            let read_count = statuses.len();
            statuses.push(StatusCode::CONFLICT);
            statuses.extend(std::iter::repeat_n(
                StatusCode::CREATED,
                namespace.split('/').count() + 3,
            ));
            let executor = Arc::new(FakeHttpExecutor::new(
                statuses
                    .into_iter()
                    .map(|status| response(status, HeaderMap::new(), Value::Null))
                    .chain([HttpResponseSnapshot::new(
                        StatusCode::OK,
                        HeaderMap::new(),
                        bytes.clone(),
                    )]),
            ));
            let backend = CloudSyncBackend::with_http_executor(executor.clone());
            let config = CloudSyncSettings {
                backend_type: BackendType::Webdav,
                endpoint: "https://sync.test/dav/".into(),
                namespace: namespace.into(),
                auth_mode: crate::AuthMode::None,
                ..Default::default()
            };
            let secrets = CloudSyncSecrets::default();
            assert_eq!(
                backend.list_publications(&config, &secrets).await.unwrap(),
                Vec::new(),
                "{namespace}"
            );
            let requests = executor.requests();
            let mut expected_reads = vec![(format!("/dav/{namespace}/sync-v3/"), "1")];
            if namespace.contains('/') {
                expected_reads.push(("/dav/team/nested".into(), "0"));
            }
            expected_reads.push(("/dav/team".into(), "0"));
            assert_eq!(requests.len(), read_count);
            for (request, (path, depth)) in requests.iter().zip(expected_reads) {
                assert_eq!(request.method.as_str(), "PROPFIND");
                assert_eq!(request.url.path(), path);
                assert_eq!(request.headers["Depth"], depth);
            }

            backend
                .publish_replica(&config, &secrets, &pending)
                .await
                .unwrap();
            let requests = executor.requests();
            let object_path = format!("/dav/{namespace}/{}", pending.path);
            let mut expected_writes =
                vec![("GET", object_path.clone()), ("MKCOL", "/dav/team".into())];
            if namespace.contains('/') {
                expected_writes.push(("MKCOL", "/dav/team/nested".into()));
            }
            expected_writes.extend([
                ("MKCOL", format!("/dav/{namespace}/sync-v3")),
                (
                    "MKCOL",
                    format!("/dav/{namespace}/sync-v3/00000000-0000-0000-0000-000000000001"),
                ),
                ("PUT", object_path.clone()),
                ("GET", object_path),
            ]);
            assert_eq!(
                requests[read_count..]
                    .iter()
                    .map(|request| (request.method.as_str(), request.url.path().to_string()))
                    .collect::<Vec<_>>(),
                expected_writes
            );
            match &requests[requests.len() - 2].body {
                HttpRequestBody::Bytes(body) => {
                    assert_eq!(body.as_slice(), b"first encrypted publication")
                }
                _ => panic!("expected publication bytes"),
            }
        }
    }

    #[tokio::test]
    async fn webdav_enumeration_does_not_treat_other_conflicts_as_empty() {
        for (writer_conflict, namespace_status) in [
            (false, StatusCode::MULTI_STATUS),
            (false, StatusCode::FORBIDDEN),
            (false, StatusCode::UNAUTHORIZED),
            (false, StatusCode::CONFLICT),
            (true, StatusCode::NOT_FOUND),
        ] {
            let mut responses = Vec::new();
            if writer_conflict {
                responses.push(HttpResponseSnapshot::new(
                    StatusCode::MULTI_STATUS,
                    HeaderMap::new(),
                    b"<d:multistatus xmlns:d='DAV:'><d:response><d:href>/dav/team/sync-v3/00000000-0000-0000-0000-000000000001/</d:href></d:response></d:multistatus>".to_vec(),
                ));
            }
            responses.extend([
                response(StatusCode::CONFLICT, HeaderMap::new(), Value::Null),
                response(namespace_status, HeaderMap::new(), Value::Null),
            ]);
            let executor = Arc::new(FakeHttpExecutor::new(responses));
            let backend = CloudSyncBackend::with_http_executor(executor.clone());
            let config = CloudSyncSettings {
                backend_type: BackendType::Webdav,
                endpoint: "https://sync.test/dav/".into(),
                namespace: "team".into(),
                auth_mode: crate::AuthMode::None,
                ..Default::default()
            };
            assert_eq!(
                backend
                    .list_publications(&config, &CloudSyncSecrets::default())
                    .await
                    .unwrap_err()
                    .to_string(),
                "WebDAV cannot enumerate sync snapshots (409)"
            );
            assert_eq!(
                executor
                    .requests()
                    .iter()
                    .map(|request| (request.method.as_str(), request.url.path().to_string()))
                    .collect::<Vec<_>>(),
                [
                    ("PROPFIND", "/dav/team/sync-v3/".into()),
                    (
                        "PROPFIND",
                        if writer_conflict {
                            "/dav/team/sync-v3/00000000-0000-0000-0000-000000000001/".into()
                        } else {
                            "/dav/team".into()
                        }
                    ),
                ]
            );
        }
    }

    #[derive(Clone)]
    struct FakeHttpExecutor {
        state: Arc<Mutex<FakeHttpState>>,
    }

    struct FakeHttpState {
        requests: Vec<HttpRequestSpec>,
        responses: VecDeque<HttpResponseSnapshot>,
    }

    impl FakeHttpExecutor {
        fn new(responses: impl IntoIterator<Item = HttpResponseSnapshot>) -> Self {
            Self {
                state: Arc::new(Mutex::new(FakeHttpState {
                    requests: Vec::new(),
                    responses: responses.into_iter().collect(),
                })),
            }
        }

        fn requests(&self) -> Vec<HttpRequestSpec> {
            self.state.lock().unwrap().requests.clone()
        }
    }

    impl HttpExecutor for FakeHttpExecutor {
        fn execute(&self, request: HttpRequestSpec) -> HttpExecuteFuture<'_> {
            Box::pin(async move {
                let mut state = self.state.lock().unwrap();
                state.requests.push(request);
                state
                    .responses
                    .pop_front()
                    .context("fake HTTP executor has no queued response")
            })
        }
    }

    fn response(status: StatusCode, headers: HeaderMap, body: Value) -> HttpResponseSnapshot {
        HttpResponseSnapshot::new(status, headers, serde_json::to_vec(&body).unwrap())
    }

    fn onedrive_test_config() -> CloudSyncSettings {
        CloudSyncSettings {
            backend_type: BackendType::OneDrive,
            ..CloudSyncSettings::default()
        }
    }

    fn onedrive_test_secrets() -> CloudSyncSecrets {
        CloudSyncSecrets {
            token: Some(Zeroizing::new("onedrive-test-token".to_string())),
            ..CloudSyncSecrets::default()
        }
    }

    fn request_json_body(request: &HttpRequestSpec) -> Value {
        match &request.body {
            HttpRequestBody::Bytes(bytes) => serde_json::from_slice(bytes.as_slice()).unwrap(),
            _ => panic!("request must contain a JSON byte body"),
        }
    }

    #[test]
    fn retry_after_delay_accepts_seconds_caps_wait_and_falls_back_for_invalid_values() {
        assert_eq!(parse_retry_after("2"), Some(Duration::from_secs(2)));
        assert!(parse_retry_after("not a retry-after").is_none());
        for (header, expected) in [("2", 2), ("120", 30), ("not a retry-after", 4)] {
            let mut headers = HeaderMap::new();
            headers.insert(RETRY_AFTER, HeaderValue::from_static(header));
            let response = response(StatusCode::SERVICE_UNAVAILABLE, headers, Value::Null);
            assert_eq!(
                cloud_retry_delay(&response, 2),
                Duration::from_secs(expected)
            );
        }
    }

    #[tokio::test]
    async fn http_json_upload_builds_authenticated_replayable_request() {
        let mut response_headers = HeaderMap::new();
        response_headers.insert(ETAG, HeaderValue::from_static("revision-etag"));
        let executor = Arc::new(FakeHttpExecutor::new([response(
            StatusCode::CREATED,
            response_headers,
            Value::Null,
        )]));
        let backend = CloudSyncBackend::with_http_executor(executor.clone());
        let config = CloudSyncSettings {
            backend_type: BackendType::HttpJson,
            auth_mode: crate::AuthMode::Bearer,
            endpoint: "https://sync.example.test/root".to_string(),
            namespace: "team/default".to_string(),
            ..CloudSyncSettings::default()
        };
        let secrets = CloudSyncSecrets {
            token: Some(Zeroizing::new("provider-secret-token".to_string())),
            ..CloudSyncSecrets::default()
        };

        let result = backend
            .write_remote_object(
                &config,
                &secrets,
                "objects/item.json",
                b"encrypted-object".to_vec(),
                Some("application/json"),
            )
            .await
            .unwrap();

        assert_eq!(result.etag.as_deref(), Some("revision-etag"));
        let requests = executor.requests();
        assert_eq!(requests.len(), 1);
        let request = &requests[0];
        assert_eq!(request.method, Method::PUT);
        assert_eq!(
            request.url.as_str(),
            "https://sync.example.test/root/v1/namespaces/team%2Fdefault/objects/objects/item.json"
        );
        assert_eq!(
            request
                .headers
                .get(AUTHORIZATION)
                .unwrap()
                .to_str()
                .unwrap(),
            "Bearer provider-secret-token"
        );
        assert!(request.headers.get(AUTHORIZATION).unwrap().is_sensitive());
        assert_eq!(
            request.headers.get(CONTENT_TYPE).unwrap(),
            "application/json"
        );
        match &request.body {
            HttpRequestBody::Bytes(bytes) => assert_eq!(bytes.as_slice(), b"encrypted-object"),
            _ => panic!("HTTP JSON upload must use a byte body"),
        }
        let debug = format!("{request:?} {:?}", request.headers);
        assert!(!debug.contains("provider-secret-token"));
        assert!(!debug.contains("encrypted-object"));
    }

    #[tokio::test]
    async fn git_repository_requests_identify_the_client_with_user_agent() {
        // GitHub's REST API answers requests without a User-Agent with 403
        // before authentication is considered.
        let executor = Arc::new(FakeHttpExecutor::new([response(
            StatusCode::NOT_FOUND,
            HeaderMap::new(),
            Value::Null,
        )]));
        let backend = CloudSyncBackend::with_http_executor(executor.clone());
        let config = CloudSyncSettings {
            backend_type: BackendType::Git,
            git_repository: "owner/repo".to_string(),
            ..CloudSyncSettings::default()
        };
        let secrets = CloudSyncSecrets {
            git_token: Some(Zeroizing::new("git-test-token".to_string())),
            ..CloudSyncSecrets::default()
        };

        let metadata = backend
            .fetch_remote_metadata(&config, &secrets)
            .await
            .unwrap();

        assert!(!metadata.exists);
        let requests = executor.requests();
        assert_eq!(requests.len(), 1);
        let request = &requests[0];
        assert_eq!(request.method, Method::GET);
        assert!(
            request
                .url
                .as_str()
                .starts_with("https://api.github.com/repos/owner/repo/contents/")
        );
        assert_eq!(request.headers.get(USER_AGENT).unwrap(), "OxideTerm");
    }

    #[tokio::test]
    async fn cloud_request_retries_retry_after_response_without_network() {
        let mut retry_headers = HeaderMap::new();
        retry_headers.insert(RETRY_AFTER, HeaderValue::from_static("0"));
        let executor = Arc::new(FakeHttpExecutor::new([
            response(
                StatusCode::SERVICE_UNAVAILABLE,
                retry_headers,
                json!({ "error": { "message": "try again" } }),
            ),
            response(
                StatusCode::OK,
                HeaderMap::new(),
                json!({ "revision": "revision-after-retry" }),
            ),
        ]));
        let backend = CloudSyncBackend::with_http_executor(executor.clone());
        let config = CloudSyncSettings {
            backend_type: BackendType::HttpJson,
            auth_mode: crate::AuthMode::None,
            endpoint: "https://sync.example.test".to_string(),
            namespace: "default".to_string(),
            ..CloudSyncSettings::default()
        };

        let metadata = backend
            .fetch_remote_metadata(&config, &CloudSyncSecrets::default())
            .await
            .unwrap();

        assert_eq!(metadata.revision.as_deref(), Some("revision-after-retry"));
        let requests = executor.requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].method, Method::GET);
        assert_eq!(requests[0].url, requests[1].url);
        assert!(matches!(requests[0].body, HttpRequestBody::Empty));
        assert!(matches!(requests[1].body, HttpRequestBody::Empty));
    }

    #[test]
    fn remote_metadata_recovers_revisions_from_structured_sections() {
        let metadata = normalize_remote_metadata(
            json!({
                "format": crate::STRUCTURED_MANIFEST_FORMAT,
                "revision": "manifest-revision",
                "sectionRevisions": {
                    "connections": "explicit-connections"
                },
                "sections": {
                    "connections": {
                        "revision": "derived-connections",
                        "path": "structured/connections/derived-connections.json",
                        "contentType": "application/json"
                    },
                    "quickCommands": {
                        "revision": "quick-commands-revision",
                        "path": "structured/quick-commands/quick-commands-revision.json",
                        "contentType": "application/json"
                    },
                    "remoteDesktopProfiles": {
                        "revision": "remote-desktop-revision",
                        "path": "structured/remote-desktop-profiles/remote-desktop-revision.json",
                        "contentType": "application/json"
                    }
                }
            }),
            None,
        )
        .unwrap();
        let revisions = metadata.section_revisions.expect("section revisions");

        assert_eq!(
            revisions.connections.as_deref(),
            Some("explicit-connections")
        );
        assert_eq!(
            revisions.quick_commands.as_deref(),
            Some("quick-commands-revision")
        );
        assert_eq!(
            revisions.remote_desktop_profiles.as_deref(),
            Some("remote-desktop-revision")
        );
    }

    #[tokio::test]
    async fn http_json_metadata_write_reads_json_etag() {
        let executor = Arc::new(FakeHttpExecutor::new([response(
            StatusCode::OK,
            HeaderMap::new(),
            json!({
                "ok": true,
                "revision": "manifest-revision",
                "etag": "metadata-etag"
            }),
        )]));
        let backend = CloudSyncBackend::with_http_executor(executor.clone());
        let config = CloudSyncSettings {
            backend_type: BackendType::HttpJson,
            endpoint: "https://sync.example.test".to_string(),
            namespace: "default".to_string(),
            ..CloudSyncSettings::default()
        };

        let result = backend
            .write_remote_metadata(
                &config,
                &CloudSyncSecrets::default(),
                &json!({ "revision": "manifest-revision" }),
                None,
            )
            .await
            .unwrap();

        assert_eq!(result.revision, "manifest-revision");
        assert_eq!(result.etag.as_deref(), Some("metadata-etag"));
        let requests = executor.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].method, Method::PUT);
        assert!(requests[0].url.path().ends_with("/metadata"));
    }

    #[tokio::test]
    async fn onedrive_write_initializes_app_root_and_creates_nested_parents_by_id() {
        let executor = Arc::new(FakeHttpExecutor::new([
            response(
                StatusCode::OK,
                HeaderMap::new(),
                json!({ "id": "app-root!id", "folder": {} }),
            ),
            response(
                StatusCode::NOT_FOUND,
                HeaderMap::new(),
                json!({ "error": { "code": "itemNotFound" } }),
            ),
            response(
                StatusCode::CREATED,
                HeaderMap::new(),
                json!({ "id": "sections!id", "folder": {} }),
            ),
            response(
                StatusCode::NOT_FOUND,
                HeaderMap::new(),
                json!({ "error": { "code": "itemNotFound" } }),
            ),
            response(
                StatusCode::CREATED,
                HeaderMap::new(),
                json!({ "id": "connections!id", "folder": {} }),
            ),
            response(
                StatusCode::CREATED,
                HeaderMap::new(),
                json!({ "eTag": "object-etag" }),
            ),
        ]));
        let backend = CloudSyncBackend::with_http_executor(executor.clone());

        let result = backend
            .write_remote_object(
                &onedrive_test_config(),
                &onedrive_test_secrets(),
                "sections/connections/item.oxide",
                b"encrypted-object".to_vec(),
                Some(OXIDE_CONTENT_TYPE),
            )
            .await
            .unwrap();

        assert_eq!(result.etag.as_deref(), Some("object-etag"));
        let requests = executor.requests();
        assert_eq!(requests.len(), 6);
        assert_eq!(requests[0].method, Method::GET);
        assert_eq!(requests[0].url.path(), "/v1.0/me/drive/special/approot");
        assert_eq!(
            requests[1].url.path(),
            "/v1.0/me/drive/special/approot:/sections"
        );
        assert_eq!(requests[2].method, Method::POST);
        assert_eq!(
            requests[2].url.path(),
            "/v1.0/me/drive/items/app-root%21id/children"
        );
        assert!(requests[2].url.query().is_none());
        assert_eq!(
            request_json_body(&requests[2]),
            json!({ "name": "sections", "folder": {} })
        );
        assert_eq!(
            requests[3].url.path(),
            "/v1.0/me/drive/special/approot:/sections/connections"
        );
        assert_eq!(requests[4].method, Method::POST);
        assert_eq!(
            requests[4].url.path(),
            "/v1.0/me/drive/items/sections%21id/children"
        );
        assert!(requests[4].url.query().is_none());
        assert_eq!(
            request_json_body(&requests[4]),
            json!({ "name": "connections", "folder": {} })
        );
        assert_eq!(requests[5].method, Method::PUT);
        assert_eq!(
            requests[5].url.path(),
            "/v1.0/me/drive/special/approot:/sections/connections/item.oxide:/content"
        );
        for request in &requests {
            assert!(request.headers.get(AUTHORIZATION).unwrap().is_sensitive());
            assert!(!format!("{request:?} {:?}", request.headers).contains("onedrive-test-token"));
        }
    }

    #[tokio::test]
    async fn onedrive_write_reuses_existing_parent_without_posting() {
        let executor = Arc::new(FakeHttpExecutor::new([
            response(
                StatusCode::OK,
                HeaderMap::new(),
                json!({ "id": "app-root-id", "folder": {} }),
            ),
            response(
                StatusCode::OK,
                HeaderMap::new(),
                json!({ "id": "objects-id", "folder": {} }),
            ),
            response(
                StatusCode::CREATED,
                HeaderMap::new(),
                json!({ "eTag": "object-etag" }),
            ),
        ]));
        let backend = CloudSyncBackend::with_http_executor(executor.clone());

        backend
            .write_remote_object(
                &onedrive_test_config(),
                &onedrive_test_secrets(),
                "objects/item.oxide",
                b"encrypted-object".to_vec(),
                Some(OXIDE_CONTENT_TYPE),
            )
            .await
            .unwrap();

        let requests = executor.requests();
        assert_eq!(requests.len(), 3);
        assert_eq!(requests[0].method, Method::GET);
        assert_eq!(requests[1].method, Method::GET);
        assert_eq!(requests[2].method, Method::PUT);
    }

    #[tokio::test]
    async fn onedrive_write_resolves_parent_created_during_lookup_race() {
        let executor = Arc::new(FakeHttpExecutor::new([
            response(
                StatusCode::OK,
                HeaderMap::new(),
                json!({ "id": "app-root-id", "folder": {} }),
            ),
            response(
                StatusCode::NOT_FOUND,
                HeaderMap::new(),
                json!({ "error": { "code": "itemNotFound" } }),
            ),
            response(
                StatusCode::CONFLICT,
                HeaderMap::new(),
                json!({ "error": { "code": "nameAlreadyExists" } }),
            ),
            response(
                StatusCode::OK,
                HeaderMap::new(),
                json!({ "id": "objects-id", "folder": {} }),
            ),
            response(
                StatusCode::CREATED,
                HeaderMap::new(),
                json!({ "eTag": "object-etag" }),
            ),
        ]));
        let backend = CloudSyncBackend::with_http_executor(executor.clone());

        backend
            .write_remote_object(
                &onedrive_test_config(),
                &onedrive_test_secrets(),
                "objects/item.oxide",
                b"encrypted-object".to_vec(),
                Some(OXIDE_CONTENT_TYPE),
            )
            .await
            .unwrap();

        let requests = executor.requests();
        assert_eq!(requests.len(), 5);
        assert_eq!(requests[2].method, Method::POST);
        assert_eq!(requests[3].method, Method::GET);
        assert_eq!(requests[1].url, requests[3].url);
        assert_eq!(requests[4].method, Method::PUT);
    }

    #[tokio::test]
    async fn onedrive_app_root_failure_keeps_safe_graph_diagnostics() {
        let mut headers = HeaderMap::new();
        headers.insert("request-id", HeaderValue::from_static("approot-request-id"));
        let executor = Arc::new(FakeHttpExecutor::new([response(
            StatusCode::BAD_REQUEST,
            headers,
            json!({ "error": { "code": "invalidRequest", "message": "Invalid request" } }),
        )]));
        let backend = CloudSyncBackend::with_http_executor(executor.clone());

        let error = backend
            .write_remote_object(
                &onedrive_test_config(),
                &onedrive_test_secrets(),
                "objects/item.oxide",
                b"encrypted-object".to_vec(),
                Some(OXIDE_CONTENT_TYPE),
            )
            .await
            .unwrap_err()
            .to_string();

        assert!(error.starts_with("onedrive_bad_request: Invalid request"));
        assert!(error.contains("operation=onedrive_approot"));
        assert!(error.contains("status=400"));
        assert!(error.contains("graph_code=invalidRequest"));
        assert!(error.contains("request_id=approot-request-id"));
        assert!(!error.contains("onedrive-test-token"));
        assert_eq!(executor.requests().len(), 1);
    }
}
