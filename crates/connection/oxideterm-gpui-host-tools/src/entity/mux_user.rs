use super::*;
use crate::delivery::HostToolsReliableDelivery;
use oxideterm_connection_monitor::mux_user::{
    MUX_SUDO_PROMPT_SENTINEL, MuxSudoFailure, MuxSudoMode, build_mux_user_list_command,
    classify_mux_sudo_stderr, mux_sudo_stdin_payload, parse_mux_user_directory,
    validate_mux_sudo_user, wrap_mux_sudo_command, wrap_mux_sudo_terminal_command,
};
#[cfg(not(target_family = "wasm"))]
use tokio_util::task::AbortOnDropHandle;
use zeroize::{Zeroize, Zeroizing};

const MUX_USER_LIST_TIMEOUT: Duration = Duration::from_secs(15);
const MUX_USER_LIST_MAX_OUTPUT: usize = 256 * 1024;
const MUX_SUDO_VERIFY_TIMEOUT: Duration = Duration::from_secs(15);
const MUX_SUDO_VERIFY_MAX_OUTPUT: usize = 16 * 1024;
const MUX_SUDO_ID_COMMAND: &str = "id -un";

pub(crate) struct MuxSudoSpec {
    pub connection_id: String,
    pub user: String,
    pub password: Option<Zeroizing<String>>,
    pub credential_generation: u64,
}

pub(crate) struct MuxSudoCaptureInfo {
    pub connection_id: String,
    pub user: String,
    pub password_supplied: bool,
    pub credential_generation: u64,
}

pub(crate) fn wrap_mux_sudo_target(
    inner: HostCaptureTarget,
    spec: Option<MuxSudoSpec>,
) -> (HostCaptureTarget, Option<MuxSudoCaptureInfo>) {
    let Some(spec) = spec else {
        return (inner, None);
    };
    let info = MuxSudoCaptureInfo {
        connection_id: spec.connection_id,
        user: spec.user.clone(),
        password_supplied: spec.password.is_some(),
        credential_generation: spec.credential_generation,
    };
    #[cfg(not(target_family = "wasm"))]
    let target: HostCaptureTarget = std::sync::Arc::new(MuxSudoCapture {
        inner,
        user: spec.user,
        password: spec.password,
    });
    #[cfg(target_family = "wasm")]
    let target: HostCaptureTarget = {
        let _ = spec;
        inner
    };
    (target, Some(info))
}

pub(super) fn mux_sudo_output_failure_for_result(
    result: &Result<HostCommandOutput, ()>,
    info: &Option<MuxSudoCaptureInfo>,
) -> Option<MuxSudoFailureEvent> {
    mux_sudo_output_failure(result.as_ref().ok()?, info)
}

pub(crate) fn mux_sudo_output_failure(
    output: &HostCommandOutput,
    info: &Option<MuxSudoCaptureInfo>,
) -> Option<MuxSudoFailureEvent> {
    let info = info.as_ref()?;
    let kind = classify_mux_sudo_stderr(&output.stderr, info.password_supplied)?;
    Some(MuxSudoFailureEvent {
        connection_id: info.connection_id.clone(),
        user: info.user.clone(),
        kind,
        credential_generation: info.credential_generation,
    })
}

/// `Ok(true)` means sudo actually prompted and accepted the password.
/// `Ok(false)` means sudo authorized without a password challenge (NOPASSWD or
/// active timestamp), so the submitted value proved nothing and must not be
/// cached. Both outcomes allow closing the dialog and running non-interactive
/// captures.
pub(super) fn classify_mux_sudo_verify_output(
    exit_code: Option<i32>,
    stderr: &str,
) -> Result<bool, MuxSudoFailure> {
    let kind = classify_mux_sudo_stderr(stderr, true);
    if exit_code == Some(0) && kind.is_none() {
        Ok(stderr.contains(MUX_SUDO_PROMPT_SENTINEL))
    } else {
        Err(kind.unwrap_or(MuxSudoFailure::AuthFailed))
    }
}

#[cfg(not(target_family = "wasm"))]
struct MuxSudoCapture {
    inner: HostCaptureTarget,
    user: String,
    password: Option<Zeroizing<String>>,
}

#[cfg(not(target_family = "wasm"))]
fn secret_output_to_command(out: HostSecretCommandOutput) -> HostCommandOutput {
    let mut out = out;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    out.stdout.zeroize();
    out.stderr.zeroize();
    HostCommandOutput {
        stdout,
        stderr,
        exit_code: out.exit_code,
        truncated: out.truncated,
    }
}

