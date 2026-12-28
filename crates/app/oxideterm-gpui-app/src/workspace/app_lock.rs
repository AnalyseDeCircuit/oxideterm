use super::*;
pub(crate) use oxideterm_gpui_settings_view::lock_screen::visual;
use oxideterm_gpui_settings_view::lock_screen::{
    APP_LOCK_BRAND_ICON_SIZE, LockControls, LockScreen,
};

use oxideterm_app_lock::{
    AppLockStore, BiometricAvailability, BiometricOutcome, authenticate_biometric,
    biometric_availability,
};
use oxideterm_gpui_settings_view::SettingsInput;
use oxideterm_gpui_ui::{
    button::{ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, ToolbarButtonOptions},
    modal::{
        TauriBackdropRole, dialog_content, dialog_description, dialog_footer, dialog_header,
        dialog_title, overlay_content_boundary, staged_dialog_overlay, staged_overlay_root,
    },
};
use zeroize::{Zeroize, Zeroizing};

const APP_LOCK_DIALOG_WIDTH: f32 = 460.0;
const APP_LOCK_MINIMUM_PASSWORD_LENGTH: usize = 6;
const APP_LOCK_MARKER: &str = "app-locked";
const APP_LOCK_STATE_UNAVAILABLE: &str = "settings_view.general.app_lock_state_unavailable";
const APP_LOCK_FAILURE_COOLDOWN: Duration = Duration::from_secs(1);
const APP_LOCK_EXTENDED_COOLDOWN: Duration = Duration::from_secs(30);
const APP_LOCK_EXTENDED_COOLDOWN_THRESHOLD: u32 = 5;

fn app_lock_failure_cooldown(failed_attempts: u32) -> Duration {
    if failed_attempts >= APP_LOCK_EXTENDED_COOLDOWN_THRESHOLD {
        APP_LOCK_EXTENDED_COOLDOWN
    } else {
        APP_LOCK_FAILURE_COOLDOWN
    }
}

pub(super) use oxideterm_gpui_settings_view::app_lock_page::AppLockDialog;

pub(super) struct AppLockState {
    store: AppLockStore,
    marker_path: PathBuf,
    pub(super) configured: bool,
    configuration_pending: bool,
    pub(super) locked: bool,
    pub(super) pending_launches: Vec<window_intent::WindowIntentAction>,
    unlock_presence: oxideterm_gpui_ui::motion::ExitPresence,
    pub(super) lock_enter_gen: u64,
    lock_anim_started: Option<Instant>,
    unlock_anim_started: Option<Instant>,
    error_shake_gen: u64,
    pub(super) unlock_exiting: bool,
    pub(super) dialog: Option<AppLockDialog>,
    lock_after_configure: bool,
    pending: bool,
    biometric_available: bool,
    biometric_probe_started: bool,
    current_password: String,
    new_password: String,
    confirm_password: String,
    error: Option<String>,
    failed_attempts: u32,
    retry_at: Option<Instant>,
}

impl AppLockState {
    pub(super) fn load(store: AppLockStore, settings_path: &Path) -> Self {
        // Only the local marker gates the first frame. Query the verifier asynchronously.
        let mut error = None;
        let marker_path = settings_path.with_file_name(APP_LOCK_MARKER);
        let locked = marker_path.try_exists().unwrap_or_else(|_| {
            // An unreadable marker cannot be treated as permission to unlock.
            error = Some(APP_LOCK_STATE_UNAVAILABLE.to_string());
            true
        });
        Self {
            store,
            marker_path,
            configured: false,
            configuration_pending: true,
            locked,
            pending_launches: Vec::new(),
            unlock_presence: oxideterm_gpui_ui::motion::ExitPresence::visible(),
            lock_enter_gen: 0,
            lock_anim_started: None,
            unlock_anim_started: None,
            error_shake_gen: 0,
            unlock_exiting: false,
            dialog: None,
            lock_after_configure: false,
            pending: false,
            biometric_available: false,
            biometric_probe_started: false,
            current_password: String::new(),
            new_password: String::new(),
            confirm_password: String::new(),
            error,
            failed_attempts: 0,
            retry_at: None,
        }
    }

    fn publish_marker(
        path: &Path,
        locked: bool,
    ) -> std::io::Result<oxideterm_atomic_file::Published> {
        if locked {
            oxideterm_atomic_file::publish(path, b"")
        } else {
            oxideterm_atomic_file::publish_removal(path)
        }
    }

    fn clear_passwords(&mut self) {
        self.current_password.zeroize();
        self.new_password.zeroize();
        self.confirm_password.zeroize();
        self.current_password.clear();
        self.new_password.clear();
        self.confirm_password.clear();
    }

    fn retry_blocked(&self) -> bool {
        self.retry_at
            .is_some_and(|retry_at| Instant::now() < retry_at)
    }

    fn take_input_secret(&mut self, input: SettingsInput) -> Option<String> {
        let target = match input {
            SettingsInput::AppLockCurrentPassword => &mut self.current_password,
            SettingsInput::AppLockNewPassword => &mut self.new_password,
            SettingsInput::AppLockConfirmPassword => &mut self.confirm_password,
            _ => return None,
        };
        Some(std::mem::take(target))
    }

    fn replace_input_secret(&mut self, input: SettingsInput, value: String) -> bool {
        let target = match input {
            SettingsInput::AppLockCurrentPassword => &mut self.current_password,
            SettingsInput::AppLockNewPassword => &mut self.new_password,
            SettingsInput::AppLockConfirmPassword => &mut self.confirm_password,
            _ => return false,
        };
        // Replace the previous allocation only after scrubbing its contents.
        target.zeroize();
        *target = value;
        self.error = None;
        true
    }
}

