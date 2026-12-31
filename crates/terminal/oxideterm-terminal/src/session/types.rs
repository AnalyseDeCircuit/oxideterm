#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalSessionKind {
    LocalPty,
    SshPty,
    Telnet,
    Mosh,
    Et,
    SftpConsole,
    Serial,
    Ble,
    ContainerExec,
}

impl TerminalSessionKind {
    pub const fn supports_observed_input(self) -> bool {
        matches!(self, Self::LocalPty | Self::SshPty | Self::Telnet)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ObservedInputOutcome {
    Rejected,
    PartiallyDelivered,
    Accepted,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SshShellReadiness {
    #[default]
    Opening,
    Ready,
    Closed,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MoshConnectionStatus {
    #[default]
    Connecting,
    Connected,
    Interrupted,
}

/// Link state of a BLE GATT terminal.
///
/// `Disconnected` is terminal: the worker released the notify subscription and
/// the physical link, so the session cannot recover without a new open.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum BleConnectionStatus {
    #[default]
    Connecting,
    Connected,
    Disconnected,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Telnet protocol controls that are framed as IAC commands, not terminal data.
pub enum TelnetControlCommand {
    NoOperation,
    Break,
    InterruptProcess,
    AbortOutput,
    AreYouThere,
    EraseCharacter,
    EraseLine,
    GoAhead,
}

pub type TerminalOutputProcessor = Arc<dyn Fn(&[u8]) -> Vec<u8> + Send + Sync>;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SerialControlState {
    pub data_terminal_ready: bool,
    pub request_to_send: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SerialControlLine {
    DataTerminalReady,
    RequestToSend,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize, Default)]
pub enum SerialLineEnding {
    Lf,
    CrLf,
    Cr,
    #[default]
    None,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize, Default)]
pub enum SerialDisplayMode {
    #[default]
    Text,
    Hex,
    Mixed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize, Default)]
pub enum SerialSendMode {
    #[default]
    Text,
    Hex,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SerialRuntimeOptions {
    pub line_ending: SerialLineEnding,
    pub output_line_ending: SerialLineEnding,
    pub display_mode: SerialDisplayMode,
    pub send_mode: SerialSendMode,
    pub local_echo: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TelnetLineEndings {
    pub input: SerialLineEnding,
    pub output: SerialLineEnding,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TerminalResize {
    // Preserve fractional device-pixel pitch until the entire pane has been measured.
    pitch: Option<[u32;2]>,
    pub cols: usize,
    pub rows: usize,
    pub cell_width: u16,
    pub cell_height: u16,
}

impl TerminalResize {
    pub fn measured(cols:usize,rows:usize,width:f32,height:f32)->Self{
        let mut resize=Self::new(cols,rows,width.ceil().max(1.) as u16,height.ceil().max(1.) as u16);
        resize.pitch=Some([width.to_bits(),height.to_bits()]);
        resize
    }

    pub fn area(&self)->Option<(u32,u32)>{self.area_for(self.cols,self.rows)}

    pub(crate) fn area_for(&self,cols:usize,rows:usize)->Option<(u32,u32)>{
        let [width,height]=self.pitch?;
        Some(((f32::from_bits(width)*cols as f32).ceil() as u32,(f32::from_bits(height)*rows as f32).ceil() as u32))
    }

    pub fn new(cols: usize, rows: usize, cell_width: u16, cell_height: u16) -> Self {
        Self {
            pitch:None,
            cols: cols.max(2),
            rows: rows.max(2),
            cell_width,
            cell_height,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalSessionStatus {
    pub kind: TerminalSessionKind,
    pub title: Option<String>,
    pub lifecycle: TerminalLifecycle,
    pub process_info: TerminalProcessInfo,
}

pub trait TerminalSessionBackend: Send {
    fn kind(&self) -> TerminalSessionKind;
    fn local_pty(&self) -> Option<&LocalPtySession> {
        None
    }
    /// Launch identity of a container-exec session, used by the workspace to
    /// focus an existing session instead of stacking duplicates. Other
    /// backends have no container identity.
    fn container_connection(&self) -> Option<&oxideterm_docker::ContainerConnectionConfig> {
        None
    }
    fn title(&self) -> Option<String>;
    fn lifecycle(&self) -> TerminalLifecycle;
    fn console_connected(&self) -> bool {
        false
    }
    fn is_interactive(&self) -> bool {
        self.lifecycle().is_running()
    }
    /// An SSH worker can already accept PTY sizing while its shell channel is pending.
    fn ssh_shell_started(&self) -> bool {
        false
    }
    fn ssh_shell_readiness(&self) -> Option<tokio::sync::watch::Receiver<SshShellReadiness>> {
        None
    }
    fn process_info(&self) -> TerminalProcessInfo;
    fn launch_shell(&self) -> Option<crate::ShellInfo> {
        None
    }
    fn take_local_history_file(&mut self) -> Option<crate::LocalShellHistoryFile> {
        None
    }
    fn process_info_probe(&self) -> Option<TerminalProcessProbe> {
        None
    }
    fn cwd_integration_launch_state(&self) -> TerminalCwdIntegrationLaunchState {
        TerminalCwdIntegrationLaunchState::NotRequested
    }
    fn apply_process_info(&mut self, _info: TerminalProcessInfo) -> bool {
        false
    }
    fn refresh_process_info(&mut self);
    fn buffer_line_count(&self) -> usize {
        self.snapshot().lines.len()
    }
    fn read_pending(&mut self) -> bool;
    fn read_pending_with_budget(&mut self, budget: TerminalDrainBudget) -> TerminalDrainReport;
    fn pending_output_flush_delay(&self) -> Option<Duration> {
        None
    }
    fn activity_receiver(&self) -> TerminalActivityReceiver;
    /// Only independently draining backends can defer redraws without stalling I/O.
    fn set_background_output(&self, _background: bool) {}
    fn has_pending_display_change(&self) -> bool {
        true
    }
    fn take_events(&mut self) -> Vec<TerminalEvent>;
    fn take_frame_events(&mut self, _budget: TerminalDrainBudget) -> (Vec<TerminalEvent>, bool) {
        (self.take_events(), false)
    }
    fn shell_channel_owned(&self) -> bool {
        false
    }
    fn acquire_shell_channel(&mut self) -> Result<crate::ShellChannelAcquisition> {
        bail!("This terminal does not support Shell IDE")
    }
    /// Includes asynchronously accepted input and semantic prompt changes at the transport.
    fn automatic_input_count(&self) -> u64 {
        0
    }
    fn write_input(&mut self, bytes: &[u8]) -> Result<()>;
    fn reconnect_ssh(&mut self, _config: SshSessionConfig) -> Result<()> {
        bail!("Only SSH terminals support this reconnect operation")
    }
    fn reply_to_tmux(
        &mut self,
        _origin: crate::TmuxReplyTarget,
        _bytes: zeroize::Zeroizing<Vec<u8>>,
    ) -> Result<()> {
        anyhow::bail!("The tmux session has ended")
    }

    fn write_protocol_bytes(&mut self, bytes: &[u8]) -> Result<()>;
    fn write_function_key(
        &mut self,
        number: u8,
        shift: bool,
        alt: bool,
        approved: std::sync::Arc<zeroize::Zeroizing<Vec<u8>>>,
    ) -> Result<()> {
        anyhow::ensure!(
            !self.mode().intersects(
                TermMode::KITTY_KEYBOARD_PROTOCOL | TermMode::WIN32_INPUT | TermMode::VT52
            ) && self
                .function_key(number, shift, alt)
                .is_some_and(|current| std::sync::Arc::ptr_eq(&approved, &current)),
            "Terminal key definition expired"
        );
        self.write_protocol_bytes(&approved)
    }
    /// Automatic replies are not keyboard input and must not take over a login dialogue.
    fn queue_device_reply(&mut self, bytes:&[u8], cancel:tokio_util::sync::CancellationToken)
        -> Result<tokio::sync::oneshot::Receiver<bool>> {
        anyhow::ensure!(!cancel.is_cancelled(), "Terminal reply cancelled");
        let (done,rx)=tokio::sync::oneshot::channel();
        self.write_protocol_bytes(bytes)?;
        let _=done.send(true);
        Ok(rx)
    }
    fn write_observed_input(
        &mut self,
        _input: &[u8],
        _text: bool,
        _observed: (u64, u64, u64),
        _input_version: Arc<std::sync::atomic::AtomicU64>,
        _cancelled: tokio_util::sync::CancellationToken,
    ) -> Result<tokio::sync::oneshot::Receiver<ObservedInputOutcome>> {
        bail!("This terminal has no guarded input writer")
    }
    /// Displays bytes on the pane screen only: the payload never reaches the
    /// device, the recorder, or session logs. Raw-stream backends render it
    /// through the same pipeline as device output with recording disabled;
    /// other backends leave this as a no-op.
    fn feed_local_display(&mut self, _bytes: &[u8]) {}
    fn write_text(&mut self, text: &str) -> Result<()>;
    fn paste_text(&mut self, text: &str) -> Result<()>;
    fn paste_line(&mut self, text: &str) -> Result<()> {
        let Some(body) = text
            .strip_suffix("\r\n")
            .or_else(|| text.strip_suffix(['\r', '\n']))
        else {
            return self.paste_text(text);
        };
        // Enter is a user key outside any paste boundaries. The backend applies
        // the same line-ending policy as a manually submitted line.
        if !body.is_empty() {
            self.paste_text(body)?;
        }
        self.write_input(b"\r")
    }
    fn set_encoding(&mut self, encoding: TerminalEncoding);
    /// Replaces the colors used for ANSI/default cells and color-query replies.
    fn set_palette(&mut self, palette: TerminalPalette);
    fn set_graphics_limits(&mut self, limits: crate::GraphicsLimits);
    /// Updates how Unicode grapheme clustering interacts with DEC Mode 2027.
    fn function_key(
        &self,
        _n: u8,
        _shift: bool,
        _alt: bool,
    ) -> Option<std::sync::Arc<zeroize::Zeroizing<Vec<u8>>>> {
        None
    }

    fn set_legacy_keys(&mut self, _keys: oxideterm_terminal_engine::attributes::LegacyKeys) {}
    fn set_emulation_mode(&mut self, _mode: crate::TerminalEmulationMode) {}
    fn set_unicode_width_policy(&mut self, policy: crate::UnicodeWidthPolicy);
    fn set_output_processor(&mut self, _processor: Option<TerminalOutputProcessor>) {}
    fn set_output_events_enabled(&mut self, enabled: bool) {
        self.set_output_capture(enabled.into());
    }
    fn set_manual_recording(
        &mut self,
        feed: Option<oxideterm_terminal_recording::RecordingFeed>,
    ) -> Result<()> {
        if feed.is_some() {
            anyhow::bail!("Terminal does not support recording");
        }
        Ok(())
    }
    fn set_output_capture(&mut self, _capture: crate::OutputCapture) {}
    fn set_trigger_rules(
        &mut self,
        _rules: Option<Arc<oxideterm_terminal_triggers::CompiledTriggerSet>>,
    ) {
    }
    fn serial_runtime_options(&self) -> Option<SerialRuntimeOptions> {
        None
    }
    fn set_serial_runtime_options(&mut self, _options: SerialRuntimeOptions) -> Result<()> {
        bail!("Serial runtime options are only supported by serial sessions")
    }
    fn serial_control_state(&self) -> Option<SerialControlState> {
        None
    }
    fn set_serial_control_line(&mut self, _line: SerialControlLine, _asserted: bool) -> Result<()> {
        bail!("Serial control lines are only supported by serial sessions")
    }
    fn send_serial_break(&mut self) -> Result<()> {
        bail!("Serial break is only supported by serial sessions")
    }
    fn send_telnet_control(&mut self, _command: TelnetControlCommand) -> Result<()> {
        bail!("Telnet controls are only supported by Telnet sessions")
    }
    fn telnet_line_endings(&self) -> Option<TelnetLineEndings> {
        None
    }
    fn set_telnet_line_endings(&mut self, _options: TelnetLineEndings) -> Result<()> {
        bail!("Telnet line endings are only supported by Telnet sessions")
    }
    fn network_resumed(&mut self) {}
    fn mosh_connection_status(&self) -> Option<MoshConnectionStatus> {
        None
    }
    fn et_status(&self) -> Option<EtTerminalStatus> {
        None
    }
    fn ble_connection_status(&self) -> Option<BleConnectionStatus> {
        None
    }
    /// ATT MTU negotiated with the BLE peripheral; `None` for non-BLE sessions or before negotiation.
    fn ble_negotiated_mtu(&self) -> Option<u16> {
        None
    }
    /// GATT data-plane command surface for plugin host calls; `None` for
    /// non-BLE sessions.
    fn ble_gatt_handle(&self) -> Option<BleGattHandle> {
        None
    }
    fn set_trzsz_policy(&mut self, _policy: Option<TrzszTransferPolicy>) {}
    fn take_trzsz_transfer(&mut self) -> Option<TrzszTransfer> {
        None
    }
    fn feed_recording_output(&mut self, _bytes: &[u8]) {}
    fn finish_recording_output(&mut self) -> bool {
        false
    }
    fn reset_recording_playback(&mut self, _cols: usize, _rows: usize) {}
    fn swap_playback_checkpoint(&mut self, _cols: usize, _rows: usize, _restore: bool) {}
    fn feed_trzsz_terminal_output(&mut self, _bytes: &[u8]) {}
    fn interrupt_trzsz_transfer(&mut self) {}
    fn finish_trzsz_transfer(&mut self) {}
    fn begin_modem_transfer(
        &mut self,
        request: TerminalModemTransferRequest,
    ) -> Result<Option<ModemTransfer>> {
        self.start_modem_transfer(request)
            .map(Some)
            .ok_or_else(|| anyhow::anyhow!("Unable to start terminal transfer"))
    }

    fn start_modem_transfer(
        &mut self,
        _request: TerminalModemTransferRequest,
    ) -> Option<ModemTransfer> {
        None
    }
    fn interrupt_modem_transfer(&mut self) {}
    fn finish_modem_transfer(&mut self) {}
    fn mode(&self) -> TermMode;
    /// Scheduling only. Input encoding and authorization read the live terminal.
    fn maintenance_mode(&self) -> TermMode { self.mode() }
    fn begin_tmux_pane_selection(&mut self, col: usize, row: usize) -> Result<Option<bool>> {
        self.select_tmux_pane_at(col, row).map(Some)
    }
    fn select_tmux_pane_at(&mut self, _col: usize, _row: usize) -> Result<bool> {
        Ok(false)
    }
    fn tmux_local_point(&self, col: usize, row: usize) -> (usize, usize) {
        (col, row)
    }
    fn tmux_state(&self) -> Option<std::sync::Arc<crate::TmuxUiState>> {
        None
    }
    fn tmux_action(
        &mut self,
        _action: crate::TmuxAction,
        audit: oxideterm_audit::AuditOperation,
    ) -> Result<bool> {
        audit.finish(
            oxideterm_audit::AuditOutcome::Unchanged,
            oxideterm_audit::AuditEvidence::Dispatch,
            None,
            None,
        );
        Ok(false)
    }
    fn tmux_separator_at(&self, _col: usize, _row: usize) -> Option<crate::TmuxSeparator> {
        None
    }
    fn resize_tmux_separator(
        &mut self,
        _separator: crate::TmuxSeparator,
        _delta: i32,
    ) -> Result<bool> {
        Ok(false)
    }
    fn set_focused(&mut self, focused: bool) -> Result<()>;
    fn resize_with_cell_size(&mut self, resize: TerminalResize) -> Result<()>;
    fn request_resize(&mut self, resize: TerminalResize) -> Result<()> {
        self.resize_with_cell_size(resize)
    }
    fn scroll_lines(&mut self, delta: i32);
    fn scroll_lines_snapshot_incremental(
        &mut self,
        delta: i32,
        previous: &TerminalSnapshot,
    ) -> TerminalSnapshot {
        self.scroll_lines(delta);
        self.snapshot_incremental(previous)
    }
    fn page_up(&mut self);
    fn page_down(&mut self);
    fn scroll_to_top(&mut self);
    fn scroll_to_bottom(&mut self);
    fn scroll_to_display_offset(&mut self, offset: usize);
    /// One bounded turn against the display grid. A busy producer can defer
    /// the whole read without exposing a partially assembled viewport.
    fn try_fold_access(&self, _access: FoldAccess<'_>) -> Option<()> {
        None
    }
    fn retained_grid_bounds(&self) -> TerminalRetainedBounds;
    fn extract_grid_text(&self, request: GridTextExtractRequest) -> GridTextExtractResult;
    fn search_matches(&self, query: &str) -> Vec<TerminalSearchMatch>;
    fn search_source(&self) -> Option<crate::TerminalSearchSource> {
        None
    }
    /// Best-effort non-blocking estimate of grid, graphics, and tmux pane memory,
    /// deduplicating source image pixel buffers into `seen_image_buffers`.
    fn try_memory_bytes_into(
        &self,
        _seen_image_buffers: &mut std::collections::HashSet<usize>,
    ) -> Option<usize> {
        self.search_source()?.try_memory_bytes()
    }
    fn set_selection(&self, selection: Option<crate::TerminalSelectionRange>);
    fn selection(&self) -> Option<crate::TerminalSelectionRange>;
    fn clear_buffer(&mut self);
    /// Return the shell whose parser will acknowledge this clear (0 is the outer shell).
    fn clear_buffer_for_shell(&mut self) -> Option<u64> {
        self.clear_buffer();
        Some(0)
    }
    fn history_capture(
        &self,
        _alternate: bool,
        _screen: bool,
        _previous: Option<&crate::TerminalHistoryStamp>,
        _byte_limit: usize,
        _cancelled: &dyn Fn() -> bool,
    ) -> Result<crate::TerminalHistoryCapture, crate::TerminalHistoryError> {
        Err(crate::TerminalHistoryError::Unsupported)
    }
    fn buffer_text(&self) -> String {
        String::new()
    }
    fn command_output_text(&self, _mark: &TerminalCommandMark) -> String {
        String::new()
    }
    /// A successful attachment establishes the pane's first render baseline.
    fn try_initial_snapshot(&self) -> Option<TerminalSnapshot> {
        Some(self.snapshot_consuming_damage())
    }
    fn snapshot(&self) -> TerminalSnapshot;
    /// Takes a full snapshot and resets grid damage while still holding the
    /// term lock, so the returned snapshot becomes an exact baseline: any
    /// output arriving afterwards accumulates fresh damage. Callers must
    /// install the result immediately (e.g. stamp it into the pane); a lock
    /// gap between reading and resetting would race with async output.
    fn snapshot_consuming_damage(&self) -> TerminalSnapshot {
        self.snapshot()
    }
    fn snapshot_incremental(&self, previous: &TerminalSnapshot) -> TerminalSnapshot {
        let _ = previous;
        self.snapshot()
    }
    /// Background parsers may defer a render without consuming pending grid damage.
    /// Disable deferral after a bounded interval to request a fair turn under continuous output.
    fn try_render_snapshot(
        &self,
        previous: &TerminalSnapshot,
        allow_defer: bool,
    ) -> Option<(
        TerminalSnapshot,
        Option<crate::TerminalSelectionRange>,
        TermMode,
    )> {
        self.try_render_from(oxideterm_terminal_emulator::convert::SnapshotSource::Shared(previous), allow_defer)
    }

    fn try_render_from(
        &self,
        source: oxideterm_terminal_emulator::convert::SnapshotSource<'_>,
        allow_defer: bool,
    ) -> Option<(
        TerminalSnapshot,
        Option<crate::TerminalSelectionRange>,
        TermMode,
    )> {
        let _ = allow_defer;
        Some((
            self.snapshot_incremental(source.previous()),
            self.selection(),
            self.mode(),
        ))
    }
    fn capture_logical_viewport(
        &self,
        _request: crate::LogicalViewportRequest,
    ) -> Option<crate::LogicalViewport> {
        None
    }

    fn snapshot_with_display_offset(
        &self,
        display_offset: usize,
        rows: usize,
        previous: Option<&TerminalSnapshot>,
    ) -> TerminalSnapshot {
        let _ = (display_offset, rows, previous);
        self.snapshot()
    }
    fn terminate_active_task(&mut self) -> Result<()>;
    fn kill_active_task(&mut self) -> Result<()>;
    fn forget_resume(&mut self)->Option<crate::resume::Update>{None}
    fn shutdown(&mut self);
    fn audit_context(&self) -> Option<oxideterm_audit::AuditContext> {
        None
    }
    fn ssh_connection_handle(&self) -> Option<SshConnectionHandle> {
        None
    }

    fn status(&self) -> TerminalSessionStatus {
        TerminalSessionStatus {
            kind: self.kind(),
            title: self.title(),
            lifecycle: self.lifecycle(),
            process_info: self.process_info(),
        }
    }
}