#[cfg(not(target_family = "wasm"))]
impl MuxSudoCapture {
    fn sudo_command(&self, command: &str) -> Result<String, HostCaptureFailure> {
        let mode = if self.password.is_some() {
            MuxSudoMode::PasswordStdin
        } else {
            MuxSudoMode::NonInteractive
        };
        wrap_mux_sudo_command(&self.user, command, mode)
            .map_err(|_| HostCaptureFailure::NotSubmitted)
    }
}

#[cfg(not(target_family = "wasm"))]
impl HostCapture for MuxSudoCapture {
    fn capture_observed<'a>(
        &'a self,
        command: &'a str,
        timeout: Duration,
        max_output_size: usize,
        report: &'a mut oxideterm_ssh::SshSnapshotDiagnostics,
    ) -> HostCaptureFuture<'a, HostCommandOutput, HostCaptureFailure> {
        Box::pin(async move {
            let wrapped = self.sudo_command(command)?;
            if let Some(password) = &self.password {
                let out = self
                    .inner
                    .capture_input_observed(
                        &wrapped,
                        mux_sudo_stdin_payload(password),
                        timeout,
                        max_output_size,
                        report,
                    )
                    .await?;
                Ok(secret_output_to_command(out))
            } else {
                self.inner
                    .capture_observed(&wrapped, timeout, max_output_size, report)
                    .await
            }
        })
    }

    fn run_command_capture<'a>(
        &'a self,
        command: &'a str,
        timeout: Duration,
        max_output_size: usize,
    ) -> HostCaptureFuture<'a, HostCommandOutput> {
        Box::pin(async move {
            let wrapped = self.sudo_command(command).map_err(|_| ())?;
            if let Some(password) = &self.password {
                let out = self
                    .inner
                    .run_secret_command_capture_with_stdin(
                        &wrapped,
                        mux_sudo_stdin_payload(password),
                        timeout,
                        max_output_size,
                    )
                    .await?;
                Ok(secret_output_to_command(out))
            } else {
                self.inner
                    .run_command_capture(&wrapped, timeout, max_output_size)
                    .await
            }
        })
    }

    fn capture_input_observed<'a>(
        &'a self,
        command: &'a str,
        stdin: Zeroizing<Vec<u8>>,
        timeout: Duration,
        max_output_size: usize,
        report: &'a mut oxideterm_ssh::SshSnapshotDiagnostics,
    ) -> HostCaptureFuture<'a, HostSecretCommandOutput, HostCaptureFailure> {
        self.inner
            .capture_input_observed(command, stdin, timeout, max_output_size, report)
    }

    fn run_secret_command_capture_with_stdin<'a>(
        &'a self,
        command: &'a str,
        stdin: Zeroizing<Vec<u8>>,
        timeout: Duration,
        max_output_size: usize,
    ) -> HostCaptureFuture<'a, HostSecretCommandOutput> {
        self.inner
            .run_secret_command_capture_with_stdin(command, stdin, timeout, max_output_size)
    }
}

impl HostToolsEntity {
    pub(crate) fn mux_user_selector_supported(&self, connection_id: &str) -> bool {
        #[cfg(target_family = "wasm")]
        {
            let _ = connection_id;
            false
        }
        #[cfg(not(target_family = "wasm"))]
        {
            !self.is_local_target(connection_id)
                && matches!(
                    self.connection_os_type(connection_id).as_deref(),
                    Some(os) if os != "Windows"
                )
        }
    }

    pub(crate) fn sync_mux_user_host(&mut self, connection_id: &str, cx: &mut Context<Self>) {
        if !self.mux_user_selector_supported(connection_id) {
            if self.host_tmux.user.host.is_some()
                || !self.host_tmux.user.sudo_passwords.is_empty()
                || self.ui.host_mux_sudo_dialog.is_some()
            {
                self.reset_mux_user_state();
            }
            return;
        }
        if self.host_tmux.user.host.as_deref() == Some(connection_id) {
            // Resume an interrupted initial lookup, not a failed request.
            if self.host_tmux.user.login_user.is_none() && !self.host_tmux.user.failed {
                self.ensure_mux_user_list(false, cx);
            }
            return;
        }
        let switching_away = self.host_tmux.user.host.is_some();
        self.reset_mux_user_state();
        if switching_away {
            self.clear_mux_user_views(connection_id, cx);
        }
        self.host_tmux.user.host = Some(connection_id.to_owned());
        self.ensure_mux_user_list(false, cx);
        cx.notify();
    }

    // Drops session secrets and bumps the epoch so late task callbacks are ignored.
    pub(super) fn reset_mux_user_state(&mut self) {
        let mut fresh = MuxUserPanelState::new();
        fresh.epoch = self.host_tmux.user.epoch.wrapping_add(1);
        fresh.list_epoch = self.host_tmux.user.list_epoch.wrapping_add(1);
        self.host_tmux.user = fresh;
        if let Some(mut dialog) = self.ui.host_mux_sudo_dialog.take() {
            dialog.password.zeroize();
        }
        if self
            .ui
            .input_is_focused(HostToolsTextInput::MuxSudoPassword)
        {
            self.ui.clear_input_focus();
        }
    }

