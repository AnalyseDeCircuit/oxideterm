use std::path::PathBuf;

const DROP_UPLOAD_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DropUploadProtocol {
    Zmodem,
    Trzsz,
}

impl DropUploadProtocol {
    fn from_setting(setting: oxideterm_settings::TerminalDropFallback) -> Option<Self> {
        match setting {
            oxideterm_settings::TerminalDropFallback::Off => None,
            oxideterm_settings::TerminalDropFallback::Zmodem => Some(Self::Zmodem),
            oxideterm_settings::TerminalDropFallback::Trzsz => Some(Self::Trzsz),
        }
    }

    pub(crate) fn command_label(self) -> &'static str {
        match self {
            Self::Zmodem => "rz",
            Self::Trzsz => "trz",
        }
    }

    pub(crate) fn command_bytes(self) -> &'static [u8] {
        match self {
            Self::Zmodem => b"rz\r",
            Self::Trzsz => b"trz\r",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DropFallbackPrompt {
    pub protocol: DropUploadProtocol,
    pub path: PathBuf,
    pub file_name: String,
    pub generation: u64,
    pub reconnect_generation: u64,
}

#[derive(Clone, Debug)]
pub(crate) struct PendingDropUpload {
    pub protocol: DropUploadProtocol,
    pub path: PathBuf,
    pub deadline: Instant,
    pub generation: u64,
    pub reconnect_generation: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DropFallbackReject {
    DirectoryUnsupported,
    SingleFileOnly,
    InvalidFile,
    TrzszDisabled,
    TerminalBusy,
}

impl TerminalPane {
    /// Entry point invoked by the workspace when an SSH terminal drop cannot resolve a
    /// working directory for SFTP and the user opted into an in-band drop fallback.
    pub fn request_in_band_drop_upload(
        &mut self,
        fallback: oxideterm_settings::TerminalDropFallback,
        paths: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let Some(protocol) = DropUploadProtocol::from_setting(fallback) else {
            return;
        };
        let (path, file_name) = match validate_drop_fallback_paths(&paths) {
            Ok(validated) => validated,
            Err(reason) => {
                self.emit_drop_fallback_reject_notice(protocol, reason, cx);
                return;
            }
        };
        if let Err(reason) = self.validate_drop_fallback_ready(protocol) {
            self.emit_drop_fallback_reject_notice(protocol, reason, cx);
            return;
        }
        self.drop_upload_generation = self.drop_upload_generation.wrapping_add(1);
        self.drop_fallback_prompt = Some(DropFallbackPrompt {
            protocol,
            path,
            file_name,
            generation: self.drop_upload_generation,
            reconnect_generation: self.ssh_reconnect_generation,
        });
        cx.notify();
    }

    pub(crate) fn resolve_drop_fallback_prompt(
        &mut self,
        prompt: &DropFallbackPrompt,
        confirm: bool,
        cx: &mut Context<Self>,
    ) {
        if self.drop_fallback_prompt.as_ref() != Some(prompt) {
            return;
        }
        self.drop_fallback_prompt = None;
        if !confirm {
            cx.notify();
            return;
        }
        if prompt.reconnect_generation != self.ssh_reconnect_generation {
            cx.notify();
            return;
        }
        if let Err(reason) = self.validate_drop_fallback_ready(prompt.protocol) {
            self.emit_drop_fallback_reject_notice(prompt.protocol, reason, cx);
            cx.notify();
            return;
        }
        // Re-verify the local file immediately before submitting the command so a
        // deleted or replaced path cannot arm a broken transfer.
        if !is_regular_file(&prompt.path) {
            self.emit_drop_fallback_reject_notice(
                prompt.protocol,
                DropFallbackReject::InvalidFile,
                cx,
            );
            cx.notify();
            return;
        }
        let generation = self.drop_upload_generation.wrapping_add(1);
        self.drop_upload_generation = generation;
        let deadline = Instant::now() + DROP_UPLOAD_HANDSHAKE_TIMEOUT;
        self.pending_drop_upload = Some(PendingDropUpload {
            protocol: prompt.protocol,
            path: prompt.path.clone(),
            deadline,
            generation,
            reconnect_generation: self.ssh_reconnect_generation,
        });
        // Write the fixed receiver command directly to this pane's PTY without
        // broadcasting to sibling panes or recording a synthetic shell command.
        if self
            .send_terminal_bytes(prompt.protocol.command_bytes(), true, None, cx)
            .is_none()
        {
            self.pending_drop_upload = None;
            let message = self
                .preferences
                .drop_fallback_labels
                .write_failed
                .replace("{{command}}", prompt.protocol.command_label());
            self.emit_trzsz_notice(message, None, TerminalNoticeVariant::Error);
            cx.notify();
            return;
        }
        let protocol = prompt.protocol;
        self.drop_upload_timeout_task = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(DROP_UPLOAD_HANDSHAKE_TIMEOUT)
                .await;
            let _ = weak.update(cx, |this, cx| {
                let expired = this
                    .pending_drop_upload
                    .as_ref()
                    .is_some_and(|pending| pending.generation == generation);
                if !expired {
                    return;
                }
                this.pending_drop_upload = None;
                this.drop_upload_timeout_task = None;
                let message = this
                    .preferences
                    .drop_fallback_labels
                    .handshake_timeout
                    .replace("{{command}}", protocol.command_label());
                this.emit_trzsz_notice(message, None, TerminalNoticeVariant::Warning);
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(crate) fn invalidate_drop_fallback_state(&mut self) -> bool {
        let had_state = self.drop_fallback_prompt.is_some() || self.pending_drop_upload.is_some();
        if had_state {
            self.drop_upload_generation = self.drop_upload_generation.wrapping_add(1);
            self.drop_fallback_prompt = None;
            self.pending_drop_upload = None;
            self.drop_upload_timeout_task = None;
        }
        had_state
    }

    fn consume_pending_drop_upload_for_modem(
        &mut self,
        request: &TerminalModemTransferRequest,
        source: oxideterm_audit::AuditSource,
    ) -> Option<PathBuf> {
        let pending = self.pending_drop_upload.take()?;
        self.drop_upload_timeout_task = None;
        let matches = source == oxideterm_audit::AuditSource::System
            && pending.protocol == DropUploadProtocol::Zmodem
            && request.protocol == DetectedModemProtocol::Zmodem
            && request.direction == ModemTransferDirection::Upload
            && pending.reconnect_generation == self.ssh_reconnect_generation
            && Instant::now() <= pending.deadline
            && is_regular_file(&pending.path);
        matches.then_some(pending.path)
    }

    fn consume_pending_drop_upload_for_trzsz(
        &mut self,
        request: &TrzszPromptRequest,
    ) -> Option<String> {
        let pending = self.pending_drop_upload.take()?;
        self.drop_upload_timeout_task = None;
        let matches = pending.protocol == DropUploadProtocol::Trzsz
            && request.direction == TrzszTransferDirection::Upload
            && request.selection == TrzszTransferSelection::File
            && pending.reconnect_generation == self.ssh_reconnect_generation
            && Instant::now() <= pending.deadline
            && is_regular_file(&pending.path);
        if !matches {
            return None;
        }
        // Avoid lossy UTF-8 conversion silently selecting a different file path.
        pending.path.to_str().map(str::to_owned)
    }

    fn validate_drop_fallback_ready(
        &self,
        protocol: DropUploadProtocol,
    ) -> Result<(), DropFallbackReject> {
        if self.session_kind != TerminalSessionKind::SshPty
            || self.terminal_exited
            || self.ssh_reconnect_state != SshReconnectState::Idle
        {
            return Err(DropFallbackReject::TerminalBusy);
        }
        if protocol == DropUploadProtocol::Trzsz && self.preferences.trzsz_policy.is_none() {
            return Err(DropFallbackReject::TrzszDisabled);
        }
        let mode = self.terminal.lock().mode();
        if mode.contains(TermMode::ALT_SCREEN) || mode.intersects(TermMode::MOUSE_MODE) {
            return Err(DropFallbackReject::TerminalBusy);
        }
        if self.privilege_prompt_snapshot().is_some()
            || self.privilege_prompt_inline_hint.is_some()
            || !self.input_tracker.value.trim().is_empty()
            || self.marked_text.is_some()
            || self.paste_editor.is_some()
            || self.line_paste_task.is_some()
            || self.tmux_prompt.is_some()
            || self.kitty_file_transmission_prompt.is_some()
            || self.modem_prompt_active
            || self.trzsz_prompt_active
            || self.pending_drop_upload.is_some()
            || self.drop_fallback_prompt.is_some()
        {
            return Err(DropFallbackReject::TerminalBusy);
        }
        Ok(())
    }

    fn emit_drop_fallback_reject_notice(
        &mut self,
        protocol: DropUploadProtocol,
        reason: DropFallbackReject,
        cx: &mut Context<Self>,
    ) {
        let labels = &self.preferences.drop_fallback_labels;
        let message = match reason {
            DropFallbackReject::DirectoryUnsupported => labels.directory_unsupported.clone(),
            DropFallbackReject::SingleFileOnly => labels.single_file_only.clone(),
            DropFallbackReject::InvalidFile => self.preferences.modem_labels.file_error.clone(),
            DropFallbackReject::TrzszDisabled => labels.trzsz_disabled.clone(),
            DropFallbackReject::TerminalBusy => labels
                .terminal_busy
                .replace("{{command}}", protocol.command_label()),
        };
        self.emit_trzsz_notice(message, None, TerminalNoticeVariant::Warning);
        cx.notify();
    }
}

fn validate_drop_fallback_paths(
    paths: &[PathBuf],
) -> Result<(PathBuf, String), DropFallbackReject> {
    if paths.iter().any(|path| path.is_dir()) {
        return Err(DropFallbackReject::DirectoryUnsupported);
    }
    if paths.len() != 1 {
        return Err(DropFallbackReject::SingleFileOnly);
    }
    let path = &paths[0];
    if !is_regular_file(path) {
        return Err(DropFallbackReject::InvalidFile);
    }
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .ok_or(DropFallbackReject::InvalidFile)?;
    Ok((path.clone(), file_name))
}

fn is_regular_file(path: &std::path::Path) -> bool {
    std::fs::metadata(path).is_ok_and(|metadata| metadata.is_file())
}