impl Drop for AppLockState {
    fn drop(&mut self) {
        self.clear_passwords();
    }
}

impl WorkspaceApp {
    pub(super) fn inspect_app_lock_configuration(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let store = self.app_lock.store.clone();
        let task = self
            .forwarding_runtime
            .handle()
            .spawn_blocking(move || store.is_configured());
        cx.spawn_in(window, async move |weak, cx| {
            let result = task.await;
            let _ = weak.update_in(cx, |this, window, cx| {
                this.app_lock.configuration_pending = false;
                match result {
                    Ok(Ok(configured)) => this.app_lock.configured = configured,
                    _ if this.app_lock.error.is_none() => {
                        this.app_lock.error =
                            Some("settings_view.general.app_lock_unavailable".to_string())
                    }
                    _ => {}
                }
                if std::mem::take(&mut this.app_lock.lock_after_configure) {
                    this.activate_app_lock(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn activate_app_lock(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_lock.pending || self.app_lock.locked || self.app_lock.dialog.is_some() {
            return;
        }
        if self.app_lock.configuration_pending {
            self.app_lock.lock_after_configure = true;
            return;
        }
        if !self.app_lock.configured {
            self.open_app_lock_dialog(AppLockDialog::Configure, true, window, cx);
            return;
        }
        self.enter_app_lock(cx);
        self.focus_app_lock_screen(window, cx);
    }

    pub(in crate::workspace) fn accepts_launch(&self, epoch: u64, cx: &gpui::App) -> bool {
        !self.app_lock.locked
            && self.app_lock.lock_enter_gen == epoch
            && !self.onboarding_disclaimer_locked()
            && self.workspace_runtime.read(cx).accepts_launches()
    }
    fn enter_app_lock(&mut self, cx: &mut Context<Self>) {
        // Close admission immediately, before the worker can block on disk.
        self.set_app_lock_admission(true);
        self.standalone_connections.cancel_pending_starts();
        self.connections
            .flow
            .update(cx, |flow, _| flow.cancel_pending_sftp_opens());
        // A shell launch started before locking must not take focus after unlock.
        self.tab_host.update(cx, |host, _| {
            host.container_reopens.clear();
            host.local_starts.clear();
            host.saved_starts.clear();
        });
        self.app_lock.unlock_exiting = false;
        self.app_lock.unlock_anim_started = None;
        self.app_lock.unlock_presence.reopen();
        self.app_lock.lock_enter_gen = self.app_lock.lock_enter_gen.wrapping_add(1);
        self.app_lock.lock_anim_started =
            (self.tokens.motion.enabled && self.tokens.motion.spatial_enabled).then(Instant::now);
        self.app_lock.error_shake_gen = 0;
        self.persist_app_lock(true, cx);

        // Locking releases forwarded input before sensitive surfaces stop rendering,
        // preventing a held key or mouse button from remaining active remotely.
        self.release_active_remote_desktop_inputs(cx);
        self.finish_rail_resize(cx);
        self.finish_embedded_sftp_sidebar_resize(cx);
        self.finish_sftp_resize(cx);
        self.finish_terminal_command_sender_resize(cx);
        // A locked workspace must not keep sending unattended terminal input.
        self.terminal_command_sender
            .update(cx, |sender, cx| sender.stop_all(cx));
        self.suspend_public_mcp_runtime(cx);
        self.host_tools
            .update(cx, |tools, _| tools.clear_ai_reads());
        self.sync_main_window_activity(cx);
        self.sync_window_frame_delivery(cx);
        self.sync_forwarding_sampling_visibility(cx);
        // Retire the visible surfaces when the lock takes ownership, not on
        // each password edit. Unlocked frames resume normal visibility sync.
        self.sync_ai_workspace_visibility(cx);
        self.sync_knowledge_cache_visibility(cx);
        self.sync_terminal_render_caches(cx);
        self.sync_host_tools_lifecycle(false, cx);
        self.workspace_runtime.update(cx, |runtime, cx| {
            runtime.set_window_visible(false, cx);
        });
        self.finish_split_drag(cx);
        self.close_terminal_command_overlays(cx);
        self.clear_workspace_tooltip("activity-app-lock", cx);
        self.clear_app_lock_input_state();
        self.app_lock.error = None;
        // Detached tab windows share the workspace lock state but own separate render roots.
        cx.refresh_windows();
    }

    fn set_app_lock_admission(&mut self, locked: bool) {
        let admission = self.public_mcp.admission();
        let mut suspended = admission.lock();
        self.app_lock.locked = locked;
        *suspended = locked;
    }

    fn persist_app_lock(&mut self, locked: bool, cx: &mut Context<Self>) {
        self.app_lock.pending = true;
        let path = self.app_lock.marker_path.clone();
        let task = self.forwarding_runtime.handle().spawn_blocking(move || {
            let audit = locked.then(|| {
                oxideterm_audit::AuditOperation::begin(
                    oxideterm_audit::AuditCategory::Security,
                    "app_lock",
                    None,
                    None,
                )
            });
            let result = AppLockState::publish_marker(&path, locked)
                .map(|published| published.into_result().is_ok());
            if let Some(audit) = audit {
                audit.finish(
                    if matches!(result, Ok(true)) {
                        oxideterm_audit::AuditOutcome::Succeeded
                    } else {
                        oxideterm_audit::AuditOutcome::Failed
                    },
                    oxideterm_audit::AuditEvidence::Lifecycle,
                    None,
                    None,
                );
            }
            result
        });
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let _ = weak.update(cx, |this, cx| {
                this.app_lock.pending = false;
                // A directory sync failure cannot undo a published removal. A failure
                // before removal leaves the workspace locked and admission closed.
                if !locked && matches!(result, Ok(Ok(_))) {
                    this.set_app_lock_admission(false);
                    this.complete_app_unlock(cx);
                }
                if !matches!(result, Ok(Ok(true))) {
                    if this.app_lock.locked {
                        this.app_lock.error = Some(APP_LOCK_STATE_UNAVAILABLE.to_string());
                    }
                    this.push_workspace_notice(
                        TerminalNotice {
                            title: this.i18n.t(APP_LOCK_STATE_UNAVAILABLE),
                            description: None,
                            status_text: None,
                            progress: None,
                            variant: TerminalNoticeVariant::Warning,
                        },
                        cx,
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn focus_app_lock_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_app_lock_biometric_availability(cx);
        self.focus_app_lock_input(SettingsInput::AppLockCurrentPassword, window, cx);
        window.set_window_title(&SharedString::from(
            self.i18n.t("settings_view.general.app_lock_window_title"),
        ));
    }

    pub(in crate::workspace) fn open_app_lock_dialog(
        &mut self,
        dialog: AppLockDialog,
        lock_after_configure: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_lock.configuration_pending || self.app_lock.pending || self.app_lock.locked {
            return;
        }
        self.clear_app_lock_input_state();
        self.app_lock.dialog = Some(dialog);
        self.app_lock.lock_after_configure = lock_after_configure;
        self.app_lock.error = None;
        let first_input = match dialog {
            AppLockDialog::Configure => SettingsInput::AppLockNewPassword,
            AppLockDialog::Change | AppLockDialog::Remove => SettingsInput::AppLockCurrentPassword,
        };
        self.focus_app_lock_input(first_input, window, cx);
        cx.notify();
    }

    pub(in crate::workspace) fn close_app_lock_dialog(&mut self, cx: &mut Context<Self>) {
        if self.app_lock.pending {
            return;
        }
        self.app_lock.dialog = None;
        self.app_lock.lock_after_configure = false;
        self.clear_app_lock_input_state();
        cx.notify();
    }

    fn focus_app_lock_input(
        &mut self,
        input: SettingsInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_settings_input(input, String::new(), cx);
        window.focus(&self.focus_handle, cx);
    }

    pub(in crate::workspace) fn take_app_lock_input_value(
        &mut self,
        input: SettingsInput,
    ) -> Option<String> {
        self.app_lock.take_input_secret(input)
    }

    fn replace_app_lock_input_value(&mut self, input: SettingsInput, value: String) -> bool {
        self.app_lock.replace_input_secret(input, value)
    }

    pub(in crate::workspace) fn commit_focused_app_lock_input(&mut self) {
        let Some(input) = self.focused_settings_input.filter(|input| {
            matches!(
                input,
                SettingsInput::AppLockCurrentPassword
                    | SettingsInput::AppLockNewPassword
                    | SettingsInput::AppLockConfirmPassword
            )
        }) else {
            return;
        };
        let draft = std::mem::take(&mut self.settings_input_draft);
        let _ = self.replace_app_lock_input_value(input, draft);
        self.focused_settings_input = None;
        self.clear_ime_selection();
    }

    fn clear_app_lock_input_state(&mut self) {
        if self.focused_settings_input.is_some_and(|input| {
            matches!(
                input,
                SettingsInput::AppLockCurrentPassword
                    | SettingsInput::AppLockNewPassword
                    | SettingsInput::AppLockConfirmPassword
            )
        }) {
            self.focused_settings_input = None;
        }
        self.settings_input_draft.zeroize();
        self.settings_input_draft.clear();
        self.app_lock.clear_passwords();
        self.ime_marked_text = None;
        self.clear_ime_selection();
    }

    pub(in crate::workspace) fn submit_app_lock_dialog(&mut self, cx: &mut Context<Self>) {
        if self.app_lock.pending {
            return;
        }
        self.commit_focused_app_lock_input();
        let Some(dialog) = self.app_lock.dialog else {
            return;
        };

        if matches!(dialog, AppLockDialog::Configure | AppLockDialog::Change) {
            if self.app_lock.new_password.chars().count() < APP_LOCK_MINIMUM_PASSWORD_LENGTH {
                self.app_lock.error = Some(
                    self.i18n
                        .t("settings_view.general.app_lock_password_too_short"),
                );
                cx.notify();
                return;
            }
            if self.app_lock.new_password != self.app_lock.confirm_password {
                self.app_lock.error = Some(
                    self.i18n
                        .t("settings_view.general.app_lock_password_mismatch"),
                );
                cx.notify();
                return;
            }
        }
        if matches!(dialog, AppLockDialog::Change | AppLockDialog::Remove)
            && self.app_lock.current_password.is_empty()
        {
            self.app_lock.error = Some(
                self.i18n
                    .t("settings_view.general.app_lock_password_required"),
            );
            cx.notify();
            return;
        }

        let current_password = Zeroizing::new(std::mem::take(&mut self.app_lock.current_password));
        let new_password = Zeroizing::new(std::mem::take(&mut self.app_lock.new_password));
        self.app_lock.confirm_password.zeroize();
        self.app_lock.confirm_password.clear();
        self.app_lock.pending = true;
        self.app_lock.error = None;
        let store = self.app_lock.store.clone();
        let runtime = self.forwarding_runtime.handle().clone();
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Security,
            match dialog {
                AppLockDialog::Configure => "app_lock_setup",
                AppLockDialog::Change => "app_lock_change",
                AppLockDialog::Remove => "app_lock_remove",
            },
            None,
            None,
        );
        cx.spawn(async move |weak, cx| {
            let task = runtime.spawn_blocking(move || {
                let result = match dialog {
                    AppLockDialog::Configure => store.is_configured().and_then(|existing| {
                        if existing {
                            Ok(false)
                        } else {
                            store.set_password(new_password).map(|_| true)
                        }
                    }),
                    AppLockDialog::Change => store.change_password(current_password, new_password),
                    AppLockDialog::Remove => store.remove_password(current_password),
                };
                audit.finish(
                    match &result {
                        Ok(true) => oxideterm_audit::AuditOutcome::Succeeded,
                        Ok(false) => oxideterm_audit::AuditOutcome::Denied,
                        Err(_) => oxideterm_audit::AuditOutcome::Failed,
                    },
                    oxideterm_audit::AuditEvidence::Protocol,
                    None,
                    None,
                );
                result
            });
            let result = task
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result.map_err(|error| error.to_string()));
            let _ = weak.update(cx, |this, cx| {
                this.app_lock.pending = false;
                match result {
                    Ok(true) => {
                        let should_lock = dialog == AppLockDialog::Configure
                            && this.app_lock.lock_after_configure;
                        this.app_lock.configured = dialog != AppLockDialog::Remove;
                        this.app_lock.dialog = None;
                        this.app_lock.lock_after_configure = false;
                        if should_lock {
                            this.enter_app_lock(cx);
                            this.focus_settings_input(
                                SettingsInput::AppLockCurrentPassword,
                                String::new(),
                                cx,
                            );
                            this.refresh_app_lock_biometric_availability(cx);
                        } else {
                            this.clear_app_lock_input_state();
                        }
                        cx.refresh_windows();
                    }
                    Ok(false) => {
                        this.app_lock.error = Some(
                            this.i18n
                                .t("settings_view.general.app_lock_incorrect_password"),
                        );
                    }
                    Err(_) => {
                        this.app_lock.error = Some(
                            this.i18n
                                .t("settings_view.general.app_lock_operation_failed"),
                        );
                        this.focused_settings_input = Some(SettingsInput::AppLockCurrentPassword);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn submit_app_unlock(&mut self, cx: &mut Context<Self>) {
        if self.app_lock.pending || self.app_lock.retry_blocked() {
            return;
        }
        self.commit_focused_app_lock_input();
        if self.app_lock.current_password.is_empty() {
            self.app_lock.error = Some(
                self.i18n
                    .t("settings_view.general.app_lock_password_required"),
            );
            self.app_lock.error_shake_gen = self.app_lock.error_shake_gen.wrapping_add(1);
            cx.notify();
            return;
        }

        let password = Zeroizing::new(std::mem::take(&mut self.app_lock.current_password));
        let store = self.app_lock.store.clone();
        let runtime = self.forwarding_runtime.handle().clone();
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Security,
            "app_unlock",
            None,
            Some("password"),
        );
        self.app_lock.pending = true;
        self.app_lock.error = None;
        cx.spawn(async move |weak, cx| {
            let task = runtime.spawn_blocking(move || {
                let result = store.verify_password(password);
                audit.finish(
                    match &result {
                        Ok(true) => oxideterm_audit::AuditOutcome::Succeeded,
                        Ok(false) => oxideterm_audit::AuditOutcome::Denied,
                        Err(_) => oxideterm_audit::AuditOutcome::Failed,
                    },
                    oxideterm_audit::AuditEvidence::Protocol,
                    None,
                    None,
                );
                result
            });
            let result = task
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result.map_err(|error| error.to_string()));
            let _ = weak.update(cx, |this, cx| {
                this.app_lock.pending = false;
                match result {
                    Ok(true) => this.persist_app_lock(false, cx),
                    Ok(false) => {
                        this.register_app_lock_failure(cx);
                    }
                    Err(_) => {
                        this.app_lock.error = Some(
                            this.i18n
                                .t("settings_view.general.app_lock_operation_failed"),
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn submit_biometric_unlock(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_lock.pending || !self.app_lock.biometric_available {
            return;
        }
        let reason = self
            .i18n
            .t("settings_view.general.app_lock_biometric_reason");
        let native_window_handle = app_lock_native_window_handle(window);
        let runtime = self.forwarding_runtime.handle().clone();
        let audit = oxideterm_audit::AuditOperation::begin(
            oxideterm_audit::AuditCategory::Security,
            "app_unlock",
            None,
            Some("biometric"),
        );
        self.app_lock.pending = true;
        self.app_lock.error = None;
        cx.spawn(async move |weak, cx| {
            let task = runtime.spawn_blocking(move || {
                let result = authenticate_biometric(&reason, native_window_handle);
                audit.finish(
                    match &result {
                        Ok(BiometricOutcome::Verified) => oxideterm_audit::AuditOutcome::Succeeded,
                        Ok(BiometricOutcome::Canceled) => oxideterm_audit::AuditOutcome::Cancelled,
                        Ok(BiometricOutcome::Failed | BiometricOutcome::Unavailable) => {
                            oxideterm_audit::AuditOutcome::Denied
                        }
                        Err(_) => oxideterm_audit::AuditOutcome::Failed,
                    },
                    oxideterm_audit::AuditEvidence::Protocol,
                    None,
                    None,
                );
                result
            });
            let result = task
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result.map_err(|error| error.to_string()));
            let _ = weak.update(cx, |this, cx| {
                this.app_lock.pending = false;
                match result {
                    Ok(BiometricOutcome::Verified) => this.persist_app_lock(false, cx),
                    Ok(BiometricOutcome::Canceled) => {
                        // Cancellation is not an authentication failure; password remains ready.
                    }
                    Ok(BiometricOutcome::Failed) => {
                        this.app_lock.error =
                            Some("settings_view.general.app_lock_biometric_failed".to_string());
                    }
                    Ok(BiometricOutcome::Unavailable) => {
                        this.app_lock.biometric_available = false;
                        this.app_lock.error = Some(
                            "settings_view.general.app_lock_biometric_unavailable".to_string(),
                        );
                    }
                    Err(_) => {
                        this.app_lock.error =
                            Some("settings_view.general.app_lock_biometric_failed".to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn complete_app_unlock(&mut self, cx: &mut Context<Self>) {
        self.app_lock.biometric_available = false;
        self.app_lock.biometric_probe_started = false;
        self.app_lock.failed_attempts = 0;
        self.app_lock.retry_at = None;
        self.app_lock.lock_anim_started = None;
        self.clear_app_lock_input_state();
        self.sync_main_window_activity(cx);
        self.sync_window_frame_delivery(cx);
        self.sync_forwarding_sampling_visibility(cx);
        self.sync_host_tools_lifecycle(false, cx);
        let runtime_visible = self.window_registry.any_window_visible();
        self.workspace_runtime.update(cx, |runtime, cx| {
            runtime.set_window_visible(runtime_visible, cx);
        });
        self.needs_active_pane_focus = true;
        for action in std::mem::take(&mut self.app_lock.pending_launches) {
            self.enqueue_window_intent(&window_intent::WindowIntent::new(action), cx);
        }
        if self.tokens.motion.enabled
            && let Some(generation) = self.app_lock.unlock_presence.begin_exit()
        {
            self.app_lock.unlock_exiting = true;
            self.app_lock.unlock_anim_started = Some(Instant::now());
            let delay = if self.tokens.motion.spatial_enabled {
                oxideterm_gpui_ui::motion::scaled_duration(
                    &self.tokens,
                    visual::APP_LOCK_EXIT_BASE_MS,
                ) + Duration::from_millis(60)
            } else {
                oxideterm_gpui_ui::motion::exit_settle_duration(
                    &self.tokens,
                    oxideterm_gpui_ui::motion::MotionDuration::Control,
                )
            };
            cx.spawn(async move |weak, cx| {
                cx.background_executor().timer(delay).await;
                let _ = weak.update(cx, |this, cx| {
                    if this.app_lock.unlock_presence.finish_exit(generation) {
                        this.app_lock.unlock_exiting = false;
                        this.app_lock.unlock_anim_started = None;
                        cx.notify();
                    }
                });
            })
            .detach();
        } else {
            self.app_lock.unlock_exiting = false;
            self.app_lock.unlock_anim_started = None;
        }
        cx.refresh_windows();
    }

    fn refresh_app_lock_biometric_availability(&mut self, cx: &mut Context<Self>) {
        if self.app_lock.biometric_probe_started {
            return;
        }
        self.app_lock.biometric_available = false;
        self.app_lock.biometric_probe_started = true;
        let generation = self.app_lock.lock_enter_gen;
        let runtime = self.forwarding_runtime.handle().clone();
        cx.spawn(async move |weak, cx| {
            // Windows availability is a WinRT async operation; keep it off the GPUI thread.
            let availability = runtime.spawn_blocking(biometric_availability).await;
            let _ = weak.update(cx, |this, cx| {
                if !this.app_lock.locked || this.app_lock.lock_enter_gen != generation {
                    return;
                }
                this.app_lock.biometric_available =
                    matches!(availability, Ok(BiometricAvailability::Available));
                cx.notify();
            });
        })
        .detach();
    }

    fn register_app_lock_failure(&mut self, cx: &mut Context<Self>) {
        self.app_lock.failed_attempts = self.app_lock.failed_attempts.saturating_add(1);
        self.app_lock.error_shake_gen = self.app_lock.error_shake_gen.wrapping_add(1);
        let cooldown = app_lock_failure_cooldown(self.app_lock.failed_attempts);
        self.app_lock.retry_at = Some(Instant::now() + cooldown);
        self.app_lock.error = Some(self.i18n.t(if cooldown == APP_LOCK_EXTENDED_COOLDOWN {
            "settings_view.general.app_lock_too_many_attempts"
        } else {
            "settings_view.general.app_lock_incorrect_password"
        }));
        self.focused_settings_input = Some(SettingsInput::AppLockCurrentPassword);
        cx.spawn(async move |weak, cx| {
            Timer::after(cooldown).await;
            let _ = weak.update(cx, |this, cx| {
                if this
                    .app_lock
                    .retry_at
                    .is_some_and(|retry_at| Instant::now() >= retry_at)
                {
                    this.app_lock.retry_at = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::workspace) fn handle_app_lock_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(target_os = "macos")]
        if self.focus_handle.is_focused(window)
            && self.focused_settings_input == Some(SettingsInput::AppLockCurrentPassword)
            && let Some(text) = crate::platform::password_key_text(&event.keystroke)
        {
            self.replace_platform_ime_text(
                WorkspaceImeTarget::Settings(SettingsInput::AppLockCurrentPassword),
                None,
                text,
                cx,
            );
            window.prevent_default();
            cx.stop_propagation();
            return;
        }
        if self.defer_active_ime_key(&event.keystroke, window, cx) {
            return;
        }
        let key = event.keystroke.key.as_str();
        if matches!(key, "enter" | "return") {
            self.submit_app_unlock(cx);
        } else if key == "escape" {
        } else if self.handle_active_text_input_edit_shortcut(&event.keystroke, cx)
            || self.handle_active_text_input_delete_selection(&event.keystroke, cx)
            || self.handle_active_text_input_navigation(&event.keystroke, cx)
        {
        } else {
            let _ = self.handle_settings_input_key(event, cx);
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    pub(in crate::workspace) fn handle_app_lock_dialog_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.app_lock.dialog.is_none() {
            return false;
        }
        match event.keystroke.key.as_str() {
            "escape" => self.close_app_lock_dialog(cx),
            "enter" | "return" => self.submit_app_lock_dialog(cx),
            _ => return false,
        }
        true
    }

    pub(in crate::workspace) fn render_app_lock_button(
        &self,
        button_size: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let tooltip = self.i18n.t(if self.app_lock.configured {
            "sidebar.tooltips.lock_app"
        } else {
            "sidebar.tooltips.setup_app_lock"
        });
        let button = oxideterm_gpui_ui::button::icon_button(
            &self.tokens,
            Self::render_lucide_icon(
                LucideIcon::Lock,
                self.tokens.metrics.activity_icon_glyph_size,
                rgb(theme.text),
            ),
            oxideterm_gpui_ui::button::IconButtonOptions {
                size: button_size,
                radius: oxideterm_gpui_ui::button::ButtonRadius::Md,
                hover_background: Some(rgb(theme.bg_hover)),
                idle_opacity: 1.0,
                ..oxideterm_gpui_ui::button::IconButtonOptions::compact(button_size)
            },
        );
        button
            .id("activity-app-lock")
            .relative()
            .on_mouse_move(
                cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                    this.queue_workspace_tooltip(
                        "activity-app-lock",
                        tooltip.clone(),
                        f32::from(event.position.x) + 12.0,
                        f32::from(event.position.y) + 16.0,
                        cx,
                    );
                }),
            )
            .on_hover(cx.listener(|this, hovered: &bool, _window, cx| {
                if !*hovered {
                    this.clear_workspace_tooltip("activity-app-lock", cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, window, cx| {
                    this.activate_app_lock(window, cx);
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }

    pub(super) fn settings_app_lock_state(&self) -> (bool, bool, Option<String>) {
        (
            self.app_lock.configured,
            self.app_lock.pending || self.app_lock.configuration_pending,
            self.app_lock.error.clone(),
        )
    }

    pub(in crate::workspace) fn render_app_lock_dialog(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let dialog = self.app_lock.dialog?;
        let (title_key, description_key, submit_key) = match dialog {
            AppLockDialog::Configure => (
                "settings_view.general.app_lock_setup_title",
                "settings_view.general.app_lock_setup_description",
                "settings_view.general.app_lock_set_password",
            ),
            AppLockDialog::Change => (
                "settings_view.general.app_lock_change_title",
                "settings_view.general.app_lock_change_description",
                "settings_view.general.app_lock_change_password",
            ),
            AppLockDialog::Remove => (
                "settings_view.general.app_lock_remove_title",
                "settings_view.general.app_lock_remove_description",
                "settings_view.general.app_lock_remove",
            ),
        };
        let pending = self.app_lock.pending;
        let mut fields = div()
            .px(px(24.0))
            .py(px(18.0))
            .flex()
            .flex_col()
            .gap(px(12.0));
        if matches!(dialog, AppLockDialog::Change | AppLockDialog::Remove) {
            fields = fields.child(self.portable_password_field(
                "settings_view.general.app_lock_current_password",
                SettingsInput::AppLockCurrentPassword,
                &self.app_lock.current_password,
                cx,
            ));
        }
        if matches!(dialog, AppLockDialog::Configure | AppLockDialog::Change) {
            fields = fields
                .child(self.portable_password_field(
                    "settings_view.general.app_lock_new_password",
                    SettingsInput::AppLockNewPassword,
                    &self.app_lock.new_password,
                    cx,
                ))
                .child(self.portable_password_field(
                    "settings_view.general.app_lock_confirm_password",
                    SettingsInput::AppLockConfirmPassword,
                    &self.app_lock.confirm_password,
                    cx,
                ));
        }
        fields = fields.when_some(self.app_lock.error.clone(), |fields, error| {
            fields.child(self.app_lock_error_message(error))
        });

        let form = dialog_content(&self.tokens)
            .w(px(APP_LOCK_DIALOG_WIDTH))
            .max_w(relative(0.92))
            .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            })
            .child(
                dialog_header(&self.tokens)
                    .child(dialog_title(&self.tokens, self.i18n.t(title_key)))
                    .child(dialog_description(
                        &self.tokens,
                        self.i18n.t(description_key),
                    )),
            )
            .child(fields)
            .child(
                dialog_footer(&self.tokens)
                    .child(self.standard_footer_action_button(
                        self.i18n.t("common.actions.cancel"),
                        ButtonVariant::Outline,
                        ConfirmDialogAction::Cancel,
                        pending,
                        |this, _event, _window, cx| this.close_app_lock_dialog(cx),
                        cx,
                    ))
                    .child(self.standard_footer_action_button(
                        if pending {
                            self.i18n.t("settings_view.general.app_lock_pending")
                        } else {
                            self.i18n.t(submit_key)
                        },
                        if dialog == AppLockDialog::Remove {
                            ButtonVariant::Destructive
                        } else {
                            ButtonVariant::Default
                        },
                        ConfirmDialogAction::Confirm,
                        pending,
                        |this, _event, _window, cx| this.submit_app_lock_dialog(cx),
                        cx,
                    )),
            );
        Some(staged_dialog_overlay(
            &self.tokens,
            ("app-lock-dialog", dialog as usize),
            TauriBackdropRole::Dialog,
            staged_overlay_root().on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.close_app_lock_dialog(cx);
                    cx.stop_propagation();
                }),
            ),
            overlay_content_boundary(form),
            8.0,
            oxideterm_gpui_ui::motion::MotionDuration::Control,
            true,
        ))
    }

    fn lock_controls(&self, interactive: bool, cx: &mut Context<Self>) -> LockControls {
        let blocked = self.app_lock.retry_blocked();
        let can_submit = interactive && !self.app_lock.pending && !blocked;
        let icon_source = crate::app_icon::app_icon_trimmed_source_sized(
            self.settings_store.settings().appearance.app_icon,
            APP_LOCK_BRAND_ICON_SIZE,
        );
        let modern = self.tokens.is_modern_shell();
        let action_height = if modern { 38.0 } else { 36.0 };
        let control_radius = if modern {
            self.tokens.radii.modern_scaled(10.0, 12.0)
        } else {
            self.tokens.radii.md
        };
        let unlock_button = self
            .standard_footer_action_button(
                if self.app_lock.pending {
                    self.i18n.t("settings_view.general.app_lock_unlocking")
                } else if blocked {
                    self.i18n
                        .t("settings_view.general.app_lock_wait_before_retry")
                } else {
                    self.i18n.t("settings_view.general.app_lock_unlock")
                },
                ButtonVariant::Default,
                ConfirmDialogAction::Confirm,
                !can_submit,
                |this, _event, _window, cx| this.submit_app_unlock(cx),
                cx,
            )
            .flex_1()
            .min_w(px(110.0))
            .h(px(action_height))
            .justify_center()
            .when(modern, |button| button.rounded(px(control_radius)));

        let biometric_button = (interactive && self.app_lock.biometric_available).then(|| {
            let group_id: SharedString = "app-lock-biometric-action".into();
            let idle_color = if self.app_lock.pending {
                self.tokens.ui.text_muted
            } else if modern {
                self.tokens.ui.text_heading
            } else {
                self.tokens.ui.text_secondary
            };
            let hover_color = self.tokens.ui.text_heading;
            let mut icon = svg()
                .path(LucideIcon::ShieldCheck.path())
                .size(px(14.0))
                .text_color(rgb(idle_color));
            if !self.app_lock.pending {
                icon = icon.group_hover(group_id.clone(), move |style| {
                    style.text_color(rgb(hover_color))
                });
            }
            self.workspace_toolbar_action_button(
                if self.app_lock.pending {
                    self.i18n
                        .t("settings_view.general.app_lock_biometric_verifying")
                } else {
                    self.i18n.t(if cfg!(target_os = "windows") {
                        "settings_view.general.app_lock_windows_hello_unlock"
                    } else {
                        "settings_view.general.app_lock_biometric_unlock"
                    })
                },
                Some(icon.into_any_element()),
                ToolbarButtonOptions {
                    button: ButtonOptions {
                        variant: if modern {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Outline
                        },
                        size: ButtonSize::Default,
                        radius: ButtonRadius::Md,
                        disabled: self.app_lock.pending,
                    },
                    height: Some(action_height),
                    padding_x: Some(14.0),
                    font_size: Some(self.tokens.metrics.ui_text_sm),
                    text_color: Some(rgb(idle_color)),
                    hover_text_color: (!self.app_lock.pending).then(|| rgb(hover_color)),
                    ..ToolbarButtonOptions::default()
                },
                cx.listener(|this, _event, window, cx| {
                    this.submit_biometric_unlock(window, cx);
                    cx.stop_propagation();
                }),
            )
            .flex_none()
            .justify_center()
            .when(modern, |button| button.rounded(px(control_radius)))
            .id(group_id.clone())
            .group(group_id)
        });
        let password_focused =
            self.focused_settings_input == Some(SettingsInput::AppLockCurrentPassword);
        let password_value = if password_focused {
            self.settings_input_draft.as_str()
        } else if interactive {
            self.app_lock.current_password.as_str()
        } else {
            ""
        };
        let password_target = WorkspaceImeTarget::Settings(SettingsInput::AppLockCurrentPassword);
        let password = self
            .text_input_with_workspace_ime(
                password_target,
                self.workspace_text_input(
                    password_target,
                    TextInputView {
                        value: password_value,
                        placeholder: self
                            .i18n
                            .t("settings_view.general.app_lock_unlock_placeholder"),
                        focused: password_focused,
                        caret_visible: self.input_caret.visible(),
                        secret: true,
                        selected_all: false,
                        selected_range: self.ime_selected_range_for_target(password_target, cx),
                        marked_text: self.marked_text_for_target(password_target, cx),
                    },
                )
                .w_full()
                .when(modern, |input| {
                    input
                        .h(px(action_height))
                        .px(px(14.0))
                        .rounded(px(control_radius))
                }),
                move |this, cx| {
                    this.focus_settings_input(
                        SettingsInput::AppLockCurrentPassword,
                        String::new(),
                        cx,
                    );
                },
                cx,
            )
            .into_any_element();
        LockControls {
            password,
            unlock_button: unlock_button.into_any_element(),
            biometric_button: biometric_button.map(IntoElement::into_any_element),
            icon_source,
        }
    }
    fn lock_screen(&self, interactive: bool, cx: &App) -> LockScreen<'_> {
        LockScreen {
            tokens: self.tokens,
            settings: self.settings_store.settings(),
            i18n: &self.i18n,
            error: if interactive {
                self.app_lock.error.as_deref()
            } else {
                None
            },
            quit_pending: self.knowledge_state().read(cx).app_quit_pending(),
            lock_enter_gen: self.app_lock.lock_enter_gen,
            error_shake_gen: self.app_lock.error_shake_gen,
            lock_anim_started: self.app_lock.lock_anim_started,
            unlock_anim_started: self.app_lock.unlock_anim_started,
        }
    }
    pub(in crate::workspace) fn render_app_lock_screen(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let titlebar_visible = self.window_titlebar_visible(window);
        let controls = self.lock_controls(true, cx);
        let titlebar = titlebar_visible.then(|| self.render_locked_title_bar(window, cx));
        self.lock_screen(true, cx)
            .render(window, controls, titlebar)
            .track_focus(&self.focus_handle)
            .key_context("Workspace")
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.tab_host.read(cx).close_confirm() == Some(&TabCloseConfirm::ApplicationQuit)
                {
                    this.handle_tab_close_confirm_key(event, window, cx);
                    window.prevent_default();
                    cx.stop_propagation();
                } else {
                    this.handle_app_lock_key(event, window, cx);
                }
            }))
            .when(
                self.tab_host.read(cx).close_confirm() == Some(&TabCloseConfirm::ApplicationQuit),
                |root| root.child(self.render_tab_close_confirm_dialog(cx)),
            )
            .child(WorkspaceImeElement::new(
                cx.entity(),
                self.focus_handle.clone(),
                window.window_handle().window_id(),
            ))
            .into_any_element()
    }

    pub(in crate::workspace) fn render_app_lock_exit_overlay(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let titlebar_visible = self.window_titlebar_visible(window);
        let controls = self.lock_controls(false, cx);
        let titlebar = titlebar_visible.then(|| self.render_locked_title_bar(window, cx));
        self.lock_screen(false, cx)
            .render_exit(window, controls, titlebar)
    }
    fn app_lock_error_message(&self, error: String) -> AnyElement {
        oxideterm_gpui_settings_view::app_lock_page::render_app_lock_error(
            &self.tokens,
            &self.i18n,
            error,
        )
    }
}

#[cfg(target_os = "windows")]
fn app_lock_native_window_handle(window: &Window) -> Option<isize> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return None;
    };
    Some(handle.hwnd.get())
}

#[cfg(not(target_os = "windows"))]
fn app_lock_native_window_handle(_window: &Window) -> Option<isize> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_lock_survives_a_new_workspace_until_unlocked() {
        let executable = std::env::current_exe().unwrap();
        let fixture_key = "OXIDETERM_APP_LOCK_TEST_DIR";
        let Some(root) = std::env::var_os(fixture_key) else {
            let directory = tempfile::tempdir_in(executable.parent().unwrap()).unwrap();
            let child = directory.path().join(executable.file_name().unwrap());
            std::fs::hard_link(executable, &child).unwrap();
            std::fs::write(directory.path().join("portable"), []).unwrap();
            let output = std::process::Command::new(child)
                .args([
                    "app_lock_survives_a_new_workspace_until_unlocked",
                    "--nocapture",
                ])
                .env(fixture_key, directory.path())
                .env_remove("APPIMAGE")
                .current_dir(directory.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        };

        oxideterm_portable_runtime::initialize_portable_runtime().unwrap();
        let settings = oxideterm_settings::default_settings_path();
        assert!(settings.starts_with(PathBuf::from(root)));
        oxideterm_portable_runtime::keystore::create_portable_keystore("test-only-vault-password")
            .unwrap();
        let store = AppLockStore::new();
        store
            .set_password(Zeroizing::new("test-only-app-password".into()))
            .unwrap();

        let state = AppLockState::load(store.clone(), &settings);
        assert!(store.is_configured().unwrap());
        assert!(!state.locked, "configuring a password alone does not lock");
        AppLockState::publish_marker(&state.marker_path, true)
            .unwrap()
            .into_result()
            .unwrap();
        assert_eq!(std::fs::read(&state.marker_path).unwrap(), b"");
        drop(state);

        let reopened = AppLockState::load(store.clone(), &settings);
        assert!(reopened.locked, "a new workspace must start locked");
        AppLockState::publish_marker(&reopened.marker_path, false)
            .unwrap()
            .into_result()
            .unwrap();
        assert!(!AppLockState::load(store, &settings).locked);
    }

    #[test]
    fn repeated_failures_switch_to_extended_cooldown() {
        assert_eq!(app_lock_failure_cooldown(4), APP_LOCK_FAILURE_COOLDOWN);
        assert_eq!(app_lock_failure_cooldown(5), APP_LOCK_EXTENDED_COOLDOWN);
        assert_eq!(app_lock_failure_cooldown(20), APP_LOCK_EXTENDED_COOLDOWN);
    }

    #[test]
    fn focused_password_handoff_moves_one_allocation_between_owners() {
        let mut state = AppLockState {
            store: AppLockStore::new(),
            marker_path: PathBuf::new(),
            configured: true,
            configuration_pending: false,
            locked: false,
            pending_launches: Vec::new(),
            unlock_presence: oxideterm_gpui_ui::motion::ExitPresence::visible(),
            lock_enter_gen: 0,
            lock_anim_started: None,
            unlock_anim_started: None,
            error_shake_gen: 0,
            unlock_exiting: false,
            dialog: Some(AppLockDialog::Change),
            lock_after_configure: false,
            pending: false,
            biometric_available: false,
            biometric_probe_started: false,
            current_password: "current-secret".into(),
            new_password: String::new(),
            confirm_password: String::new(),
            error: Some("stale-error".into()),
            failed_attempts: 0,
            retry_at: None,
        };
        let allocation = state.current_password.as_ptr();

        let draft = state
            .take_input_secret(SettingsInput::AppLockCurrentPassword)
            .expect("app lock password input");

        assert_eq!(draft.as_ptr(), allocation);
        assert!(state.current_password.is_empty());
        assert!(state.replace_input_secret(SettingsInput::AppLockCurrentPassword, draft));
        assert_eq!(state.current_password.as_ptr(), allocation);
        assert!(state.error.is_none());
    }
}