    /// Same connection ID after a transport replacement or removal: cached
    /// sudo secrets and open dialogs belong to the old transport. Keep the user
    /// list and selected user so the next refresh re-authorizes cleanly.
    pub(super) fn invalidate_mux_sudo_for_transport_change(&mut self, cx: &mut Context<Self>) {
        self.cancel_mux_user_list();
        self.host_tmux.user.epoch = self.host_tmux.user.epoch.wrapping_add(1);
        self.host_tmux.user.sudo_passwords.clear();
        self.host_tmux.user.sudo_error = None;
        self.host_tmux.user.prompt_dismissed = false;
        if let Some(mut dialog) = self.ui.host_mux_sudo_dialog.take() {
            dialog.password.zeroize();
        }
        if self
            .ui
            .input_is_focused(HostToolsTextInput::MuxSudoPassword)
        {
            self.ui.clear_input_focus();
        }
        cx.notify();
    }

    fn clear_mux_user_views(&mut self, connection_id: &str, cx: &mut Context<Self>) {
        #[cfg(not(target_family = "wasm"))]
        self.abort_snapshot_tasks(None, Some(ContextSidebarTool::Tmux));
        self.host_tmux.snapshot_running = None;
        self.host_tmux.snapshot_in_flight = false;
        self.host_tmux.snapshot_target_user = None;
        self.host_tmux.snapshot = None;
        self.host_tmux.last_error = None;
        self.host_tmux.mux.clear_host();
        self.host_tmux.mux.host = connection_id.to_owned();
        self.ui.host_tmux_expanded_session_id = None;
        self.ui.host_tmux_expanded_window_id = None;
        self.dialog_failure = None;
        self.page_failure = None;
        // A previous user's Unavailable tmux snapshot marks the shared
        // (connection, Tmux, provider) poll key stopped. Carrying that flag into
        // the next selected user would block its very first snapshot request.
        self.poll_failures
            .retain(|(id, tool, _), _| !(id == connection_id && *tool == ContextSidebarTool::Tmux));
        self.snapshot_poll_key = None;
        cx.notify();
    }

    pub(crate) fn mux_selected_sudo_user(&self, connection_id: &str) -> Option<String> {
        if !self.mux_user_selector_supported(connection_id)
            || self.host_tmux.user.host.as_deref() != Some(connection_id)
        {
            return None;
        }
        let user = self.host_tmux.user.selected_user.as_deref()?;
        validate_mux_sudo_user(user).ok()
    }

    pub(crate) fn mux_sudo_spec_for(&self, connection_id: &str) -> Option<MuxSudoSpec> {
        let user = self.mux_selected_sudo_user(connection_id)?;
        // Cached password belongs only to this user selection and is never logged.
        let password = self
            .host_tmux
            .user
            .sudo_passwords
            .get(&user)
            .map(|password| Zeroizing::new(password.as_str().to_owned()));
        let credential_generation = self.host_tmux.user.password_generation(&user);
        Some(MuxSudoSpec {
            connection_id: connection_id.to_string(),
            user,
            password,
            credential_generation,
        })
    }

    pub(crate) fn wrap_mux_terminal_command(&self, connection_id: &str, command: String) -> String {
        let Some(user) = self.mux_selected_sudo_user(connection_id) else {
            return command;
        };
        wrap_mux_sudo_terminal_command(&user, &command).unwrap_or(command)
    }

    pub(super) fn wrap_mux_pending_capture(
        &self,
        connection_id: &str,
        mut target: PendingHostCapture,
    ) -> Option<(PendingHostCapture, Option<MuxSudoCaptureInfo>)> {
        // Pre-authorized AI routes run on their bound node as the authorized
        // account. Replacing them with the sidebar's sudo user would execute
        // pane commands on another user's multiplexer server.
        if target.authorized_route {
            return Some((target, None));
        }
        let Some(spec) = self.mux_sudo_spec_for(connection_id) else {
            return Some((target, None));
        };
        #[cfg(not(target_family = "wasm"))]
        {
            // Sudo runs on fresh exec channels: never the persistent snapshot
            // shell, and never an SshAction target that rejects stdin payloads.
            // If a fresh exec target is unavailable, skip this capture rather
            // than silently falling back to an un-sudo target running as the
            // original login user (which shows the wrong user's sessions).
            let plain = self
                .host_command_target(connection_id)
                .filter(|_| self.page_transport_matches(connection_id))?;
            let (wrapped, info) = wrap_mux_sudo_target(plain, Some(spec));
            target.target = wrapped;
            Some((target, info))
        }
        #[cfg(target_family = "wasm")]
        {
            Some((target, None))
        }
    }

