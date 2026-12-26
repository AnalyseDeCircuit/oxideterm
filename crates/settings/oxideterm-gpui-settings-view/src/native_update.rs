use crate::entity::{SettingsWorkspaceEntity, SettingsWorkspaceEvent, SettingsWorkspaceToast};
use gpui::{Context, Task};
use oxideterm_settings::{GeneralSettings, UpdateChannel, UpdateSource};
use oxideterm_workspace::delivery;
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const AUTOMATIC_NATIVE_UPDATE_DELAY: Duration = Duration::from_secs(8);
const AUTOMATIC_NATIVE_UPDATE_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const DOWNLOAD_ETA_WINDOW: Duration = Duration::from_secs(5);
const DOWNLOAD_ETA_SAMPLE_INTERVAL: Duration = Duration::from_millis(250);
const DOWNLOAD_ETA_MIN_ELAPSED: Duration = Duration::from_millis(500);

#[derive(serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct UpdateCheckTimestamp {
    last_checked_unix_secs: u64,
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn update_check_cooldown(settings_path: &Path, now: u64) -> Duration {
    std::fs::read(settings_path.with_file_name("native-update-check.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<UpdateCheckTimestamp>(&bytes).ok())
        .and_then(|stamp| now.checked_sub(stamp.last_checked_unix_secs))
        .map(|elapsed| {
            AUTOMATIC_NATIVE_UPDATE_INTERVAL.saturating_sub(Duration::from_secs(elapsed))
        })
        .unwrap_or_default()
}

fn record_update_check(settings_path: &Path, now: u64) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(&UpdateCheckTimestamp {
        last_checked_unix_secs: now,
    })?;
    oxideterm_atomic_file::durable_write(
        &settings_path.with_file_name("native-update-check.json"),
        &bytes,
    )
}

fn initial_update_check_delay(settings_path: &Path, now: u64) -> Duration {
    update_check_cooldown(settings_path, now).max(AUTOMATIC_NATIVE_UPDATE_DELAY)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeUpdateCheckKind {
    Manual,
    Automatic,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NativeUpdateDownloadMetrics {
    pub speed_bytes_per_sec: Option<u64>,
    pub eta_seconds: Option<u64>,
}

/// Rolling-window throughput and ETA estimator for a single in-flight update download.
#[derive(Default)]
struct DownloadEtaEstimator {
    samples: VecDeque<(Instant, u64)>,
}

impl DownloadEtaEstimator {
    fn reset(&mut self) {
        self.samples.clear();
    }

    fn record(
        &mut self,
        now: Instant,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    ) -> NativeUpdateDownloadMetrics {
        // Server fallback from 206 Partial Content to 200 OK restarts from byte 0.
        if self
            .samples
            .back()
            .is_some_and(|(_, last_bytes)| downloaded_bytes < *last_bytes)
        {
            self.samples.clear();
        }

        while self.samples.len() > 1
            && self.samples.get(1).is_some_and(|(sampled_at, _)| {
                now.saturating_duration_since(*sampled_at) >= DOWNLOAD_ETA_WINDOW
            })
        {
            self.samples.pop_front();
        }

        let metrics = self
            .samples
            .front()
            .and_then(|(started_at, started_bytes)| {
                let elapsed = now.saturating_duration_since(*started_at);
                if elapsed < DOWNLOAD_ETA_MIN_ELAPSED {
                    return None;
                }
                let delta_bytes = downloaded_bytes.saturating_sub(*started_bytes);
                if delta_bytes == 0 {
                    return None;
                }
                let speed = ((delta_bytes as f64) / elapsed.as_secs_f64()).round() as u64;
                if speed == 0 {
                    return None;
                }
                let eta_seconds = total_bytes
                    .filter(|total| *total > downloaded_bytes)
                    .map(|total| (total - downloaded_bytes).div_ceil(speed));
                Some(NativeUpdateDownloadMetrics {
                    speed_bytes_per_sec: Some(speed),
                    eta_seconds,
                })
            })
            .unwrap_or_default();

        let should_push = self.samples.back().is_none_or(|(sampled_at, _)| {
            now.saturating_duration_since(*sampled_at) >= DOWNLOAD_ETA_SAMPLE_INTERVAL
        });
        if should_push {
            self.samples.push_back((now, downloaded_bytes));
        }

        metrics
    }
}

#[derive(Debug)]
pub enum NativeUpdateUiState {
    Idle,
    Checking,
    UpToDate,
    ManagedByNix,
    Available(oxideterm_update::NativeUpdatePackage),
    Downloading(
        Option<oxideterm_update::ResumableUpdateStatus>,
        NativeUpdateDownloadMetrics,
    ),
    Verifying(Option<oxideterm_update::ResumableUpdateStatus>),
    Downloaded(oxideterm_update::NativeUpdateDownload),
    Installing(Option<oxideterm_update::NativeInstallPlan>),
    InstallFinished(oxideterm_update::NativeInstallOutcome),
    Error(String),
}

#[derive(Debug)]
pub enum NativeUpdateRenderState {
    Idle,
    Checking,
    UpToDate,
    ManagedByNix,
    Available {
        version: String,
        has_release_notes: bool,
    },
    Downloading(
        Option<oxideterm_update::ResumableUpdateStatus>,
        NativeUpdateDownloadMetrics,
    ),
    Verifying(Option<oxideterm_update::ResumableUpdateStatus>),
    Downloaded,
    Installing(Option<oxideterm_update::NativeInstallDetail>),
    InstallFinished {
        status: oxideterm_update::NativeInstallStatus,
        detail: oxideterm_update::NativeInstallDetail,
    },
    Error(String),
}

pub struct NativeUpdateReleaseNotes {
    pub body: String,
    pub description: Option<String>,
}

#[derive(Debug)]
pub enum NativeUpdateDelivery {
    Progress(oxideterm_update::DownloadProgress),
    Finished(Result<oxideterm_update::NativeUpdateDownload, String>),
    InstallFinished(Result<oxideterm_update::NativeInstallOutcome, String>),
}

pub(super) struct NativeUpdateRuntime {
    state: NativeUpdateUiState,
    receiver: Option<std::sync::mpsc::Receiver<NativeUpdateDelivery>>,
    wake: delivery::ActiveDeliveryWake,
    cancel: Option<Arc<AtomicBool>>,
    cancel_requested: bool,
    package: Option<oxideterm_update::NativeUpdatePackage>,
    eta_estimator: DownloadEtaEstimator,
    check_task: Option<Task<()>>,
    operation_task: Option<Task<()>>,
    automatic_check_task: Option<Task<()>>,
    _delivery_task: Task<()>,
    error_fallback: String,
}

#[derive(Clone, Copy)]
pub enum NativeUpdateAction {
    Check(NativeUpdateCheckKind),
    Download,
    Install,
    Cancel,
}

pub struct NativeUpdateEnvironment<'a> {
    pub general: &'a GeneralSettings,
    pub settings_path: &'a Path,
    pub current_version: &'a str,
    pub runtime: Arc<tokio::runtime::Runtime>,
}

pub struct NativeUpdateCheckRequest {
    pub kind: NativeUpdateCheckKind,
    pub settings_path: PathBuf,
    pub channel: UpdateChannel,
    pub source: UpdateSource,
    pub current_version: String,
    pub auto_check_updates: bool,
    pub skipped_version: Option<String>,
    pub install_flavor: Result<oxideterm_update::InstallFlavor, String>,
    pub update_proxy: oxideterm_settings::UpdateProxySettings,
    pub runtime: Arc<tokio::runtime::Runtime>,
}

impl NativeUpdateRuntime {
    pub(super) fn new(cx: &mut Context<SettingsWorkspaceEntity>) -> Self {
        let wake = delivery::ActiveDeliveryWake::default();
        let delivery_wake = wake.clone();
        let release_wake = wake.clone();
        cx.on_release(move |_, _| {
            // External updater work may finish after its window Entity is released.
            release_wake.stop();
        })
        .detach();
        let delivery_task = cx.spawn(async move |settings, cx| {
            loop {
                delivery_wake.wait().await;
                let should_drain = delivery_wake.take();
                let stopped = delivery_wake.is_stopped();
                if should_drain {
                    let backlog_remaining = settings
                        .update(cx, |settings, cx| settings.drain_native_update_delivery(cx))
                        .unwrap_or(false);
                    if backlog_remaining {
                        // Continue bounded delivery without introducing a timer poll.
                        delivery_wake.mark();
                    }
                }
                if stopped {
                    break;
                }
            }
        });

        Self {
            state: NativeUpdateUiState::Idle,
            receiver: None,
            wake,
            cancel: None,
            cancel_requested: false,
            package: None,
            eta_estimator: DownloadEtaEstimator::default(),
            check_task: None,
            operation_task: None,
            automatic_check_task: None,
            _delivery_task: delivery_task,
            error_fallback: String::new(),
        }
    }
}

impl SettingsWorkspaceEntity {
    pub fn native_update_is_portable(&self) -> bool {
        self.portable_mode()
            .unwrap_or_else(|| oxideterm_portable_runtime::is_portable_mode().unwrap_or(false))
    }

    pub fn install_may_exit(&self) -> bool {
        let NativeUpdateUiState::Downloaded(download) = &self.native_update.state else {
            return false;
        };
        oxideterm_update::NativeInstallContext::current(self.native_update_is_portable()).is_ok_and(
            |context| {
                let plan = oxideterm_update::plan_native_install(&download.path, &context);
                // A Windows archive can contain an EXE even when its outer plan does not require exit.
                plan.requires_app_exit
                    || matches!(
                        plan.strategy,
                        oxideterm_update::InstallStrategy::WindowsExtractAndRunInstaller
                    )
            },
        )
    }

    pub fn install_exit_result(&self) -> Option<bool> {
        match &self.native_update.state {
            NativeUpdateUiState::Installing(_) => None,
            NativeUpdateUiState::InstallFinished(outcome) => Some(outcome.should_quit_app),
            _ => Some(false),
        }
    }

    pub fn apply_native_update_action(
        &mut self,
        action: NativeUpdateAction,
        environment: NativeUpdateEnvironment<'_>,
        i18n: &oxideterm_i18n::I18n,
        cx: &mut Context<Self>,
    ) {
        let install_context = || {
            oxideterm_update::NativeInstallContext::current(self.native_update_is_portable())
                .map_err(|error| error.to_string())
        };
        let download_directory = || {
            environment
                .settings_path
                .parent()
                .map(|parent| parent.join("updates"))
                .unwrap_or_else(|| PathBuf::from("updates"))
        };
        let offline_mode = environment.general.effective_offline_mode();
        match action {
            NativeUpdateAction::Check(_) | NativeUpdateAction::Download if offline_mode => {
                return;
            }
            NativeUpdateAction::Check(kind) => {
                let install_flavor = install_context().map(|context| context.install_flavor);
                self.start_native_update_check(
                    NativeUpdateCheckRequest {
                        kind,
                        settings_path: environment.settings_path.to_owned(),
                        channel: environment.general.update_channel,
                        source: environment.general.update_source,
                        current_version: environment.current_version.to_owned(),
                        auto_check_updates: environment.general.auto_check_updates,
                        skipped_version: environment.general.skipped_update_version.clone(),
                        install_flavor,
                        update_proxy: environment.general.update_proxy.clone(),
                        runtime: environment.runtime,
                    },
                    cx,
                );
            }
            NativeUpdateAction::Download => {
                self.start_native_update_download(
                    download_directory(),
                    environment.general.update_source,
                    environment.general.update_proxy.clone(),
                    environment.runtime,
                    i18n.t("settings_view.help.update_error"),
                    cx,
                );
            }
            NativeUpdateAction::Install => {
                let context = install_context();
                self.start_native_update_install(
                    context,
                    download_directory(),
                    environment.runtime,
                    cx,
                );
            }
            NativeUpdateAction::Cancel => {
                self.cancel_native_update(cx);
            }
        }
    }

    pub fn native_update_render_state(&self) -> NativeUpdateRenderState {
        match &self.native_update.state {
            NativeUpdateUiState::Idle => NativeUpdateRenderState::Idle,
            NativeUpdateUiState::Checking => NativeUpdateRenderState::Checking,
            NativeUpdateUiState::UpToDate => NativeUpdateRenderState::UpToDate,
            NativeUpdateUiState::ManagedByNix => NativeUpdateRenderState::ManagedByNix,
            NativeUpdateUiState::Available(package) => NativeUpdateRenderState::Available {
                version: package.version.clone(),
                has_release_notes: package
                    .body
                    .as_deref()
                    .is_some_and(|body| !body.trim().is_empty()),
            },
            NativeUpdateUiState::Downloading(status, metrics) => {
                NativeUpdateRenderState::Downloading(status.clone(), *metrics)
            }
            NativeUpdateUiState::Verifying(status) => {
                NativeUpdateRenderState::Verifying(status.clone())
            }
            NativeUpdateUiState::Downloaded(_) => NativeUpdateRenderState::Downloaded,
            NativeUpdateUiState::Installing(plan) => {
                NativeUpdateRenderState::Installing(plan.as_ref().map(|plan| plan.detail()))
            }
            NativeUpdateUiState::InstallFinished(outcome) => {
                NativeUpdateRenderState::InstallFinished {
                    status: outcome.status.clone(),
                    detail: outcome.detail.clone(),
                }
            }
            NativeUpdateUiState::Error(error) => NativeUpdateRenderState::Error(error.clone()),
        }
    }

    pub fn native_update_package_description(&self) -> Option<String> {
        self.native_update
            .package
            .as_ref()
            .map(|package| format!("v{} → v{}", package.current_version, package.version))
    }

    pub fn native_update_has_release_notes(&self) -> bool {
        self.native_update
            .package
            .as_ref()
            .and_then(|package| package.body.as_deref())
            .is_some_and(|body| !body.trim().is_empty())
    }

    pub fn native_update_release_notes(&self) -> Option<NativeUpdateReleaseNotes> {
        let package = self.native_update.package.as_ref()?;
        let body = package
            .body
            .as_deref()
            .filter(|body| !body.trim().is_empty())?
            .to_string();
        let description = package
            .date
            .as_ref()
            .map(|date| format!("v{} · {date}", package.version))
            .or_else(|| Some(format!("v{}", package.version)));
        Some(NativeUpdateReleaseNotes { body, description })
    }

    pub fn localized_native_update_message(&self, i18n: &oxideterm_i18n::I18n) -> Option<String> {
        match &self.native_update.state {
            NativeUpdateUiState::InstallFinished(outcome) => {
                Some(localized_native_install_detail(&outcome.detail, i18n))
            }
            NativeUpdateUiState::Error(error) => Some(error.clone()),
            _ => None,
        }
    }

    pub fn schedule_automatic_native_update_check(
        &mut self,
        settings_path: PathBuf,
        cx: &mut Context<Self>,
    ) {
        if self.native_update.automatic_check_task.is_some() {
            return;
        }

        let mut delay = initial_update_check_delay(&settings_path, unix_seconds());
        self.native_update.automatic_check_task = Some(cx.spawn(async move |settings, cx| {
            loop {
                cx.background_executor().timer(delay).await;
                // A manual check or another window may have renewed the cooldown.
                delay = update_check_cooldown(&settings_path, unix_seconds());
                if !delay.is_zero() {
                    continue;
                }
                let alive = settings
                    .update(cx, |settings, cx| {
                        if matches!(
                            settings.native_update.state,
                            NativeUpdateUiState::Idle | NativeUpdateUiState::UpToDate
                        ) {
                            cx.emit(SettingsWorkspaceEvent::RequestAutomaticNativeUpdateCheck);
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
                delay = AUTOMATIC_NATIVE_UPDATE_INTERVAL;
            }
        }));
    }

    pub fn skip_available_native_update(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let version = match &self.native_update.state {
            NativeUpdateUiState::Available(package) => package.version.clone(),
            _ => return None,
        };
        self.native_update.state = NativeUpdateUiState::Idle;
        self.native_update.package = None;
        cx.emit(SettingsWorkspaceEvent::ResetNativeUpdateOverlay);
        cx.notify();
        Some(version)
    }

    pub fn start_native_update_check(
        &mut self,
        request: NativeUpdateCheckRequest,
        cx: &mut Context<Self>,
    ) -> bool {
        if request.kind == NativeUpdateCheckKind::Automatic && !request.auto_check_updates {
            return false;
        }
        if self.native_update.receiver.is_some()
            || matches!(
                self.native_update.state,
                NativeUpdateUiState::Checking
                    | NativeUpdateUiState::Downloading(_, _)
                    | NativeUpdateUiState::Verifying(_)
                    | NativeUpdateUiState::Installing(_)
            )
        {
            return false;
        }

        self.native_update.state = NativeUpdateUiState::Checking;
        self.native_update.package = None;
        cx.emit(SettingsWorkspaceEvent::ResetNativeUpdateOverlay);
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::System,
            "update_check",
            None,
            Some(if request.kind == NativeUpdateCheckKind::Automatic {
                "automatic"
            } else {
                "manual"
            }),
        );

        let install_flavor = match request.install_flavor {
            Ok(install_flavor) => install_flavor,
            Err(error) => {
                audit.finish(
                    oxideterm_audit::AuditOutcome::Failed,
                    oxideterm_audit::AuditEvidence::Protocol,
                    None,
                    None,
                );
                self.native_update.state = if request.kind == NativeUpdateCheckKind::Automatic {
                    NativeUpdateUiState::Idle
                } else {
                    NativeUpdateUiState::Error(error)
                };
                cx.notify();
                return true;
            }
        };

        if install_flavor == oxideterm_update::InstallFlavor::LinuxNix {
            self.native_update.state = if request.kind == NativeUpdateCheckKind::Automatic {
                NativeUpdateUiState::Idle
            } else {
                NativeUpdateUiState::ManagedByNix
            };
            cx.notify();
            return true;
        }

        self.native_update.check_task = Some(cx.spawn(async move |settings, cx| {
            let result = request
                .runtime
                .spawn(async move {
                    let result = async {
                        let client = oxideterm_update::NativeUpdateClient::with_update_proxy(
                            &request.update_proxy,
                        )?;
                        client
                            .check(
                                oxideterm_update::NativeUpdateRequest::current(
                                    request.channel,
                                    request.current_version,
                                    install_flavor,
                                )
                                .with_source(request.source),
                            )
                            .await
                    }
                    .await;
                    if matches!(
                        result,
                        Ok(oxideterm_update::NativeUpdateStatus::UpToDate
                            | oxideterm_update::NativeUpdateStatus::Available(_))
                    ) && let Err(error) =
                        record_update_check(&request.settings_path, unix_seconds())
                    {
                        tracing::warn!(%error, "failed to persist native update check timestamp");
                    }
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
                    result
                })
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result.map_err(|error| error.to_string()));

            let _ = settings.update(cx, |settings, cx| {
                settings.native_update.check_task = None;
                settings.native_update.state = match result {
                    Ok(oxideterm_update::NativeUpdateStatus::UpToDate)
                        if request.kind == NativeUpdateCheckKind::Automatic =>
                    {
                        NativeUpdateUiState::Idle
                    }
                    Ok(oxideterm_update::NativeUpdateStatus::UpToDate) => {
                        NativeUpdateUiState::UpToDate
                    }
                    Ok(oxideterm_update::NativeUpdateStatus::ManagedByNix)
                        if request.kind == NativeUpdateCheckKind::Automatic =>
                    {
                        NativeUpdateUiState::Idle
                    }
                    Ok(oxideterm_update::NativeUpdateStatus::ManagedByNix) => {
                        NativeUpdateUiState::ManagedByNix
                    }
                    Ok(oxideterm_update::NativeUpdateStatus::Available(package))
                        if request.kind == NativeUpdateCheckKind::Automatic
                            && request.skipped_version.as_deref().is_some_and(|skipped| {
                                oxideterm_update::compare_versions(&package.version, skipped)
                                    == oxideterm_update::VersionOrdering::Equal
                            }) =>
                    {
                        NativeUpdateUiState::Idle
                    }
                    Ok(oxideterm_update::NativeUpdateStatus::Available(package)) => {
                        settings.native_update.package = Some(package.clone());
                        cx.emit(SettingsWorkspaceEvent::ShowNativeUpdateNotification);
                        NativeUpdateUiState::Available(package)
                    }
                    Err(_error) if request.kind == NativeUpdateCheckKind::Automatic => {
                        NativeUpdateUiState::Idle
                    }
                    Err(error) => NativeUpdateUiState::Error(error),
                };
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    pub fn start_native_update_download(
        &mut self,
        directory: std::path::PathBuf,
        update_source: UpdateSource,
        update_proxy: oxideterm_settings::UpdateProxySettings,
        runtime: Arc<tokio::runtime::Runtime>,
        error_fallback: String,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.native_update.receiver.is_some() {
            return false;
        }
        let mut package = match &self.native_update.state {
            NativeUpdateUiState::Available(package) => package.clone(),
            _ => return false,
        };
        // Re-apply the active download source so switching mirrors after an update check takes
        // effect immediately without requiring another manifest fetch.
        package.url =
            oxideterm_update::rewrite_download_url_for_source(&package.url, update_source);

        let (sender, receiver) =
            delivery::ActiveDeliverySender::channel_with_wake(self.native_update.wake.clone());
        let cancel = Arc::new(AtomicBool::new(false));
        self.native_update.receiver = Some(receiver);
        // The worker and owner share only the atomic cancellation capability.
        self.native_update.cancel = Some(cancel.clone());
        self.native_update.cancel_requested = false;
        self.native_update.eta_estimator.reset();
        self.native_update.error_fallback = error_fallback;
        self.native_update.state =
            NativeUpdateUiState::Downloading(None, NativeUpdateDownloadMetrics::default());
        cx.emit(SettingsWorkspaceEvent::ShowNativeUpdateNotification);
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::System,
            "update_download",
            None,
            None,
        );

        self.native_update.operation_task = Some(cx.spawn(async move |_settings, _cx| {
            let _ = runtime
                .spawn(async move {
                    let cancelled = cancel.clone();
                    let result = async {
                        let client =
                            oxideterm_update::NativeUpdateClient::with_update_proxy(&update_proxy)?;
                        // Preserve the resumable cache and verification contract from Tauri.
                        client
                            .download_resumable_package(package, &directory, cancel, |progress| {
                                let _ = sender.send(NativeUpdateDelivery::Progress(progress));
                            })
                            .await
                    }
                    .await
                    .map_err(|error: oxideterm_update::NativeUpdateError| error.to_string());
                    audit.finish(
                        match &result {
                            Ok(_) => oxideterm_audit::AuditOutcome::Succeeded,
                            Err(_) if cancelled.load(Ordering::Relaxed) => {
                                oxideterm_audit::AuditOutcome::Cancelled
                            }
                            Err(_) => oxideterm_audit::AuditOutcome::Failed,
                        },
                        oxideterm_audit::AuditEvidence::Protocol,
                        None,
                        None,
                    );
                    let _ = sender.send(NativeUpdateDelivery::Finished(result));
                })
                .await;
        }));
        cx.notify();
        true
    }

    pub fn start_native_update_install(
        &mut self,
        context: Result<oxideterm_update::NativeInstallContext, String>,
        cleanup_directory: std::path::PathBuf,
        runtime: Arc<tokio::runtime::Runtime>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.native_update.receiver.is_some() {
            return false;
        }
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::System,
            "update_install",
            None,
            None,
        );
        let context = match context {
            Ok(context) => context,
            Err(error) => {
                audit.finish(
                    oxideterm_audit::AuditOutcome::Failed,
                    oxideterm_audit::AuditEvidence::Protocol,
                    None,
                    None,
                );
                self.native_update.state = NativeUpdateUiState::Error(error);
                cx.emit(SettingsWorkspaceEvent::ShowNativeUpdateNotification);
                cx.notify();
                return true;
            }
        };
        let download =
            match std::mem::replace(&mut self.native_update.state, NativeUpdateUiState::Idle) {
                NativeUpdateUiState::Downloaded(download) => download,
                state => {
                    audit.finish(
                        oxideterm_audit::AuditOutcome::Unchanged,
                        oxideterm_audit::AuditEvidence::Protocol,
                        None,
                        None,
                    );
                    self.native_update.state = state;
                    return false;
                }
            };
        let plan = oxideterm_update::plan_native_install(&download.path, &context);
        let cleanup_version = download.package.version;
        let (sender, receiver) =
            delivery::ActiveDeliverySender::channel_with_wake(self.native_update.wake.clone());
        self.native_update.receiver = Some(receiver);
        self.native_update.cancel = None;
        self.native_update.cancel_requested = false;
        self.native_update.state = NativeUpdateUiState::Installing(Some(plan.clone()));
        cx.emit(SettingsWorkspaceEvent::ShowNativeUpdateNotification);

        self.native_update.operation_task = Some(cx.spawn(async move |_settings, _cx| {
            let _ = runtime
                .spawn(async move {
                    let result = tokio::task::spawn_blocking(move || {
                        // Installation stays in the updater crate; the Entity owns its result.
                        oxideterm_update::execute_install_plan(&plan)
                    })
                    .await;
                    let result = result
                        .map_err(|error| error.to_string())
                        .and_then(|result| result.map_err(|error| error.to_string()));
                    audit.finish(
                        match &result {
                            Ok(outcome) if outcome.status == oxideterm_update::NativeInstallStatus::ManualActionRequired => oxideterm_audit::AuditOutcome::Sent,
                            Ok(_) => oxideterm_audit::AuditOutcome::Succeeded,
                            Err(_) => oxideterm_audit::AuditOutcome::Failed,
                        },
                        oxideterm_audit::AuditEvidence::Protocol,
                        None,
                        None,
                    );
                    if result.is_ok() {
                        let _ = oxideterm_update::prune_resumable_update_cache(
                            &cleanup_directory,
                            Some(&cleanup_version),
                        )
                        .await;
                    }
                    let _ = sender.send(NativeUpdateDelivery::InstallFinished(result));
                })
                .await;
        }));
        cx.notify();
        true
    }

    pub fn cancel_native_update(&mut self, cx: &mut Context<Self>) {
        if let Some(cancel) = self.native_update.cancel.as_ref() {
            cancel.store(true, Ordering::Relaxed);
            self.native_update.cancel_requested = true;
        }
        self.native_update.eta_estimator.reset();
        self.native_update.state = self.native_update_available_state();
        cx.notify();
    }

    fn drain_native_update_delivery(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(receiver) = self.native_update.receiver.as_ref() else {
            return false;
        };
        let delivery_batch =
            delivery::drain_channel(receiver, delivery::NOTIFICATION_DELIVERY_BUDGET);

        for update in delivery_batch.items {
            self.handle_native_update_delivery(update, cx);
        }
        if delivery_batch.disconnected {
            self.native_update.receiver = None;
            self.native_update.cancel = None;
            self.native_update.cancel_requested = false;
            self.native_update.operation_task = None;
        }
        cx.notify();
        delivery_batch.outcome.backlog_remaining
    }

    fn handle_native_update_delivery(
        &mut self,
        delivery: NativeUpdateDelivery,
        cx: &mut Context<Self>,
    ) {
        match delivery {
            NativeUpdateDelivery::Progress(progress) => {
                let stage = progress.status.stage;
                if self.native_update.cancel_requested
                    && stage != oxideterm_update::NativeUpdateStage::Cancelled
                {
                    return;
                }
                self.native_update.state = match stage {
                    oxideterm_update::NativeUpdateStage::Downloading => {
                        let metrics = self.native_update.eta_estimator.record(
                            Instant::now(),
                            progress.status.downloaded_bytes,
                            progress.status.total_bytes,
                        );
                        NativeUpdateUiState::Downloading(Some(progress.status), metrics)
                    }
                    oxideterm_update::NativeUpdateStage::Verifying
                    | oxideterm_update::NativeUpdateStage::Ready => {
                        self.native_update.eta_estimator.reset();
                        NativeUpdateUiState::Verifying(Some(progress.status))
                    }
                    oxideterm_update::NativeUpdateStage::Error => {
                        self.native_update.eta_estimator.reset();
                        NativeUpdateUiState::Error(
                            progress
                                .status
                                .error_message
                                .unwrap_or_else(|| self.native_update.error_fallback.clone()),
                        )
                    }
                    oxideterm_update::NativeUpdateStage::Cancelled => {
                        self.native_update.eta_estimator.reset();
                        self.native_update_available_state()
                    }
                };
                if stage == oxideterm_update::NativeUpdateStage::Error {
                    cx.emit(SettingsWorkspaceEvent::ShowNativeUpdateNotification);
                }
            }
            NativeUpdateDelivery::Finished(Ok(download)) => {
                self.native_update.eta_estimator.reset();
                self.native_update.package = Some(download.package.clone());
                self.native_update.state = NativeUpdateUiState::Downloaded(download);
                self.native_update.cancel = None;
                self.native_update.cancel_requested = false;
                cx.emit(SettingsWorkspaceEvent::ShowNativeUpdateNotification);
            }
            NativeUpdateDelivery::Finished(Err(error)) => {
                self.native_update.eta_estimator.reset();
                if error.contains("update cancelled") {
                    self.native_update.state = self.native_update_available_state();
                } else {
                    self.native_update.state = NativeUpdateUiState::Error(error);
                    cx.emit(SettingsWorkspaceEvent::ShowNativeUpdateNotification);
                    cx.emit(SettingsWorkspaceEvent::ShowNativeUpdateToast(
                        SettingsWorkspaceToast::Error,
                    ));
                }
                self.native_update.cancel = None;
                self.native_update.cancel_requested = false;
            }
            NativeUpdateDelivery::InstallFinished(Ok(outcome)) => {
                let is_success =
                    outcome.status != oxideterm_update::NativeInstallStatus::ManualActionRequired;
                let should_quit_app = outcome.should_quit_app;
                self.native_update.state = NativeUpdateUiState::InstallFinished(outcome);
                self.native_update.receiver = None;
                self.native_update.operation_task = None;
                cx.emit(SettingsWorkspaceEvent::ShowNativeUpdateNotification);
                cx.emit(SettingsWorkspaceEvent::ShowNativeUpdateToast(
                    if is_success {
                        SettingsWorkspaceToast::Success
                    } else {
                        SettingsWorkspaceToast::Warning
                    },
                ));
                if should_quit_app {
                    cx.emit(SettingsWorkspaceEvent::RequestQuitAfterNativeUpdate);
                }
            }
            NativeUpdateDelivery::InstallFinished(Err(error)) => {
                self.native_update.state = NativeUpdateUiState::Error(error);
                self.native_update.receiver = None;
                self.native_update.operation_task = None;
                cx.emit(SettingsWorkspaceEvent::ShowNativeUpdateNotification);
                cx.emit(SettingsWorkspaceEvent::ShowNativeUpdateToast(
                    SettingsWorkspaceToast::Error,
                ));
            }
        }
    }

    fn native_update_available_state(&self) -> NativeUpdateUiState {
        self.native_update
            .package
            .clone()
            .map(NativeUpdateUiState::Available)
            .unwrap_or(NativeUpdateUiState::Idle)
    }
}

pub fn localized_native_install_detail(
    detail: &oxideterm_update::NativeInstallDetail,
    i18n: &oxideterm_i18n::I18n,
) -> String {
    use oxideterm_update::{InstallStrategy, NativeInstallDetail};
    match detail {
        NativeInstallDetail::PlanStrategy {
            strategy,
            requires_app_exit,
        } => match strategy {
            InstallStrategy::MacOpenDmg => i18n.t("settings_view.help.install_open_dmg"),
            InstallStrategy::PortableReplaceArchive
            | InstallStrategy::MacReplaceAppBundle
            | InstallStrategy::MacReplaceAppArchive
            | InstallStrategy::LinuxReplaceAppImage
            | InstallStrategy::LinuxReplaceAppImageArchive => {
                i18n.t("settings_view.help.replacement_scheduled_hint")
            }
            InstallStrategy::WindowsRunInstaller if *requires_app_exit => {
                i18n.t("settings_view.help.replacement_scheduled_hint")
            }
            InstallStrategy::WindowsRunInstaller
            | InstallStrategy::WindowsExtractAndRunInstaller => {
                i18n.t("settings_view.help.installer_launched_hint")
            }
            InstallStrategy::LinuxOpenPackage | InstallStrategy::OpenPackage => {
                i18n.t("settings_view.help.install_open_package")
            }
        },
        NativeInstallDetail::WindowsExeStaged => {
            i18n.t("settings_view.help.replacement_scheduled_hint")
        }
        NativeInstallDetail::WindowsInstallerLaunched { package_path } => i18n
            .t("settings_view.help.install_windows_launched_retry")
            .replace("{{path}}", &package_path.display().to_string()),
        NativeInstallDetail::MacBundleUnavailable => {
            i18n.t("settings_view.help.install_mac_bundle_unavailable")
        }
        NativeInstallDetail::MacBundleNotWritable {
            bundle_path,
            package_path,
        } => i18n
            .t("settings_view.help.install_mac_bundle_not_writable")
            .replace("{{bundle}}", &bundle_path.display().to_string())
            .replace("{{path}}", &package_path.display().to_string()),
    }
}

pub fn native_update_progress_ratio(
    status: &oxideterm_update::ResumableUpdateStatus,
) -> Option<f32> {
    let total_bytes = status.total_bytes.filter(|total| *total > 0)?;
    Some((status.downloaded_bytes as f64 / total_bytes as f64).clamp(0.0, 1.0) as f32)
}

pub fn native_update_progress_parts(
    status: &oxideterm_update::ResumableUpdateStatus,
) -> (String, Option<u64>) {
    let downloaded = native_update_format_bytes(status.downloaded_bytes);
    match status.total_bytes {
        Some(total) if total > 0 => {
            let percent = (status.downloaded_bytes.saturating_mul(100) / total).min(100);
            (
                format!("{} / {}", downloaded, native_update_format_bytes(total)),
                Some(percent),
            )
        }
        _ => (downloaded, None),
    }
}

pub fn native_update_progress_hint(status: &oxideterm_update::ResumableUpdateStatus) -> String {
    match native_update_progress_parts(status) {
        (bytes, Some(percent)) => format!("{bytes} · {percent}%"),
        (bytes, None) => bytes,
    }
}

pub fn native_update_format_speed(bytes_per_sec: u64) -> String {
    format!("{}/s", native_update_format_bytes(bytes_per_sec))
}

pub fn native_update_format_eta(seconds: u64, i18n: &oxideterm_i18n::I18n) -> String {
    let clamped = seconds.max(1);
    if clamped < 60 {
        return i18n
            .t("settings_view.help.eta_seconds")
            .replace("{{seconds}}", &clamped.to_string());
    }
    if clamped < 3600 {
        let minutes = clamped / 60;
        let rem_seconds = clamped % 60;
        return i18n
            .t("settings_view.help.eta_minutes")
            .replace("{{minutes}}", &minutes.to_string())
            .replace("{{seconds}}", &rem_seconds.to_string());
    }
    let hours = clamped / 3600;
    let rem_minutes = (clamped % 3600) / 60;
    i18n.t("settings_view.help.eta_hours")
        .replace("{{hours}}", &hours.to_string())
        .replace("{{minutes}}", &rem_minutes.to_string())
}

fn native_update_format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    for unit in ["KB", "MB", "GB"] {
        value /= 1024.0;
        if value < 1024.0 {
            return format!("{value:.1} {unit}");
        }
    }
    format!("{:.1} TB", value / 1024.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automatic_check_resumes_the_persisted_cooldown() {
        let dir = tempfile::tempdir().unwrap();
        let settings = dir.path().join("settings.json");
        let delay = |now| initial_update_check_delay(&settings, now);
        assert_eq!(delay(100), Duration::from_secs(8));
        record_update_check(&settings, 100).unwrap();
        let bytes = std::fs::read(dir.path().join("native-update-check.json")).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
            serde_json::json!({"lastCheckedUnixSecs": 100})
        );
        assert_eq!(delay(3_700), Duration::from_secs(23 * 3_600));
        assert_eq!(delay(86_499), Duration::from_secs(8));
        assert_eq!(delay(86_501), Duration::from_secs(8));
    }

    #[test]
    fn localized_install_details_use_active_locale_and_replace_placeholders() {
        use oxideterm_update::{InstallStrategy, NativeInstallDetail};

        let i18n = oxideterm_i18n::I18n::new(oxideterm_i18n::Locale::ZhCn);
        let cases = [
            (
                NativeInstallDetail::PlanStrategy {
                    strategy: InstallStrategy::MacReplaceAppArchive,
                    requires_app_exit: true,
                },
                "OxideTerm 会退出，让暂存安装器替换当前版本并重新启动。",
            ),
            (
                NativeInstallDetail::PlanStrategy {
                    strategy: InstallStrategy::MacOpenDmg,
                    requires_app_exit: false,
                },
                "请在访达中打开 DMG 完成安装。",
            ),
            (
                NativeInstallDetail::WindowsExeStaged,
                "OxideTerm 会退出，让暂存安装器替换当前版本并重新启动。",
            ),
            (
                NativeInstallDetail::WindowsInstallerLaunched {
                    package_path: PathBuf::from("C:/updates/OxideTerm.msi"),
                },
                "Windows 安装器已启动。若安装被取消或失败，可重新运行：C:/updates/OxideTerm.msi",
            ),
            (
                NativeInstallDetail::MacBundleUnavailable,
                "当前程序不在 .app 应用包内，已打开更新包供手动安装。",
            ),
            (
                NativeInstallDetail::MacBundleNotWritable {
                    bundle_path: PathBuf::from("/Applications/OxideTerm.app"),
                    package_path: PathBuf::from("/tmp/OxideTerm.app.tar.gz"),
                },
                "无法写入 /Applications/OxideTerm.app，已打开已校验的更新包供手动安装：/tmp/OxideTerm.app.tar.gz",
            ),
        ];

        for (detail, expected) in cases {
            assert_eq!(localized_native_install_detail(&detail, &i18n), expected);
        }
    }

    #[test]
    fn download_eta_estimator_tracks_rolling_window_resume_and_reset() {
        let mut estimator = DownloadEtaEstimator::default();
        let t0 = Instant::now();
        let total = Some(10_000_000_u64);

        // Resumed download starting at 4 MB: initial anchor and sub-500ms sample emit no ETA.
        assert_eq!(
            estimator.record(t0, 4_000_000, total),
            NativeUpdateDownloadMetrics::default()
        );
        assert_eq!(
            estimator.record(t0 + Duration::from_millis(300), 4_600_000, total),
            NativeUpdateDownloadMetrics::default()
        );

        // After 1s, 2 MB newly downloaded -> 2 MB/s, remaining 4 MB -> 2s ETA (ignoring pre-existing 4 MB).
        assert_eq!(
            estimator.record(t0 + Duration::from_secs(1), 6_000_000, total),
            NativeUpdateDownloadMetrics {
                speed_bytes_per_sec: Some(2_000_000),
                eta_seconds: Some(2),
            }
        );

        // After the 5s window rolls past the initial burst, speed reflects only the recent 500 KB/s pace.
        let _ = estimator.record(t0 + Duration::from_secs(6), 8_500_000, total);
        let recent = estimator.record(t0 + Duration::from_secs(7), 9_000_000, total);
        assert_eq!(
            recent,
            NativeUpdateDownloadMetrics {
                speed_bytes_per_sec: Some(500_000),
                eta_seconds: Some(2),
            }
        );

        // Byte regression (e.g. server fallback to full 200 response) resets the window cleanly.
        assert_eq!(
            estimator.record(t0 + Duration::from_secs(8), 100_000, total),
            NativeUpdateDownloadMetrics::default()
        );

        // Reaching total bytes clears ETA while keeping speed populated.
        let _ = estimator.record(t0 + Duration::from_secs(9), 10_000_000, total);
        let done = estimator.record(t0 + Duration::from_secs(10), 10_000_000, total);
        assert_eq!(done.eta_seconds, None);
    }

    #[test]
    fn native_update_format_eta_formats_seconds_minutes_and_hours() {
        let zh = oxideterm_i18n::I18n::new(oxideterm_i18n::Locale::ZhCn);
        let en = oxideterm_i18n::I18n::new(oxideterm_i18n::Locale::En);
        let cases = [
            (0_u64, "预计剩余 1 秒", "1s left"),
            (45_u64, "预计剩余 45 秒", "45s left"),
            (135_u64, "预计剩余 2 分 15 秒", "2m 15s left"),
            (4_320_u64, "预计剩余 1 小时 12 分", "1h 12m left"),
        ];

        for (seconds, expected_zh, expected_en) in cases {
            assert_eq!(native_update_format_eta(seconds, &zh), expected_zh);
            assert_eq!(native_update_format_eta(seconds, &en), expected_en);
        }
    }
}
