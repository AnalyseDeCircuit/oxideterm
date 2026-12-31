pub struct TerminalSession {
    input_version: Arc<std::sync::atomic::AtomicU64>,
    backend_generation: u64,
    backend_lifetime: tokio_util::sync::CancellationToken,
    audit: Option<oxideterm_audit::AuditContext>,
    backend: Box<dyn TerminalSessionBackend>,
    // The session owns the capability so resource access follows the backend
    // lifetime instead of any transient graphics request or UI prompt.
    kitty_file_transmission: Option<KittyFileTransmissionControl>,
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        self.backend_lifetime.cancel();
        if let Some(control) = &self.kitty_file_transmission {
            control.close_session();
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TelnetSessionConfig {
    pub host: String,
    pub port: u16,
    /// Local gate that must succeed before the Telnet dial starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_connect_command: Option<String>,
    #[serde(default)]
    pub line_endings: TelnetLineEndings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub term_type: Option<String>,
}

/// One-shot URI credentials consumed by the Telnet worker and never persisted.
pub struct TelnetLoginCredentials {
    pub username: zeroize::Zeroizing<String>,
    pub password: Option<zeroize::Zeroizing<String>>,
}

impl std::fmt::Debug for TelnetLoginCredentials {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TelnetLoginCredentials")
            .field("username", &"[redacted userinfo]")
            .field(
                "password",
                &self.password.as_ref().map(|_| "[redacted secret]"),
            )
            .finish()
    }
}

pub struct MoshTerminalConfig {
    pub executable: std::path::PathBuf,
    pub plugin_sessions: Arc<oxideterm_mosh::MoshPluginSessions>,
    pub title: String,
    pub bootstrap: oxideterm_mosh::MoshBootstrapConfig,
    pub bootstrap_context: oxideterm_mosh::MoshBootstrapContext,
    pub prediction: MoshPredictionDisplay,
    /// The workspace runtime outlives panes so shutdown can finish asynchronously.
    pub task_runtime: Arc<tokio::runtime::Runtime>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MoshPredictionDisplay {
    #[default]
    Adaptive,
    Always,
    Never,
}

impl TelnetSessionConfig {
    pub fn endpoint_label(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

impl TerminalSession {
    pub fn reconnect_ssh(&mut self, config: SshSessionConfig) -> Result<()> {
        self.backend.reconnect_ssh(config)?;
        self.backend_lifetime.cancel();
        self.backend_lifetime = Default::default();
        self.backend_generation = self.backend_generation.wrapping_add(1);
        Ok(())
    }

    /// Reconnect replaces the transport without replacing this session or its pane.
    pub fn backend_lifetime(&self) -> tokio_util::sync::CancellationToken {
        self.backend_lifetime.child_token()
    }

    pub fn backend_generation(&self) -> u64 {
        self.backend_generation
    }

    pub fn local_default(cols: usize, rows: usize) -> Result<Self> {
        Self::local_with_graphics_options(cols, rows, GraphicsOptions::default())
    }

    pub fn local_with_graphics_options(
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
    ) -> Result<Self> {
        Self::local_with_graphics_and_encoding(
            cols,
            rows,
            graphics_options,
            TerminalEncoding::Utf8,
            1000,
        )
    }

    pub fn local_with_graphics_and_encoding(
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
    ) -> Result<Self> {
        let kitty_file_transmission = Some(graphics_options.kitty_file_transmission.clone());
        let audit = terminal_audit_context("local", "localhost");
        let operation = oxideterm_audit::AuditOperation::in_context(
            audit.as_ref(),
            oxideterm_audit::AuditCategory::Connection,
            "local_terminal_start",
            None,
        );
        let backend = LocalPtySession::spawn_with_config_graphics_encoding_and_audit(
            cols,
            rows,
            LocalPtyConfig::default(),
            graphics_options,
            encoding,
            scrollback_lines,
            audit.clone(),
        );
        operation.result(&backend);
        let backend = backend?;
        Ok(Self {
            audit,
            input_version: Default::default(),
            backend_generation: 0,
            backend_lifetime: Default::default(),
            backend: Box::new(backend),
            kitty_file_transmission,
        })
    }

    pub fn local_with_config_graphics_and_encoding(
        cols: usize,
        rows: usize,
        config: LocalPtyConfig,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
    ) -> Result<Self> {
        Self::local_with_previous_pty(
            cols,
            rows,
            config,
            graphics_options,
            encoding,
            scrollback_lines,
            None,
        )
    }

    pub fn local_with_previous_pty(
        cols: usize,
        rows: usize,
        config: LocalPtyConfig,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
        previous: Option<&Self>,
    ) -> Result<Self> {
        let previous = previous
            .map(|session| {
                session
                    .backend
                    .local_pty()
                    .filter(|pty| !pty.lifecycle().is_running())
                    .context("Only an exited local PTY can be reopened")
            })
            .transpose()?;
        let kitty_file_transmission = Some(graphics_options.kitty_file_transmission.clone());
        let audit = terminal_audit_context("local", "localhost");
        let operation = oxideterm_audit::AuditOperation::in_context(
            audit.as_ref(),
            oxideterm_audit::AuditCategory::Connection,
            "local_terminal_start",
            Some(&format!(
                "shell={} cwd={}",
                config
                    .shell
                    .as_ref()
                    .map(|shell| shell.id.as_str())
                    .unwrap_or("default"),
                config
                    .cwd
                    .as_ref()
                    .map(|cwd| cwd.display().to_string())
                    .unwrap_or_default()
            )),
        );
        let backend = LocalPtySession::spawn_with_previous_pty(
            cols,
            rows,
            config,
            graphics_options,
            encoding,
            scrollback_lines,
            audit.clone(),
            previous,
        );
        operation.result(&backend);
        let backend = backend?;
        Ok(Self {
            audit,
            input_version: Default::default(),
            backend_generation: 0,
            backend_lifetime: Default::default(),
            backend: Box::new(backend),
            kitty_file_transmission,
        })
    }

    pub fn recording_playback(
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        scrollback_lines: usize,
    ) -> Self {
        Self {
            audit: None,
            input_version: Default::default(),
            backend_generation: 0,
            backend_lifetime: Default::default(),
            backend: Box::new(PlaybackTerminalSession::new(
                cols,
                rows,
                graphics_options,
                scrollback_lines,
            )),
            kitty_file_transmission: None,
        }
    }

    pub fn ssh(config: SshSessionConfig, cols: usize, rows: usize) -> Self {
        Self::ssh_with_graphics_options(config, cols, rows, GraphicsOptions::default())
    }

    pub fn ssh_with_graphics_options(
        config: SshSessionConfig,
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
    ) -> Self {
        Self::ssh_with_graphics_and_encoding(
            config,
            cols,
            rows,
            graphics_options,
            TerminalEncoding::Utf8,
            1000,
            TerminalPalette::default(),
            crate::UnicodeWidthPolicy::default(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ssh_with_graphics_and_encoding(
        config: SshSessionConfig,
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
        initial_palette: TerminalPalette,
        initial_unicode_width_policy: crate::UnicodeWidthPolicy,
    ) -> Self {
        let kitty_file_transmission = Some(graphics_options.kitty_file_transmission.clone());
        let audit = config.audit_context().map(|context| context.consumer());
        Self {
            audit: audit.clone(),
            input_version: Default::default(),
            backend_generation: 0,
            backend_lifetime: Default::default(),
            backend: Box::new(SshPtySession::new_with_audit(
                config,
                audit,
                cols,
                rows,
                graphics_options,
                encoding,
                scrollback_lines,
                initial_palette,
                initial_unicode_width_policy,
            )),
            kitty_file_transmission,
        }
    }

    pub fn telnet_with_graphics_and_encoding(
        config: TelnetSessionConfig,
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
    ) -> Self {
        Self::telnet_with_login_and_encoding(
            config,
            None,
            None,
            cols,
            rows,
            graphics_options,
            encoding,
            scrollback_lines,
        )
    }

    pub fn telnet_with_login_and_encoding(
        config: TelnetSessionConfig,
        login: Option<TelnetLoginCredentials>,
        upstream_proxy: Option<oxideterm_network_proxy::tcp::UpstreamProxyConfig>,
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
    ) -> Self {
        let kitty_file_transmission = Some(graphics_options.kitty_file_transmission.clone());
        let mut audit = terminal_audit_context("telnet", &config.endpoint_label());
        if let (Some(context), Some(login)) = (&mut audit, &login) {
            context.remote_account = Some(login.username.clone());
        }
        Self {
            audit: audit.clone(),
            input_version: Default::default(),
            backend_generation: 0,
            backend_lifetime: Default::default(),
            backend: Box::new(TelnetSession::new_with_login(
                config,
                login,
                upstream_proxy,
                audit,
                cols,
                rows,
                graphics_options,
                encoding,
                scrollback_lines,
            )),
            kitty_file_transmission,
        }
    }

    pub fn mosh_with_graphics(
        config: MoshTerminalConfig,
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        scrollback_lines: usize,
    ) -> Self {
        let kitty_file_transmission = Some(graphics_options.kitty_file_transmission.clone());
        let mut audit = terminal_audit_context(
            "mosh",
            &format!(
                "{}@{}:{}",
                config.bootstrap.ssh.username, config.bootstrap.ssh.host, config.bootstrap.ssh.port
            ),
        );
        if let Some(context) = &mut audit {
            context.remote_account = Some(zeroize::Zeroizing::new(
                config.bootstrap.ssh.username.clone(),
            ));
        }
        Self {
            audit: audit.clone(),
            input_version: Default::default(),
            backend_generation: 0,
            backend_lifetime: Default::default(),
            backend: Box::new(MoshTerminalSession::new(
                config,
                audit,
                cols,
                rows,
                graphics_options,
                scrollback_lines,
            )),
            kitty_file_transmission,
        }
    }

    pub fn et(
        config: EtTerminalConfig,
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        scrollback_lines: usize,
    ) -> Self {
        let kitty_file_transmission = Some(graphics_options.kitty_file_transmission.clone());
        let mut audit = terminal_audit_context(
            "et",
            &format!(
                "{}@{}:{}",
                config.bootstrap.ssh.username, config.bootstrap.ssh.host, config.bootstrap.ssh.port
            ),
        );
        if let Some(context) = &mut audit {
            context.remote_account = Some(zeroize::Zeroizing::new(
                config.bootstrap.ssh.username.clone(),
            ));
        }
        Self {
            audit: audit.clone(),
            input_version: Default::default(),
            backend_generation: 0,
            backend_lifetime: Default::default(),
            backend: Box::new(EtTerminalSession::new(
                config,
                audit,
                cols,
                rows,
                graphics_options,
                scrollback_lines,
            )),
            kitty_file_transmission,
        }
    }

    pub fn serial_with_graphics_and_encoding(
        config: SerialSessionConfig,
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
    ) -> std::result::Result<Self, SerialError> {
        Self::serial_checked(
            config.check_port()?,
            cols,
            rows,
            graphics_options,
            encoding,
            scrollback_lines,
        )
    }

    pub fn serial_checked(
        config: CheckedSerialConfig,
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
    ) -> std::result::Result<Self, SerialError> {
        let audit = terminal_audit_context("serial", &config.config().port_path);
        let result = SerialSession::new(
            config,
            audit.clone(),
            cols,
            rows,
            graphics_options,
            encoding,
            scrollback_lines,
        );
        if result.is_err() {
            record_serial_open_failure(audit.as_ref());
        }
        Ok(Self {
            audit,
            input_version: Default::default(),
            backend_generation: 0,
            backend_lifetime: Default::default(),
            backend: Box::new(result?),
            kitty_file_transmission: None,
        })
    }

    pub fn ble_with_graphics_and_encoding(
        config: BleSessionConfig,
        adapter_guard: Option<oxideterm_ble::BleAdapterGuard>,
        resolved_link: Option<BleResolvedLink>,
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
        i18n: oxideterm_i18n::I18n,
    ) -> Self {
        let audit = terminal_audit_context("ble", &config.endpoint_label());
        Self {
            audit: audit.clone(),
            input_version: Default::default(),
            backend_generation: 0,
            backend_lifetime: Default::default(),
            backend: Box::new(BleSession::new(
                config,
                adapter_guard,
                resolved_link,
                audit,
                cols,
                rows,
                graphics_options,
                encoding,
                scrollback_lines,
                i18n,
            )),
            kitty_file_transmission: None,
        }
    }

    pub fn container_exec_with_graphics_and_encoding(
        config: DockerExecSessionConfig,
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
    ) -> Self {
        let kitty_file_transmission = Some(graphics_options.kitty_file_transmission.clone());
        let audit = terminal_audit_context("container-exec", &config.endpoint_label());
        Self {
            audit: audit.clone(),
            input_version: Default::default(),
            backend_generation: 0,
            backend_lifetime: Default::default(),
            backend: Box::new(DockerExecSession::new_with_encoding(
                config,
                audit,
                cols,
                rows,
                graphics_options,
                encoding,
                scrollback_lines,
            )),
            kitty_file_transmission,
        }
    }

    pub fn audit_context(&self) -> Option<oxideterm_audit::AuditContext> {
        if let Some(mut context) = self.backend.audit_context() {
            // The connection owns the transport identity; the terminal keeps
            // its consumer identity even when the parser worker becomes ready.
            context.consumer_id = self
                .audit
                .as_ref()
                .and_then(|context| context.consumer_id.clone());
            Some(context)
        } else {
            self.audit.clone()
        }
    }

    pub fn kind(&self) -> TerminalSessionKind {
        self.backend.kind()
    }

    pub fn container_connection(&self) -> Option<&oxideterm_docker::ContainerConnectionConfig> {
        self.backend.container_connection()
    }

    pub fn kitty_file_transmission_control(&self) -> Option<KittyFileTransmissionControl> {
        self.kitty_file_transmission.clone()
    }

    pub fn title(&self) -> Option<String> {
        self.backend.title()
    }

    pub fn status(&self) -> TerminalSessionStatus {
        self.backend.status()
    }

    pub fn read_pending(&mut self) -> bool {
        self.backend.read_pending()
    }

    pub fn read_pending_with_budget(&mut self, budget: TerminalDrainBudget) -> TerminalDrainReport {
        self.backend.read_pending_with_budget(budget)
    }

    pub fn pending_output_flush_delay(&self) -> Option<Duration> {
        self.backend.pending_output_flush_delay()
    }

    pub fn activity_receiver(&self) -> TerminalActivityReceiver {
        self.backend.activity_receiver()
    }

    pub fn has_pending_display_change(&self) -> bool {
        self.backend.has_pending_display_change()
    }
    pub fn set_background_output(&self, background: bool) {
        self.backend.set_background_output(background);
    }

    pub fn take_frame_events(&mut self, budget: TerminalDrainBudget) -> (Vec<TerminalEvent>, bool) {
        self.backend.take_frame_events(budget)
    }
    pub fn take_events(&mut self) -> Vec<TerminalEvent> {
        self.backend.take_events()
    }

    /// A read-authorized action must still target the same grid and accepted input history.
    pub fn interaction_version(&self) -> Option<(u64, u64, u64)> {
        if self.backend_lifetime.is_cancelled()
            || !self.is_interactive()
            || self.backend.shell_channel_owned()
            || (self.kind() == TerminalSessionKind::SshPty && !self.ssh_shell_started())
        {
            return None;
        }
        let (identity, switches) = self
            .backend
            .search_source()?
            .history_identity_and_switches();
        Some((
            self.input_version
                .load(std::sync::atomic::Ordering::Acquire)
                .wrapping_add(self.backend.automatic_input_count()),
            identity,
            switches,
        ))
    }

    fn accepted_input(&mut self, has_input: bool) {
        if has_input {
            self.input_version
                .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        }
    }

    pub fn write_input(&mut self, bytes: &[u8]) -> Result<()> {
        self.backend.write_input(bytes)?;
        self.accepted_input(!bytes.is_empty());
        Ok(())
    }

    pub fn queue_device_reply(
        &mut self,
        bytes: &[u8],
        cancel: tokio_util::sync::CancellationToken,
    ) -> Result<tokio::sync::oneshot::Receiver<bool>> {
        self.backend.queue_device_reply(bytes, cancel)
    }

    pub fn write_function_key(
        &mut self,
        number: u8,
        shift: bool,
        alt: bool,
        approved: std::sync::Arc<zeroize::Zeroizing<Vec<u8>>>,
    ) -> Result<()> {
        self.backend
            .write_function_key(number, shift, alt, approved)?;
        self.accepted_input(true);
        Ok(())
    }

    pub fn reply_to_tmux(
        &mut self,
        origin: crate::TmuxReplyTarget,
        bytes: zeroize::Zeroizing<Vec<u8>>,
    ) -> Result<()> {
        self.backend.reply_to_tmux(origin, bytes)
    }

    pub fn write_protocol_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        self.backend.write_protocol_bytes(bytes)?;
        self.accepted_input(!bytes.is_empty());
        Ok(())
    }

    /// Screen-only display channel: renders bytes like device output but keeps
    /// them out of the device stream, the recorder, and session logs.
    pub fn feed_local_display(&mut self, bytes: &[u8]) {
        self.backend.feed_local_display(bytes)
    }

    pub fn write_text(&mut self, text: &str) -> Result<()> {
        self.backend.write_text(text)?;
        self.accepted_input(!text.is_empty());
        Ok(())
    }

    pub fn paste_text(&mut self, text: &str) -> Result<()> {
        self.backend.paste_text(text)?;
        self.accepted_input(!text.is_empty());
        Ok(())
    }

    pub fn paste_line(&mut self, text: &str) -> Result<()> {
        self.backend.paste_line(text)?;
        self.accepted_input(!text.is_empty());
        Ok(())
    }

    pub fn set_encoding(&mut self, encoding: TerminalEncoding) {
        self.backend.set_encoding(encoding);
    }

    pub fn set_palette(&mut self, palette: TerminalPalette) {
        self.backend.set_palette(palette);
    }

    pub fn set_graphics_limits(&mut self, limits: crate::GraphicsLimits) {
        self.backend.set_graphics_limits(limits);
    }

    pub fn function_key(
        &self,
        n: u8,
        shift: bool,
        alt: bool,
    ) -> Option<std::sync::Arc<zeroize::Zeroizing<Vec<u8>>>> {
        self.backend.function_key(n, shift, alt)
    }

    pub fn set_legacy_keys(&mut self, keys: oxideterm_terminal_engine::attributes::LegacyKeys) {
        self.backend.set_legacy_keys(keys);
    }

    pub fn set_emulation_mode(&mut self, mode: crate::TerminalEmulationMode) {
        self.backend.set_emulation_mode(mode);
    }

    pub fn set_unicode_width_policy(&mut self, policy: crate::UnicodeWidthPolicy) {
        self.backend.set_unicode_width_policy(policy);
    }

    pub fn standalone_transport_ready(&self) -> bool {
        self.backend.console_connected()
            || matches!(
                self.mosh_connection_status(),
                Some(MoshConnectionStatus::Connected)
            )
            || matches!(
                self.et_connection_status(),
                Some(EtConnectionStatus::Connected)
            )
    }

    pub fn network_resumed(&mut self) {
        self.backend.network_resumed();
    }

    pub fn mosh_connection_status(&self) -> Option<MoshConnectionStatus> {
        self.backend.mosh_connection_status()
    }

    pub fn et_status(&self) -> Option<EtTerminalStatus> {
        self.backend.et_status()
    }

    pub fn et_connection_status(&self) -> Option<EtConnectionStatus> {
        self.et_status().map(|status| status.connection)
    }

    pub fn shell_channel_owned(&self) -> bool {
        self.backend.shell_channel_owned()
    }

    pub fn acquire_shell_channel(&mut self) -> Result<crate::ShellChannelAcquisition> {
        let lease = self.backend.acquire_shell_channel()?;
        // An exclusive IDE writer can change a prompt without echo. A prior
        // observation must stay invalid even after the lease is released.
        self.accepted_input(true);
        Ok(lease)
    }

    pub fn write_observed_input(
        &mut self,
        input: &[u8],
        text: bool,
        observed: (u64, u64, u64),
        cancelled: tokio_util::sync::CancellationToken,
    ) -> Result<tokio::sync::oneshot::Receiver<crate::ObservedInputOutcome>> {
        self.backend.write_observed_input(
            input,
            text,
            observed,
            self.input_version.clone(),
            cancelled,
        )
    }

    /// Live link state for BLE terminals; `None` for every other backend.
    pub fn ble_connection_status(&self) -> Option<BleConnectionStatus> {
        self.backend.ble_connection_status()
    }

    /// ATT MTU currently negotiated with the BLE peripheral; `None` before negotiation or for non-BLE.
    pub fn ble_negotiated_mtu(&self) -> Option<u16> {
        self.backend.ble_negotiated_mtu()
    }

    /// GATT data-plane command surface for plugin host calls; `None` for non-BLE.
    pub fn ble_gatt_handle(&self) -> Option<BleGattHandle> {
        self.backend.ble_gatt_handle()
    }

    pub fn set_output_processor(&mut self, processor: Option<TerminalOutputProcessor>) {
        self.backend.set_output_processor(processor);
    }

    pub fn set_output_events_enabled(&mut self, enabled: bool) {
        self.backend.set_output_events_enabled(enabled);
    }

    pub fn set_manual_recording(
        &mut self,
        feed: Option<oxideterm_terminal_recording::RecordingFeed>,
    ) -> Result<()> {
        self.backend.set_manual_recording(feed)
    }

    pub fn set_output_capture(&mut self, capture: crate::OutputCapture) {
        self.backend.set_output_capture(capture);
    }

    pub fn set_trigger_rules(
        &mut self,
        rules: Option<Arc<oxideterm_terminal_triggers::CompiledTriggerSet>>,
    ) {
        self.backend
            .set_trigger_rules(rules.filter(|rules| rules.has_output_triggers()));
    }

    pub fn serial_runtime_options(&self) -> Option<SerialRuntimeOptions> {
        self.backend.serial_runtime_options()
    }

    pub fn telnet_line_endings(&self) -> Option<TelnetLineEndings> {
        self.backend.telnet_line_endings()
    }

    pub fn set_telnet_line_endings(&mut self, options: TelnetLineEndings) -> Result<()> {
        self.backend.set_telnet_line_endings(options)
    }

    pub fn set_serial_runtime_options(&mut self, options: SerialRuntimeOptions) -> Result<()> {
        let audit = oxideterm_audit::AuditOperation::in_request(
            self.audit.as_ref(),
            oxideterm_audit::AuditCategory::Connection,
            "serial_control",
            Some(&format!("{options:?}")),
        );
        let result = self.backend.set_serial_runtime_options(options);
        audit.result(&result);
        result
    }

    pub fn serial_control_state(&self) -> Option<SerialControlState> {
        self.backend.serial_control_state()
    }

    pub fn set_serial_control_line(
        &mut self,
        line: SerialControlLine,
        asserted: bool,
    ) -> Result<()> {
        let audit = oxideterm_audit::AuditOperation::in_request(
            self.audit.as_ref(),
            oxideterm_audit::AuditCategory::Connection,
            "serial_control",
            Some(&format!("{line:?}={asserted}")),
        );
        let result = self.backend.set_serial_control_line(line, asserted);
        self.accepted_input(result.is_ok());
        audit.finish(
            if result.is_ok() {
                oxideterm_audit::AuditOutcome::Sent
            } else {
                oxideterm_audit::AuditOutcome::Failed
            },
            oxideterm_audit::AuditEvidence::Dispatch,
            None,
            None,
        );
        result
    }

    pub fn send_serial_break(&mut self) -> Result<()> {
        let audit = oxideterm_audit::AuditOperation::in_request(
            self.audit.as_ref(),
            oxideterm_audit::AuditCategory::Connection,
            "serial_control",
            Some("break"),
        );
        let result = self.backend.send_serial_break();
        self.accepted_input(result.is_ok());
        audit.finish(
            if result.is_ok() {
                oxideterm_audit::AuditOutcome::Sent
            } else {
                oxideterm_audit::AuditOutcome::Failed
            },
            oxideterm_audit::AuditEvidence::Dispatch,
            None,
            None,
        );
        result
    }

    pub fn send_telnet_control(&mut self, command: TelnetControlCommand) -> Result<()> {
        let audit = oxideterm_audit::AuditOperation::in_request(
            self.audit.as_ref(),
            oxideterm_audit::AuditCategory::Connection,
            "telnet_control",
            Some(&format!("{command:?}")),
        );
        let result = self.backend.send_telnet_control(command);
        self.accepted_input(result.is_ok());
        audit.finish(
            if result.is_ok() {
                oxideterm_audit::AuditOutcome::Sent
            } else {
                oxideterm_audit::AuditOutcome::Failed
            },
            oxideterm_audit::AuditEvidence::Dispatch,
            None,
            None,
        );
        result
    }

    pub fn send_serial_text(&mut self, text: &str) -> Result<()> {
        self.audit_serial_send(text.len(), |backend| backend.write_text(text))
    }

    pub fn send_serial_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        self.audit_serial_send(bytes.len(), |backend| backend.write_protocol_bytes(bytes))
    }

    fn audit_serial_send(
        &mut self,
        byte_count: usize,
        send: impl FnOnce(&mut dyn TerminalSessionBackend) -> Result<()>,
    ) -> Result<()> {
        if self.kind() != TerminalSessionKind::Serial {
            anyhow::bail!("Serial send requires a serial session");
        }
        let mode = self
            .serial_runtime_options()
            .map(|options| options.send_mode);
        let operation = oxideterm_audit::AuditOperation::in_request(
            self.audit.as_ref(),
            oxideterm_audit::AuditCategory::Connection,
            "serial_send",
            Some(&format!("mode={mode:?}; input_bytes={byte_count}")),
        );
        let result = if self.backend.lifecycle().is_running() {
            send(self.backend.as_mut())
        } else {
            Err(anyhow::anyhow!("Serial session is not running"))
        };
        self.accepted_input(result.is_ok() && byte_count != 0);
        operation.finish(
            if result.is_ok() {
                oxideterm_audit::AuditOutcome::Sent
            } else {
                oxideterm_audit::AuditOutcome::Failed
            },
            oxideterm_audit::AuditEvidence::Dispatch,
            None,
            None,
        );
        result
    }

    pub fn set_trzsz_policy(&mut self, policy: Option<TrzszTransferPolicy>) {
        self.backend.set_trzsz_policy(policy);
    }

    pub fn take_trzsz_transfer(&mut self) -> Option<TrzszTransfer> {
        self.backend.take_trzsz_transfer()
    }

    pub fn feed_trzsz_terminal_output(&mut self, bytes: &[u8]) {
        self.backend.feed_trzsz_terminal_output(bytes);
    }

    pub fn feed_recording_output(&mut self, bytes: &[u8]) {
        self.backend.feed_recording_output(bytes);
    }

    /// Publish the last synchronized frame even when the recording stops mid-update.
    pub fn finish_recording_output(&mut self) -> bool {
        self.backend.finish_recording_output()
    }

    pub fn swap_playback_checkpoint(&mut self, cols: usize, rows: usize, restore: bool) {
        self.backend.swap_playback_checkpoint(cols, rows, restore);
    }

    pub fn reset_recording_playback(&mut self, cols: usize, rows: usize) {
        self.backend.reset_recording_playback(cols, rows);
    }

    pub fn interrupt_trzsz_transfer(&mut self) {
        self.backend.interrupt_trzsz_transfer();
    }

    pub fn finish_trzsz_transfer(&mut self) {
        self.backend.finish_trzsz_transfer();
    }

    pub fn begin_modem_transfer(
        &mut self,
        request: TerminalModemTransferRequest,
    ) -> Result<Option<ModemTransfer>> {
        self.backend.begin_modem_transfer(request)
    }

    pub fn interrupt_modem_transfer(&mut self) {
        self.backend.interrupt_modem_transfer();
    }

    pub fn finish_modem_transfer(&mut self) {
        self.backend.finish_modem_transfer();
    }

    pub fn lifecycle(&self) -> TerminalLifecycle {
        self.backend.lifecycle()
    }

    pub fn is_interactive(&self) -> bool {
        self.backend.is_interactive()
    }
    pub fn ssh_shell_readiness(&self) -> Option<tokio::sync::watch::Receiver<SshShellReadiness>> {
        self.backend.ssh_shell_readiness()
    }

    pub fn ssh_shell_started(&self) -> bool {
        self.backend.ssh_shell_started()
    }

    pub fn process_info(&self) -> TerminalProcessInfo {
        self.backend.process_info()
    }

    pub fn launch_shell(&self) -> Option<crate::ShellInfo> {
        self.backend.launch_shell()
    }

    pub fn take_local_history_file(&mut self) -> Option<crate::LocalShellHistoryFile> {
        self.backend.take_local_history_file()
    }

    pub fn process_info_probe(&self) -> Option<TerminalProcessProbe> {
        self.backend.process_info_probe()
    }

    pub fn cwd_integration_launch_state(&self) -> TerminalCwdIntegrationLaunchState {
        self.backend.cwd_integration_launch_state()
    }

    pub fn apply_process_info(&mut self, info: TerminalProcessInfo) -> bool {
        self.backend.apply_process_info(info)
    }

    pub fn refresh_process_info(&mut self) {
        self.backend.refresh_process_info();
    }

    pub fn buffer_line_count(&self) -> usize {
        self.backend.buffer_line_count()
    }

    pub fn terminate_active_task(&mut self) -> Result<()> {
        self.backend.terminate_active_task()?;
        self.accepted_input(true);
        Ok(())
    }

    pub fn kill_active_task(&mut self) -> Result<()> {
        self.backend.kill_active_task()?;
        self.accepted_input(true);
        Ok(())
    }

    pub fn maintenance_mode(&self) -> TermMode {
        self.backend.maintenance_mode()
    }

    pub fn mode(&self) -> TermMode {
        self.backend.mode()
    }

    pub fn begin_tmux_pane_selection(&mut self, col: usize, row: usize) -> Result<Option<bool>> {
        let result = self.backend.begin_tmux_pane_selection(col, row)?;
        self.accepted_input(result != Some(false));
        Ok(result)
    }

    pub fn tmux_local_point(&self, col: usize, row: usize) -> (usize, usize) {
        self.backend.tmux_local_point(col, row)
    }

    pub fn tmux_state(&self) -> Option<std::sync::Arc<crate::TmuxUiState>> {
        self.backend.tmux_state()
    }

    pub fn tmux_action(&mut self, action: crate::TmuxAction) -> Result<bool> {
        let context = self.audit_context();
        let audit = oxideterm_audit::AuditOperation::in_request(
            context.as_ref(),
            oxideterm_audit::AuditCategory::Automation,
            "tmux_control",
            Some(&tmux_action_audit_detail(&action)),
        );
        let result = self.backend.tmux_action(action, audit)?;
        self.accepted_input(result);
        Ok(result)
    }

    pub fn tmux_separator_at(&self, col: usize, row: usize) -> Option<crate::TmuxSeparator> {
        self.backend.tmux_separator_at(col, row)
    }

    pub fn resize_tmux_separator(
        &mut self,
        separator: crate::TmuxSeparator,
        delta: i32,
    ) -> Result<bool> {
        let result = self.backend.resize_tmux_separator(separator, delta)?;
        self.accepted_input(result);
        Ok(result)
    }

    pub fn set_focused(&mut self, focused: bool) -> Result<()> {
        self.backend.set_focused(focused)
    }

    pub fn resize_with_cell_size(
        &mut self,
        cols: usize,
        rows: usize,
        cell_width: u16,
        cell_height: u16,
    ) -> Result<()> {
        self.backend
            .resize_with_cell_size(TerminalResize::new(cols, rows, cell_width, cell_height))
    }

    pub fn scroll_lines(&mut self, delta: i32) {
        self.backend.scroll_lines(delta);
    }

    /// Queue UI geometry without requiring a synchronous local-history reflow.
    pub fn request_measured_resize(&mut self, resize: TerminalResize) -> Result<()> {
        self.backend.request_resize(resize)
    }

    pub fn request_resize(
        &mut self,
        cols: usize,
        rows: usize,
        cell_width: u16,
        cell_height: u16,
    ) -> Result<()> {
        self.backend
            .request_resize(TerminalResize::new(cols, rows, cell_width, cell_height))
    }

    pub fn scroll_lines_snapshot_incremental(
        &mut self,
        delta: i32,
        previous: &TerminalSnapshot,
    ) -> TerminalSnapshot {
        self.backend
            .scroll_lines_snapshot_incremental(delta, previous)
    }

    pub fn page_up(&mut self) {
        self.backend.page_up();
    }

    pub fn page_down(&mut self) {
        self.backend.page_down();
    }

    pub fn scroll_to_top(&mut self) {
        self.backend.scroll_to_top();
    }

    pub fn scroll_to_bottom(&mut self) {
        self.backend.scroll_to_bottom();
    }

    pub fn scroll_to_display_offset(&mut self, offset: usize) {
        self.backend.scroll_to_display_offset(offset);
    }

    pub fn retained_grid_bounds(&self) -> TerminalRetainedBounds {
        self.backend.retained_grid_bounds()
    }

    pub fn extract_grid_text(&self, request: GridTextExtractRequest) -> GridTextExtractResult {
        self.backend.extract_grid_text(request)
    }

    pub fn search_matches(&self, query: &str) -> Vec<TerminalSearchMatch> {
        self.backend.search_matches(query)
    }

    pub fn search_source(&self) -> Option<crate::TerminalSearchSource> {
        self.backend.search_source()
    }

    /// Best-effort non-blocking estimate of grid, graphics, and tmux bytes for this terminal,
    /// deduplicating source image buffers into `seen_image_buffers`.
    pub fn try_memory_bytes_into(
        &self,
        seen_image_buffers: &mut std::collections::HashSet<usize>,
    ) -> Option<usize> {
        self.backend.try_memory_bytes_into(seen_image_buffers)
    }

    pub fn set_selection(&self, selection: Option<crate::TerminalSelectionRange>) {
        self.backend.set_selection(selection);
    }

    pub fn selection(&self) -> Option<crate::TerminalSelectionRange> {
        self.backend.selection()
    }

    pub fn clear_buffer(&mut self) {
        self.backend.clear_buffer();
    }

    pub fn clear_buffer_for_shell(&mut self) -> Option<u64> {
        self.backend.clear_buffer_for_shell()
    }

    pub fn history_capture(
        &self,
        alternate: bool,
        screen: bool,
        previous: Option<&crate::TerminalHistoryStamp>,
        byte_limit: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<crate::TerminalHistoryCapture, crate::TerminalHistoryError> {
        self.backend
            .history_capture(alternate, screen, previous, byte_limit, cancelled)
    }
    pub fn buffer_text(&self) -> String {
        self.backend.buffer_text()
    }

    pub fn command_output_text(&self, mark: &TerminalCommandMark) -> String {
        self.backend.command_output_text(mark)
    }

    /// A remount can race a long parser turn. Keep geometry valid until the
    /// scheduler retries; no damage is consumed by this temporary frame.
    pub fn initial_frame(
        &self,
        palette: &TerminalPalette,
        cols: usize,
        rows: usize,
    ) -> (TerminalSnapshot, bool) {
        if let Some(snapshot) = self.backend.try_initial_snapshot() {
            return (snapshot, false);
        }
        use oxideterm_terminal_emulator::convert::{blank_snapshot_row, default_terminal_cell};
        let size = TerminalSize {
            cols,
            rows,
            cell_width: 0,
            cell_height: 0,
        };
        let blank = default_terminal_cell(palette, &Default::default());
        let row = blank_snapshot_row(size, 0, 0, blank);
        let lines = (0..rows)
            .map(|i| {
                let mut r = row.clone();
                r.absolute_line = i as i64;
                r
            })
            .collect();
        (
            TerminalSnapshot {
                generation: 0,
                cols,
                rows,
                cursor_col: 0,
                cursor_row: 0,
                mouse_cursor: None,
                cursor_shape: oxideterm_terminal_emulator::TerminalCursorShape::Hidden,
                display_offset: 0,
                scrollback_lines: 0,
                lines,
                row_reuse: None,
                logical_context: Vec::new(),
                images: Vec::new(),
            },
            true,
        )
    }

    /// Observe the screen without advancing the pane's render baseline (e.g. MCP).
    pub fn snapshot(&self) -> TerminalSnapshot {
        self.backend.snapshot()
    }

    /// Use only for a full frame that will replace the pane's snapshot immediately.
    pub fn snapshot_consuming_damage(&self) -> TerminalSnapshot {
        self.backend.snapshot_consuming_damage()
    }

    pub fn snapshot_incremental(&self, previous: &TerminalSnapshot) -> TerminalSnapshot {
        self.backend.snapshot_incremental(previous)
    }

    pub fn try_render_snapshot(
        &self,
        previous: &TerminalSnapshot,
        allow_defer: bool,
    ) -> Option<(
        TerminalSnapshot,
        Option<crate::TerminalSelectionRange>,
        TermMode,
    )> {
        self.backend.try_render_snapshot(previous, allow_defer)
    }

    /// On success the caller must install the returned frame: its predecessor's
    /// row storage may have moved. A deferred capture never consumes the source.
    pub fn try_replace_render_snapshot(
        &self,
        previous: &mut TerminalSnapshot,
        allow_defer: bool,
    ) -> Option<(
        TerminalSnapshot,
        Option<crate::TerminalSelectionRange>,
        TermMode,
    )> {
        self.backend.try_render_from(
            oxideterm_terminal_emulator::convert::SnapshotSource::Retiring(previous),
            allow_defer,
        )
    }

    pub fn capture_logical_viewport(
        &self,
        request: crate::LogicalViewportRequest,
    ) -> Option<crate::LogicalViewport> {
        self.backend.capture_logical_viewport(request)
    }

    pub fn snapshot_with_display_offset(
        &self,
        display_offset: usize,
        rows: usize,
        previous: Option<&TerminalSnapshot>,
    ) -> TerminalSnapshot {
        self.backend
            .snapshot_with_display_offset(display_offset, rows, previous)
    }

    /// Explicit pane close only. Process-wide shutdown must retain the resume slot.
    pub fn forget_resume(&mut self) -> Option<crate::resume::Update> {
        self.backend.forget_resume()
    }

    pub fn shutdown(&mut self) {
        self.backend_lifetime.cancel();
        if let Some(control) = &self.kitty_file_transmission {
            control.close_session();
        }
        self.backend.shutdown();
    }

    pub fn ssh_connection_handle(&self) -> Option<SshConnectionHandle> {
        self.backend.ssh_connection_handle()
    }
}

fn record_serial_open_failure(audit: Option<&oxideterm_audit::AuditContext>) {
    oxideterm_audit::AuditOperation::in_context(
        audit,
        oxideterm_audit::AuditCategory::Connection,
        "serial_connect",
        None,
    )
    .finish(
        oxideterm_audit::AuditOutcome::Failed,
        oxideterm_audit::AuditEvidence::Lifecycle,
        None,
        None,
    );
}

fn terminal_audit_context(protocol: &str, target: &str) -> Option<oxideterm_audit::AuditContext> {
    oxideterm_audit::AuditContext::current_request()
        .or_else(oxideterm_audit::AuditContext::current)
        .map(|context| context.session(protocol, target).consumer())
}

fn tmux_action_audit_detail(action: &crate::TmuxAction) -> String {
    use crate::TmuxAction;
    match action {
        TmuxAction::SelectSession(id) => format!("select_session id={id}"),
        TmuxAction::SelectWindow(id) => format!("select_window id={id}"),
        TmuxAction::PreviousWindow => "previous_window".into(),
        TmuxAction::NextWindow => "next_window".into(),
        TmuxAction::NewSession => "new_session".into(),
        TmuxAction::CloseSession => "close_session".into(),
        TmuxAction::NewWindow => "new_window".into(),
        TmuxAction::CloseWindow => "close_window".into(),
        TmuxAction::SplitHorizontal => "split_horizontal".into(),
        TmuxAction::SplitVertical => "split_vertical".into(),
        TmuxAction::ClosePane => "close_pane".into(),
        TmuxAction::ResizePaneLeft => "resize_pane_left".into(),
        TmuxAction::ResizePaneRight => "resize_pane_right".into(),
        TmuxAction::ResizePaneUp => "resize_pane_up".into(),
        TmuxAction::ResizePaneDown => "resize_pane_down".into(),
        TmuxAction::Detach => "detach".into(),
        TmuxAction::CancelPaneMode => "cancel_pane_mode".into(),
        TmuxAction::RenameSession { id, .. } => format!("rename_session id={id}"),
        TmuxAction::RenameWindow { id, .. } => format!("rename_window id={id}"),
        TmuxAction::RunCommand(_) => "run_command".into(),
    }
}

#[cfg(test)]
mod tmux_audit_tests {
    use super::*;

    #[test]
    fn tmux_control_detail_excludes_arbitrary_command_and_rename_text() {
        assert_eq!(
            tmux_action_audit_detail(&crate::TmuxAction::RunCommand(
                "display-message private-token".into()
            )),
            "run_command"
        );
        assert_eq!(
            tmux_action_audit_detail(&crate::TmuxAction::RenameWindow {
                id: 7,
                name: "private-token".into(),
            }),
            "rename_window id=7"
        );
    }
}