    pub fn select_mux_user(&mut self, user: &str, cx: &mut Context<Self>) {
        let Ok(validated) = validate_mux_sudo_user(user) else {
            return;
        };
        let Some(connection_id) = self.selected_connection_id_owned() else {
            return;
        };
        if !self.mux_user_selector_supported(&connection_id) {
            return;
        }
        self.sync_mux_user_host(&connection_id, cx);
        let next_selected = if self.host_tmux.user.login_user.as_deref() == Some(validated.as_str())
        {
            None
        } else {
            Some(validated)
        };
        if self.host_tmux.user.selected_user == next_selected {
            self.host_tmux.user.menu_open = false;
            cx.notify();
            return;
        }
        self.host_tmux.user.epoch = self.host_tmux.user.epoch.wrapping_add(1);
        self.host_tmux.user.sudo_error = None;
        self.host_tmux.user.prompt_dismissed = false;
        self.host_tmux.user.selected_user = next_selected;
        self.host_tmux.user.menu_open = false;
        if let Some(mut dialog) = self.ui.host_mux_sudo_dialog.take() {
            dialog.password.zeroize();
        }
        if self
            .ui
            .input_is_focused(HostToolsTextInput::MuxSudoPassword)
        {
            self.ui.clear_input_focus();
        }
        self.clear_mux_user_views(&connection_id, cx);
        self.request_active_tool_snapshot(HostSnapshotFeedback::Silent, cx);
        cx.notify();
    }

    pub fn toggle_mux_user_menu(&mut self, cx: &mut Context<Self>) {
        let Some(connection_id) = self.selected_connection_id_owned() else {
            return;
        };
        if !self.mux_user_selector_supported(&connection_id) {
            return;
        }
        self.sync_mux_user_host(&connection_id, cx);
        let opening = !self.host_tmux.user.menu_open;
        self.host_tmux.user.menu_open = opening;
        if opening {
            self.ensure_mux_user_list(false, cx);
        }
        cx.notify();
    }

    pub fn close_mux_user_menu(&mut self, cx: &mut Context<Self>) {
        if self.host_tmux.user.menu_open {
            self.host_tmux.user.menu_open = false;
            cx.notify();
        }
    }

    pub fn refresh_mux_user_list(&mut self, cx: &mut Context<Self>) {
        self.ensure_mux_user_list(true, cx);
    }

    pub(super) fn cancel_mux_user_list(&mut self) {
        let user = &mut self.host_tmux.user;
        if user.list_task.take().is_some() {
            // A result already queued for this connection belongs to the old transport.
            user.list_epoch = user.list_epoch.wrapping_add(1);
        }
    }

    pub(crate) fn ensure_mux_user_list(&mut self, force: bool, cx: &mut Context<Self>) {
        #[cfg(target_family = "wasm")]
        {
            let _ = force;
            let _ = cx;
            return;
        }
        #[cfg(not(target_family = "wasm"))]
        {
            let Some(connection_id) = self.host_tmux.user.host.clone() else {
                return;
            };
            if !self.mux_user_selector_supported(&connection_id)
                || self.host_tmux.user.list_task.is_some()
            {
                return;
            }
            if !force && self.host_tmux.user.login_user.is_some() {
                return;
            }
            let Some(runtime) = self.lifecycle_runtime.clone() else {
                self.host_tmux.user.failed = true;
                return;
            };
            let Some(target) = self
                .host_command_target(&connection_id)
                .filter(|_| self.page_transport_matches(&connection_id))
            else {
                self.host_tmux.user.failed = true;
                cx.notify();
                return;
            };
            let list_epoch = self.host_tmux.user.list_epoch.wrapping_add(1);
            self.host_tmux.user.list_epoch = list_epoch;
            self.host_tmux.user.failed = false;
            let command = build_mux_user_list_command();
            // Dropping the foreground task must also stop the underlying SSH read.
            let join = AbortOnDropHandle::new(runtime.spawn(async move {
                let mut details = SnapshotDetails::default();
                target
                    .capture_observed(
                        &command,
                        MUX_USER_LIST_TIMEOUT,
                        MUX_USER_LIST_MAX_OUTPUT,
                        &mut details.ssh,
                    )
                    .await
            }));
            self.host_tmux.user.list_task = Some(cx.spawn(async move |weak, cx| {
                let result = join.await.ok();
                let _ = weak.update(cx, |entity, cx| {
                    entity.finish_mux_user_list(&connection_id, list_epoch, result, cx);
                });
            }));
            cx.notify();
        }
    }

    fn finish_mux_user_list(
        &mut self,
        connection_id: &str,
        list_epoch: u64,
        result: Option<Result<HostCommandOutput, HostCaptureFailure>>,
        cx: &mut Context<Self>,
    ) {
        if self.host_tmux.user.host.as_deref() != Some(connection_id)
            || self.host_tmux.user.list_epoch != list_epoch
        {
            if let Some(Ok(mut output)) = result {
                zeroize_host_snapshot_output(&mut output);
            }
            return;
        }
        self.host_tmux.user.list_task = None;
        match result {
            Some(Ok(mut output)) if !output.truncated && output.exit_code == Some(0) => {
                let parsed = parse_mux_user_directory(&output.stdout);
                zeroize_host_snapshot_output(&mut output);
                match parsed {
                    Some(directory) => {
                        self.host_tmux.user.login_user = Some(directory.login_user);
                        self.host_tmux.user.users = directory.users;
                        self.host_tmux.user.failed = false;
                    }
                    None => {
                        self.host_tmux.user.failed = true;
                    }
                }
            }
            other => {
                if let Some(Ok(mut output)) = other {
                    zeroize_host_snapshot_output(&mut output);
                }
                self.host_tmux.user.failed = true;
            }
        }
        cx.notify();
    }

    pub(crate) fn open_mux_sudo_dialog_inner(
        &mut self,
        target_user: &str,
        error: Option<MuxSudoFailure>,
        cx: &mut Context<Self>,
    ) {
        let Some(connection_id) = self.host_tmux.user.host.clone() else {
            return;
        };
        if validate_mux_sudo_user(target_user).is_err() {
            return;
        }
        // Pane-read and other modal dialogs must never sit above or keep input
        // ownership away from an opened sudo password prompt.
        self.dismiss_mux_read_dialog(cx);
        if self.ui.host_mux_sudo_dialog.as_ref().is_some_and(|dialog| {
            dialog.connection_id == connection_id && dialog.target_user == target_user
        }) {
            self.ui.focus_input(HostToolsTextInput::MuxSudoPassword);
            cx.emit(HostToolsEvent::FocusModalInput);
            cx.notify();
            return;
        }
        if let Some(mut old) = self.ui.host_mux_sudo_dialog.take() {
            old.password.zeroize();
        }
        let credentials = self
            .sudo_credentials
            .as_ref()
            .map(|bridge| bridge.saved_credentials(cx, &connection_id))
            .unwrap_or_default();
        self.host_tmux.user.menu_open = false;
        self.host_tmux.user.prompt_dismissed = false;
        self.ui.host_mux_sudo_dialog = Some(MuxSudoDialog {
            connection_id,
            target_user: target_user.to_owned(),
            password: Zeroizing::new(String::new()),
            error,
            submitting: false,
            #[cfg(not(target_family = "wasm"))]
            verify_task: None,
            selected_credential: None,
            credentials,
        });
        self.ui.focus_input(HostToolsTextInput::MuxSudoPassword);
        cx.emit(HostToolsEvent::FocusModalInput);
        cx.notify();
    }

    pub fn open_mux_sudo_dialog_from_view(
        &mut self,
        target_user: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_mux_sudo_dialog_inner(target_user, None, cx);
        if self.ui.host_mux_sudo_dialog.is_some() {
            window.dispatch_action(
                Box::new(HostToolsWindowRequest::new(
                    HostToolsWindowIntent::PrepareMuxInputDialog,
                )),
                cx,
            );
        }
    }

    pub fn dismiss_mux_sudo_dialog(&mut self, cx: &mut Context<Self>) {
        if let Some(mut dialog) = self.ui.host_mux_sudo_dialog.take() {
            dialog.password.zeroize();
            if self
                .ui
                .input_is_focused(HostToolsTextInput::MuxSudoPassword)
            {
                self.ui.clear_input_focus();
            }
            self.host_tmux.user.prompt_dismissed = true;
            self.host_tmux.user.epoch = self.host_tmux.user.epoch.wrapping_add(1);
            cx.notify();
        }
    }

    pub fn select_mux_sudo_credential(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        if let Some(dialog) = self.ui.host_mux_sudo_dialog.as_mut()
            && !dialog.submitting
        {
            if index.is_some_and(|i| i >= dialog.credentials.len()) {
                return;
            }
            dialog.selected_credential = index;
            dialog.error = None;
            dialog.password.zeroize();
            if index.is_none() {
                self.ui.focus_input(HostToolsTextInput::MuxSudoPassword);
            }
            cx.notify();
        }
    }

    pub fn submit_mux_sudo_password(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(dialog) = self.ui.host_mux_sudo_dialog.as_ref() else {
            return false;
        };
        if dialog.submitting {
            return true;
        }
        let target_user = dialog.target_user.clone();
        let connection_id = dialog.connection_id.clone();
        let password = if let Some(index) = dialog.selected_credential {
            let Some(choice) = dialog.credentials.get(index) else {
                return true;
            };
            let scope_id = choice.scope_id.clone();
            let credential_id = choice.credential_id.clone();
            match self.sudo_credentials.as_ref().and_then(|bridge| {
                // Choices captured when the dialog opened can go stale while it
                // stays open (credential disabled, host patterns or scope edited).
                // Re-check live eligibility before fetching the secret so a
                // now-ineligible credential never sends its password here.
                let still_eligible = bridge
                    .saved_credentials(cx, &connection_id)
                    .into_iter()
                    .any(|current| {
                        current.scope_id == scope_id && current.credential_id == credential_id
                    });
                if !still_eligible {
                    return None;
                }
                bridge.credential_password(cx, &scope_id, &credential_id)
            }) {
                Some(password) => password,
                None => {
                    if let Some(dialog) = self.ui.host_mux_sudo_dialog.as_mut() {
                        dialog.error = Some(MuxSudoFailure::PasswordRequired);
                    }
                    cx.notify();
                    return true;
                }
            }
        } else {
            if dialog.password.is_empty() {
                if let Some(dialog) = self.ui.host_mux_sudo_dialog.as_mut() {
                    dialog.error = Some(MuxSudoFailure::PasswordRequired);
                }
                cx.notify();
                return true;
            }
            let Some(dialog) = self.ui.host_mux_sudo_dialog.as_mut() else {
                return true;
            };
            std::mem::replace(&mut dialog.password, Zeroizing::new(String::new()))
        };

        #[cfg(target_family = "wasm")]
        {
            let _ = (target_user, connection_id, password, cx);
            return true;
        }
        #[cfg(not(target_family = "wasm"))]
        {
            if let Some(dialog) = self.ui.host_mux_sudo_dialog.as_mut() {
                dialog.submitting = true;
                dialog.error = None;
                dialog.password.zeroize();
            }
            self.ui.clear_input_focus();

            let command = match wrap_mux_sudo_command(
                &target_user,
                MUX_SUDO_ID_COMMAND,
                MuxSudoMode::PasswordStdin,
            ) {
                Ok(command) => command,
                Err(_) => {
                    if let Some(dialog) = self.ui.host_mux_sudo_dialog.as_mut() {
                        dialog.submitting = false;
                        dialog.error = Some(MuxSudoFailure::PasswordRequired);
                    }
                    cx.notify();
                    return true;
                }
            };
            let verify_transport = self
                .page_command_handle()
                .and_then(|h| h.transport_identity());
            let Some(inner) = self
                .host_command_target(&connection_id)
                .filter(|_| self.page_transport_matches(&connection_id))
            else {
                self.finish_mux_sudo_verify(
                    &connection_id,
                    &target_user,
                    self.host_tmux.user.epoch,
                    verify_transport,
                    Some((password, Err(MuxSudoFailure::PasswordRequired))),
                    cx,
                );
                return true;
            };
            let Some(runtime) = self.lifecycle_runtime.clone() else {
                self.finish_mux_sudo_verify(
                    &connection_id,
                    &target_user,
                    self.host_tmux.user.epoch,
                    verify_transport,
                    Some((password, Err(MuxSudoFailure::PasswordRequired))),
                    cx,
                );
                return true;
            };

            self.host_tmux.user.epoch = self.host_tmux.user.epoch.wrapping_add(1);
            let epoch = self.host_tmux.user.epoch;
            let Some(dialog) = self.ui.host_mux_sudo_dialog.as_mut() else {
                return true;
            };
            let join = AbortOnDropHandle::new(runtime.spawn(async move {
                let mut report = oxideterm_ssh::SshSnapshotDiagnostics::default();
                let captured = inner
                    .capture_input_observed(
                        &command,
                        mux_sudo_stdin_payload(&password),
                        MUX_SUDO_VERIFY_TIMEOUT,
                        MUX_SUDO_VERIFY_MAX_OUTPUT,
                        &mut report,
                    )
                    .await;
                let outcome = match captured {
                    Ok(mut out) => {
                        let outcome = std::str::from_utf8(&out.stderr)
                            .ok()
                            .map(|stderr| classify_mux_sudo_verify_output(out.exit_code, stderr))
                            .unwrap_or(Err(MuxSudoFailure::AuthFailed));
                        out.stdout.zeroize();
                        out.stderr.zeroize();
                        outcome
                    }
                    Err(_) => Err(MuxSudoFailure::PasswordRequired),
                };
                (password, outcome)
            }));
            dialog.verify_task = Some(cx.spawn(async move |weak, cx| {
                let result = join.await.ok();
                let _ = weak.update(cx, |entity, cx| {
                    entity.finish_mux_sudo_verify(
                        &connection_id,
                        &target_user,
                        epoch,
                        verify_transport,
                        result,
                        cx,
                    );
                });
            }));
            cx.notify();
            true
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn finish_mux_sudo_verify(
        &mut self,
        connection_id: &str,
        target_user: &str,
        epoch: u64,
        verify_transport: Option<oxideterm_ssh::SshTransportIdentity>,
        result: Option<(Zeroizing<String>, Result<bool, MuxSudoFailure>)>,
        cx: &mut Context<Self>,
    ) {
        let current_transport = self
            .page_command_handle()
            .and_then(|h| h.transport_identity());
        let current = self.host_tmux.user.epoch == epoch
            && self.host_tmux.user.host.as_deref() == Some(connection_id)
            && self.host_tmux.user.selected_user.as_deref() == Some(target_user)
            && current_transport == verify_transport;
        let Some(dialog) = self.ui.host_mux_sudo_dialog.as_mut() else {
            return;
        };
        if !current
            || !dialog.submitting
            || dialog.connection_id != connection_id
            || dialog.target_user != target_user
        {
            return;
        }
        dialog.verify_task = None;
        dialog.submitting = false;
        dialog.password.zeroize();
        let Some((password, outcome)) = result else {
            // Only the dialog that owned the failed worker can be retried.
            dialog.error = Some(MuxSudoFailure::PasswordRequired);
            self.ui.focus_input(HostToolsTextInput::MuxSudoPassword);
            cx.notify();
            return;
        };
        match outcome {
            Ok(password_challenged) => {
                if password_challenged {
                    self.host_tmux
                        .user
                        .sudo_passwords
                        .insert(target_user.to_owned(), password);
                    self.host_tmux.user.bump_password_generation(target_user);
                } else {
                    // Authorization needed no password (NOPASSWD or valid sudo
                    // timestamp); the typed value was never verified.
                    drop(password);
                }
                self.host_tmux.user.prompt_dismissed = false;
                self.host_tmux.user.sudo_error = None;
                self.ui.host_mux_sudo_dialog = None;
                if self
                    .ui
                    .input_is_focused(HostToolsTextInput::MuxSudoPassword)
                {
                    self.ui.clear_input_focus();
                }
                self.request_active_tool_snapshot(HostSnapshotFeedback::Silent, cx);
            }
            Err(kind) => {
                drop(password);
                self.host_tmux.user.sudo_passwords.remove(target_user);
                self.host_tmux.user.sudo_error = Some(kind);
                dialog.error = Some(kind);
                self.ui.focus_input(HostToolsTextInput::MuxSudoPassword);
            }
        }
        cx.notify();
    }

    fn mux_sudo_failure_is_current(&self, failure: &MuxSudoFailureEvent) -> bool {
        self.host_tmux.user.host.as_deref() == Some(failure.connection_id.as_str())
            && self
                .mux_selected_sudo_user(&failure.connection_id)
                .as_deref()
                == Some(failure.user.as_str())
    }

    pub(crate) fn consume_mux_sudo_delivery(
        &mut self,
        delivery: &mut HostToolsReliableDelivery,
        cx: &mut Context<Self>,
    ) -> bool {
        use HostToolsReliableDelivery::*;

        fn zeroize_result(result: &mut Result<HostCommandOutput, ()>) {
            if let Ok(output) = result {
                zeroize_host_snapshot_output(output);
            }
        }

        match delivery {
            TmuxSnapshot(d) => {
                let Some(failure) = d.sudo_failure.take() else {
                    return false;
                };
                let current = self.host_tmux.snapshot_running.as_ref() == Some(&d.request);
                if !current {
                    zeroize_result(&mut d.result);
                    return false;
                }
                self.host_tmux.snapshot_running = None;
                self.host_tmux.snapshot_in_flight = false;
                zeroize_result(&mut d.result);
                if self.mux_sudo_failure_is_current(&failure) {
                    self.handle_mux_sudo_failure(failure, cx);
                }
                cx.notify();
                true
            }
            MuxSnapshot(d) => {
                let Some(failure) = d.sudo_failure.take() else {
                    return false;
                };
                let current = self.host_tmux.mux.snapshot_running.as_ref() == Some(&d.request);
                if !current {
                    zeroize_result(&mut d.result);
                    return false;
                }
                self.host_tmux.mux.snapshot_running = None;
                self.host_tmux.mux.snapshot_task = None;
                self.host_tmux.mux.snapshot_pending = None;
                zeroize_result(&mut d.result);
                if self.mux_sudo_failure_is_current(&failure) {
                    self.handle_mux_sudo_failure(failure, cx);
                }
                cx.notify();
                true
            }
            MuxDetail(d) => {
                let Some(failure) = d.sudo_failure.take() else {
                    return false;
                };
                let current = self.host_tmux.mux.detail_running.as_ref() == Some(&d.request);
                if !current {
                    zeroize_result(&mut d.result);
                    return false;
                }
                self.host_tmux.mux.detail_running = None;
                self.host_tmux.mux.detail_task = None;
                self.host_tmux
                    .mux
                    .detail_failed
                    .insert(d.request.session.clone());
                zeroize_result(&mut d.result);
                if self.mux_sudo_failure_is_current(&failure) {
                    self.handle_mux_sudo_failure(failure, cx);
                }
                cx.notify();
                true
            }
            MuxRead(d) => {
                let Some(failure) = d.sudo_failure.take() else {
                    return false;
                };
                let current = self
                    .host_tmux
                    .mux
                    .read
                    .as_ref()
                    .is_some_and(|dialog| dialog.request == d.request);
                if !current {
                    zeroize_result(&mut d.result);
                    return false;
                }
                self.host_tmux.mux.read_task = None;
                if let Some(dialog) = self.host_tmux.mux.read.as_mut() {
                    dialog.loading = false;
                    dialog.failed = true;
                    dialog.output = None;
                }
                zeroize_result(&mut d.result);
                if self.mux_sudo_failure_is_current(&failure) {
                    self.handle_mux_sudo_failure(failure, cx);
                }
                cx.notify();
                true
            }
            TmuxAction(d) => {
                let Some(failure) = d.sudo_failure.take() else {
                    return false;
                };
                if self.host_tmux.action_running.as_ref() != Some(&d.request) {
                    return false;
                }
                self.host_tmux.action_running = None;
                if self.mux_sudo_failure_is_current(&failure) {
                    self.handle_mux_sudo_failure(failure, cx);
                }
                cx.notify();
                true
            }
            MuxAction(d) => {
                let Some(failure) = d.sudo_failure.take() else {
                    return false;
                };
                if self.host_tmux.mux.action_running.as_ref() != Some(&d.request) {
                    return false;
                }
                self.host_tmux.mux.action_running = None;
                if self.mux_sudo_failure_is_current(&failure) {
                    self.handle_mux_sudo_failure(failure, cx);
                }
                cx.notify();
                true
            }
            _ => false,
        }
    }

    fn handle_mux_sudo_failure(&mut self, failure: MuxSudoFailureEvent, cx: &mut Context<Self>) {
        match failure.kind {
            MuxSudoFailure::PasswordRequired | MuxSudoFailure::AuthFailed => {
                if self.host_tmux.user.password_generation(&failure.user)
                    != failure.credential_generation
                {
                    // An older capture ran with a superseded password. Its
                    // failure must neither evict the newer verified password
                    // nor re-open a prompt the user already answered. The
                    // refresh after verification may have been skipped because
                    // this old capture still held the slot (or dropped on the
                    // provider path); the caller has now freed that slot, so
                    // retry with the current password.
                    self.request_snapshot(HostSnapshotFeedback::Silent, true, cx);
                    cx.notify();
                    return;
                }
                self.host_tmux.user.sudo_passwords.remove(&failure.user);
                let dialog_open = self
                    .ui
                    .host_mux_sudo_dialog
                    .as_ref()
                    .is_some_and(|dialog| dialog.target_user == failure.user);
                if dialog_open {
                    if let Some(dialog) = self.ui.host_mux_sudo_dialog.as_mut()
                        && !dialog.submitting
                    {
                        dialog.error = Some(failure.kind);
                        dialog.password.zeroize();
                        self.ui.focus_input(HostToolsTextInput::MuxSudoPassword);
                    }
                } else if !self.host_tmux.user.prompt_dismissed {
                    self.host_tmux.user.sudo_error = None;
                    let initial_error = match failure.kind {
                        MuxSudoFailure::AuthFailed => Some(failure.kind),
                        _ => None,
                    };
                    self.open_mux_sudo_dialog_inner(&failure.user, initial_error, cx);
                    return;
                }
            }
            MuxSudoFailure::RequireTty
            | MuxSudoFailure::NotPermitted
            | MuxSudoFailure::SudoUnavailable => {
                self.host_tmux.user.sudo_error = Some(failure.kind);
                if let Some(dialog) = self.ui.host_mux_sudo_dialog.as_mut()
                    && dialog.target_user == failure.user
                {
                    dialog.error = Some(failure.kind);
                    dialog.submitting = false;
                    #[cfg(not(target_family = "wasm"))]
                    {
                        dialog.verify_task = None;
                    }
                }
            }
        }
        cx.notify();
    }
}
