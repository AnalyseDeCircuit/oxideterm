pub struct LocalPtySession {
    resume: Option<crate::resume::Verifier>,
    pub(crate) audit: Option<oxideterm_audit::AuditContext>,
    term: Arc<FairMutex<Term<LocalEventListener>>>,
    notifier: LocalGraphicsNotifier,
    published_mode: Arc<std::sync::atomic::AtomicU64>,
    prompt_changes: Arc<std::sync::atomic::AtomicU64>,
    shell_release: Option<tokio::sync::watch::Receiver<bool>>,
    event_rx: LocalEventReceiver,
    graphics_rx: OutputReceiver<TerminalGraphicsEvent>,
    magic_rx: OutputReceiver<TerminalMagicKind>,
    terminal_event_rx: OutputReceiver<TerminalEvent>,
    stats_rx: Arc<ReadReports>,
    pending_events: Vec<TerminalEvent>,
    io_thread: Option<JoinHandle<()>>,
    size: TerminalSize,
    resize_requested: u64,
    resize_completed: Arc<std::sync::atomic::AtomicU64>,
    title: Option<String>,
    lifecycle: TerminalLifecycle,
    process: ProcessState,
    launch_shell: crate::ShellInfo,
    shell_integration: Option<LocalShellIntegration>,
    shell_integration_launch_state: TerminalCwdIntegrationLaunchState,
    process_tree: Arc<LocalPtyProcessTree>,
    graphics: TerminalGraphicsState,
    encoding: TerminalEncoding,
    input_encoder: TerminalInputEncoder,
    tmux_display: Arc<crate::tmux::TmuxDisplay>,
    palette: TerminalPalette,
}

pub type LocalTerminal = LocalPtySession;

impl LocalPtySession {
    pub fn spawn_default(cols: usize, rows: usize) -> Result<Self> {
        Self::spawn_with_graphics_and_encoding(
            cols,
            rows,
            GraphicsOptions::default(),
            TerminalEncoding::Utf8,
            1000,
        )
    }

    pub fn spawn_with_graphics_options(
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
    ) -> Result<Self> {
        Self::spawn_with_graphics_and_encoding(
            cols,
            rows,
            graphics_options,
            TerminalEncoding::Utf8,
            1000,
        )
    }

    pub fn spawn_with_graphics_and_encoding(
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
    ) -> Result<Self> {
        Self::spawn_with_config_graphics_and_encoding(
            cols,
            rows,
            LocalPtyConfig::default(),
            graphics_options,
            encoding,
            scrollback_lines,
        )
    }

    pub fn spawn_with_config_graphics_and_encoding(
        cols: usize,
        rows: usize,
        local_config: LocalPtyConfig,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
    ) -> Result<Self> {
        Self::spawn_with_config_graphics_encoding_and_audit(
            cols,
            rows,
            local_config,
            graphics_options,
            encoding,
            scrollback_lines,
            None,
        )
    }

    pub(crate) fn spawn_with_config_graphics_encoding_and_audit(
        cols: usize,
        rows: usize,
        local_config: LocalPtyConfig,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
        audit: Option<oxideterm_audit::AuditContext>,
    ) -> Result<Self> {
        Self::spawn_with_previous_pty(
            cols,
            rows,
            local_config,
            graphics_options,
            encoding,
            scrollback_lines,
            audit,
            None,
        )
    }

    pub(crate) fn spawn_with_previous_pty(
        cols: usize,
        rows: usize,
        mut local_config: LocalPtyConfig,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
        audit: Option<oxideterm_audit::AuditContext>,
        previous: Option<&Self>,
    ) -> Result<Self> {
        // Strip Windows verbatim `\\?\` prefixes when Win32-safe so direct commands,
        // PowerShell `Set-Location`, and shell prompts receive normal Win32 paths.
        if let Some(cwd) = local_config.cwd.as_mut() {
            *cwd = dunce::simplified(cwd).to_path_buf();
        }
        let size = previous.map_or(
            TerminalSize {
                cols: cols.max(2),
                rows: rows.max(2),
                cell_width: 0,
                cell_height: 0,
            },
            |pty| pty.size,
        );

        let shell = local_config.shell.clone().unwrap_or_else(default_shell);
        let direct_command = local_config.command.is_some();
        // Some PTY backends report a successful fork even when chdir or exec fails in the child.
        // Reject known-invalid launch targets before a session can be registered by the caller.
        if (direct_command || !shell.id.starts_with("wsl"))
            && local_config
                .cwd
                .as_ref()
                .is_some_and(|path| !path.as_os_str().is_empty() && !path.is_dir())
        {
            tracing::warn!(
                shell_id = %shell.id,
                cwd = ?local_config.cwd,
                "local terminal startup directory is unavailable"
            );
            anyhow::bail!("local terminal startup directory is unavailable");
        }
        if !direct_command && shell.path.is_absolute() && !crate::is_shell_executable(&shell.path) {
            tracing::warn!(
                shell_id = %shell.id,
                shell_path = %shell.path.display(),
                "local terminal shell executable is unavailable"
            );
            anyhow::bail!("local terminal shell executable is unavailable");
        }

        let mut terminal_env = oxideterm_terminal_env(&local_config, &shell);
        terminal_env.retain(|key, _| !key.eq_ignore_ascii_case(crate::resume::TOKEN));
        let mut resume = (local_config.program_resume
            && crate::resume::allowed()
            && !shell.id.starts_with("wsl"))
        .then(crate::resume::Verifier::new);
        if resume.is_none() {
            local_config.remove_env.push(crate::resume::TOKEN.into());
        } else {
            local_config
                .remove_env
                .retain(|key| !key.eq_ignore_ascii_case(crate::resume::TOKEN));
        }
        let (shell_program, mut launch) = if let Some(command) = local_config.command.as_ref() {
            if !command.program.is_absolute() || !crate::is_shell_executable(&command.program) {
                anyhow::bail!("local terminal program is unavailable");
            }
            (
                command.program.to_string_lossy().into_owned(),
                crate::local_shell_integration::LocalShellLaunch {
                    args: command.args.to_vec(),
                    env: terminal_env,
                    integration: None,
                    integration_state: crate::TerminalCwdIntegrationLaunchState::NotRequested,
                },
            )
        } else {
            #[cfg(target_os = "windows")]
            let base_shell_args = powershell_init_args(&local_config, &shell)
                .unwrap_or_else(|| shell_args_for_profile(&shell, local_config.load_profile));
            #[cfg(not(target_os = "windows"))]
            let base_shell_args = shell_args_for_profile(&shell, local_config.load_profile);
            let launch =
                prepare_local_shell_launch(&local_config, &shell, terminal_env, base_shell_args);
            (shell.path.display().to_string(), launch)
        };
        let shell_args = launch.args;

        let (mut listener, event_rx) = local_event_channel();
        let (protocol_tx, protocol_rx) = unbounded();
        // Only the outer terminal replies directly. tmux pane listeners keep
        // their per-pane routing through the control-mode owner.
        listener.protocol_tx = Some(protocol_tx);
        let tmux_display = Arc::new(crate::tmux::TmuxDisplay::default());
        tmux_display.set_unicode_width_policy(local_config.unicode_width_policy);
        let (graphics_tx, graphics_rx) = output_channel(graphics_bytes, listener.activity_sender());
        let (magic_tx, magic_rx) = output_channel(|_| 0, listener.activity_sender());
        let (terminal_event_tx, terminal_event_rx) =
            output_channel(crate::session::event_bytes, listener.activity_sender());
        let stats_rx = Arc::<ReadReports>::default();
        let stats_tx = stats_rx.clone();
        let mut terminal_config = interactive_terminal_config(scrollback_lines);
        terminal_config.conpty = cfg!(windows);
        terminal_config.local_resume = resume.is_some();
        terminal_config.unicode_width_policy = local_config.unicode_width_policy;

        let term = Arc::new(FairMutex::new(Term::new(
            terminal_config,
            &size,
            listener.clone(),
        )));
        term.lock().set_terminal_name(launch.env.get("TERM").map(String::as_str));
        let cwd = local_config
            .cwd
            .filter(|path| !path.as_os_str().is_empty())
            .or_else(|| env::var_os("HOME").map(PathBuf::from))
            .or_else(|| env::var_os("USERPROFILE").map(PathBuf::from))
            .or_else(|| env::current_dir().ok());
        #[cfg(target_os = "windows")]
        let working_directory = if !direct_command
            && (shell.id.starts_with("wsl") || matches!(shell.id.as_str(), "powershell" | "pwsh"))
        {
            None
        } else {
            cwd.clone()
        };
        #[cfg(not(target_os = "windows"))]
        let working_directory = cwd.clone();
        let shell_program_for_log = if resume.is_some() && direct_command {String::new()} else {shell_program.clone()};
        if let Some(verifier)=&resume {verifier.install(&mut launch.env);}
        let mut options=tty::Options {
                shell: Some(Shell::new(shell_program, shell_args)),
                working_directory,
                drain_on_exit: true,
                env: launch.env,
                env_remove: local_config.remove_env,
                #[cfg(target_os = "windows")]
                escape_args: direct_command
                    || shell.id.starts_with("wsl")
                    || matches!(shell.id.as_str(), "nu" | "nu.exe"),
            };
        let result=tty::new(&options,window_size(size),0);
        if let Some(mut token)=options.env.remove(crate::resume::TOKEN) {
            zeroize::Zeroize::zeroize(&mut token);
        }
        let pty=result
        .map_err(|error| {
            tracing::warn!(
                shell_id = %shell.id,
                program = %shell_program_for_log,
                direct_command,
                io_kind = ?error.kind(),
                error = %error,
                "failed to spawn local PTY"
            );
            if direct_command {
                anyhow::anyhow!("failed to spawn local terminal program: {}", error.kind())
            } else {
                anyhow::Error::new(error).context("failed to spawn local shell PTY")
            }
        })?;
        #[cfg(target_os = "windows")]
        let shell_pid = windows_shell_pid(&pty);
        #[cfg(not(target_os = "windows"))]
        let shell_pid = Some(pty.child().id());
        if let Some(verifier) = resume.as_mut() {
            verifier.shell_pid = shell_pid;
        }
        tracing::info!(
            shell_id = %shell.id,
            program = %shell_program_for_log,
            pid = ?shell_pid,
            cols = size.cols,
            rows = size.rows,
            direct_command,
            "spawned local PTY"
        );
        let process_tree = Arc::new(LocalPtyProcessTree::new(shell_pid));
        #[cfg(not(target_os = "windows"))]
        let pty_master = pty.file().try_clone().ok();
        #[cfg(target_os = "windows")]
        let pty_master = None;
        let process = ProcessState::new(shell_pid, pty_master, cwd);
        // The PTY reader owns output capture even while its pane is not draining events.
        let recording_sink = audit
            .as_ref()
            .map(oxideterm_audit::AuditContext::recording_sink);
        if let Some(sink) = &recording_sink {
            sink.resize(size.cols as u16, size.rows as u16);
        }
        let tmux_graphics_options = graphics_options.clone();
        let event_loop = LocalGraphicsEventLoop::new(
            term.clone(),
            listener.clone(),
            protocol_rx,
            pty,
            process_tree.clone(),
            true,
            graphics_tx,
            magic_tx,
            terminal_event_tx,
            stats_tx,
            size,
            graphics_options,
            encoding,
            recording_sink,
            crate::tmux::TmuxController::new(
                tmux_display.clone(),
                listener,
                size,
                encoding,
                scrollback_lines,
                tmux_graphics_options,
            ),
        )
        .context("failed to create terminal event loop")?;
        let published_mode = event_loop.published_mode.clone();
        let prompt_changes = event_loop.prompt_changes.clone();
        let pty_tx = event_loop.channel();
        let notifier = LocalGraphicsNotifier(pty_tx);
        if let Some(previous) = previous {
            // Carry only primary-screen history across the boundary, before the new process draws.
            let mut next = term.lock();
            *next.grid_mut() = previous.term.lock().primary_grid().clone();
            next.reset_session_preserving_history();
        }
        let io_thread = event_loop.spawn();

        Ok(Self {
            resume,
            audit,
            term,
            notifier,
            published_mode,
            prompt_changes,
            shell_release: None,
            event_rx,
            graphics_rx,
            magic_rx,
            terminal_event_rx,
            stats_rx,
            pending_events: Vec::new(),
            io_thread: Some(io_thread),
            size,
            title: None,
            resize_requested: 0,
            resize_completed: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            lifecycle: TerminalLifecycle::Running,
            process,
            launch_shell: shell,
            shell_integration: launch.integration,
            shell_integration_launch_state: launch.integration_state,
            process_tree,
            graphics: crate::desktop_graphics_state(),
            encoding,
            input_encoder: TerminalInputEncoder::new(encoding),
            tmux_display,
            palette: TerminalPalette::default(),
        })
    }

    pub fn take_local_history_file(&mut self) -> Option<LocalShellHistoryFile> {
        self.shell_integration.as_mut()?.take_history_file()
    }

    pub fn drain_output(&mut self) -> bool {
        self.drain_output_with_budget(TerminalDrainBudget::unlimited())
            .changed
    }

    pub fn drain_output_with_budget(&mut self, budget: TerminalDrainBudget) -> TerminalDrainReport {
        self.join_io_thread_if_finished();
        let started = std::time::Instant::now();
        let mut report = TerminalDrainReport::default();
        let mut changed = false;
        if let Some(stats) = self.stats_rx.take() {
            report.drained_bytes = report.drained_bytes.saturating_add(stats.raw_bytes);
            report.max_data_chunk_bytes =
                report.max_data_chunk_bytes.max(stats.max_data_chunk_bytes);
            if budget.collect_performance_metrics {
                report.output_processing_duration += stats.output_processing_duration;
                report.terminal_lock_wait_duration += stats.terminal_lock_wait_duration;
            }
            report.budget_exhausted |= stats.budget_exhausted;
        }

        while report.events_drained < budget.max_events && !budget.time_exhausted(started) {
            let Ok(event) = self.event_rx.try_recv() else {
                break;
            };
            report.events_drained += 1;
            if self.handle_alacritty_event(event) {
                changed = true;
            }
        }

        while report.events_drained < budget.max_events && !budget.time_exhausted(started) {
            let Ok(event) = self.graphics_rx.try_recv(&self.notifier.0) else {
                break;
            };
            report.events_drained += 1;
            if let Some(response) = self.graphics.handle_event(event) {
                let _ = self.write_protocol_bytes(&response);
            }
            changed = true;
        }

        while report.events_drained < budget.max_events && !budget.time_exhausted(started) {
            let Ok(kind) = self.magic_rx.try_recv(&self.notifier.0) else {
                break;
            };
            report.events_drained += 1;
            self.pending_events.push(TerminalEvent::MagicDetected(kind));
        }

        while report.events_drained < budget.max_events && !budget.time_exhausted(started) {
            let Ok(event) = self.terminal_event_rx.try_recv(&self.notifier.0) else {
                break;
            };
            report.events_drained += 1;
            if matches!(event, TerminalEvent::ProcessingFailed) && self.lifecycle.is_running() {
                self.audit_exit(oxideterm_audit::AuditOutcome::Failed, None);
                self.lifecycle = TerminalLifecycle::Exited(None);
                self.process.mark_exited();
                self.shell_integration.take();
                changed = true;
            }
            if !crate::output::merge_trim(self.pending_events.last_mut(), &event) {
                if matches!(&event,TerminalEvent::ShellIntegration(hook) if hook.kind==crate::shell_integration::ShellIntegrationEventKind::PromptStart)
                {
                    self.retire_program(false);
                }
                self.pending_events.push(event);
            }
        }

        report.changed = changed;
        report.budget_exhausted |= (report.events_drained >= budget.max_events
            || budget.time_exhausted(started))
            && (!self.event_rx.is_empty()
                || !self.graphics_rx.is_empty()
                || !self.magic_rx.is_empty()
                || !self.terminal_event_rx.is_empty()
                || !self.stats_rx.is_empty());
        report.drain_duration = started.elapsed();
        report
    }

    fn retire_program(&mut self, exited: bool) {
        if let Some(update) = self.resume.as_mut().and_then(|s| s.retire(exited)) {
            self.pending_events
                .push(TerminalEvent::SaveResume(Arc::new(update)));
        }
    }

    pub fn take_events(&mut self) -> Vec<TerminalEvent> {
        std::mem::take(&mut self.pending_events)
    }

    pub(crate) fn shell_channel_owned(&self) -> bool {
        self.shell_release
            .as_ref()
            .is_some_and(|released| !*released.borrow())
    }

    pub(crate) fn acquire_shell_channel(&mut self) -> Result<crate::ShellChannelAcquisition> {
        if !self.lifecycle.is_running() || self.shell_channel_owned() {
            anyhow::bail!("Local terminal is closed or already owned by an IDE");
        }
        let (mut channel, sink) = crate::shell_channel::local_channel(self.notifier.0.clone());
        channel.set_audit_context(self.audit.clone());
        self.shell_release = Some(channel.release_receiver());
        let (reply, acquisition) = tokio::sync::oneshot::channel();
        let request = crate::local_graphics_event_loop::LocalShellAcquisition {
            channel,
            sink,
            reply,
        };
        self.notifier
            .0
            .send(LocalGraphicsMsg::AcquireShell(Box::new(request)))
            .map_err(|_| anyhow::anyhow!("Local terminal is closed"))?;
        Ok(acquisition)
    }

    pub fn write_input(&mut self, bytes: &[u8]) -> Result<()> {
        self.write_transport_bytes(Cow::Borrowed(bytes), true)
    }

    pub fn write_protocol_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        self.write_transport_bytes(Cow::Borrowed(bytes), false)
    }

    fn write_transport_bytes(&mut self, bytes: Cow<'_, [u8]>, text: bool) -> Result<()> {
        let epoch = self.tmux_display.epoch();
        if let Some((commands, replies)) = self.tmux_display.observed_commands(&bytes, text) {
            return self.write_bound_batch(epoch, commands, replies);
        }
        if self.lifecycle.is_running() && !self.shell_channel_owned() && !bytes.is_empty() {
            self.notifier
                .0
                .send(LocalGraphicsMsg::Input(Cow::Owned(bytes.into_owned())))
                .map_err(|error| anyhow::anyhow!("{error}"))?;
        }
        Ok(())
    }

    pub(crate) fn reply_to_origin(
        &mut self,
        origin: crate::TmuxReplyTarget,
        bytes: zeroize::Zeroizing<Vec<u8>>,
    ) -> Result<()> {
        let epoch = self.tmux_display.epoch();
        if let Some((commands, replies)) = self.tmux_display.reply_to(&origin, &bytes) {
            self.write_bound_batch(epoch, commands, replies)?;
        }
        Ok(())
    }

    fn write_control_bytes(
        &mut self,
        bytes: Vec<u8>,
        reply: Option<crate::tmux::ExternalReply>,
    ) -> Result<()> {
        let reply = reply
            .or_else(|| self.tmux_display.take_external_reply())
            .unwrap_or(crate::tmux::ExternalReply::Ignore);
        self.write_control_batch(vec![bytes], vec![reply])
    }

    fn write_control_batch(
        &mut self,
        commands: Vec<Vec<u8>>,
        replies: Vec<crate::tmux::ExternalReply>,
    ) -> Result<()> {
        self.write_bound_batch(self.tmux_display.epoch(), commands, replies)
    }

    fn write_bound_batch(
        &mut self,
        epoch: u64,
        commands: Vec<Vec<u8>>,
        mut replies: Vec<crate::tmux::ExternalReply>,
    ) -> Result<()> {
        use crate::local_graphics_event_loop::EventLoopSendError;
        if commands.is_empty() {
            return Ok(());
        }
        let fail = |replies: Vec<crate::tmux::ExternalReply>| {
            for reply in replies {
                if let crate::tmux::ExternalReply::Action(audit) = reply {
                    audit.finish(
                        oxideterm_audit::AuditOutcome::Failed,
                        oxideterm_audit::AuditEvidence::Dispatch,
                        None,
                        None,
                    );
                }
            }
        };
        if !self.lifecycle.is_running() {
            fail(replies);
            anyhow::bail!("local terminal session has closed");
        }
        // Admit the entire paste, including the closing bracket and all reply tags.
        replies.push(crate::tmux::ExternalReply::Epoch(epoch));
        match self
            .notifier
            .0
            .send(LocalGraphicsMsg::ControlInput(commands, replies))
        {
            Ok(()) => Ok(()),
            Err(error @ (EventLoopSendError::Send(_) | EventLoopSendError::Full(_))) => {
                let message = error.to_string();
                if let EventLoopSendError::Full(error) | EventLoopSendError::Send(error) = error
                    && let LocalGraphicsMsg::ControlInput(_, replies) = error.0
                {
                    fail(replies);
                }
                anyhow::bail!("{message}")
            }
            // A wakeup failure follows queue admission; the reader still owns the actual result.
            Err(EventLoopSendError::Io(error)) => Err(error.into()),
        }
    }

    pub fn write_text(&mut self, text: &str) -> Result<()> {
        let encoded = self.input_encoder.encode_text(text);
        self.write_transport_bytes(encoded, true)
    }

    pub fn set_encoding(&mut self, encoding: TerminalEncoding) {
        if self.encoding == encoding {
            return;
        }
        self.encoding = encoding;
        self.input_encoder.set_encoding(encoding);
        let _ = self
            .notifier
            .0
            .send(LocalGraphicsMsg::SetEncoding(encoding));
    }

    pub fn set_output_processor(&mut self, processor: Option<TerminalOutputProcessor>) {
        // Local PTY output is parsed on the graphics reader thread, so the
        // processor must be transferred to that owner instead of stored only on
        // the UI-side session facade.
        let _ = self
            .notifier
            .0
            .send(LocalGraphicsMsg::SetOutputProcessor(processor));
    }

    pub fn set_output_events_enabled(&mut self, enabled: bool) {
        self.set_output_capture(enabled.into());
    }

    pub(crate) fn set_manual_recording(
        &mut self,
        feed: Option<oxideterm_terminal_recording::RecordingFeed>,
    ) -> Result<()> {
        let stopping = feed.is_none();
        if self
            .notifier
            .0
            .send(LocalGraphicsMsg::ManualRecording(feed))
            .is_err()
            && !stopping
        {
            anyhow::bail!("Local terminal is closed");
        }
        Ok(())
    }

    pub(crate) fn set_output_capture(&mut self, capture: crate::OutputCapture) {
        let _ = self.notifier.0.send(LocalGraphicsMsg::SetOutputCapture(capture));
    }

    pub(crate) fn set_graphics_limits(&self, limits: crate::GraphicsLimits) {
        let _ = self.notifier.0.send(LocalGraphicsMsg::SetGraphicsLimits(limits));
    }

    pub fn set_palette(&mut self, palette: TerminalPalette) {
        if self.palette == palette {
            return;
        }
        self.palette = palette;
        let _ = self.notifier.0.send(LocalGraphicsMsg::SetPalette(palette));
        // Unchanged rows still hold colors resolved from the old palette.
        self.term.lock().mark_fully_damaged();
        self.tmux_display.set_palette(palette);
        for command in self.tmux_display.palette_report_commands() {
            let _ = self.write_control_bytes(command, None);
        }
    }

    pub(crate) fn apply_legacy_keys(&mut self,keys:oxideterm_terminal_engine::attributes::LegacyKeys){
        self.term.lock().set_legacy_keys(keys);
        self.tmux_display.set_legacy_keys(keys);
    }

    pub fn set_emulation_mode(&mut self, mode: crate::TerminalEmulationMode) {
        self.term.lock().set_emulation_mode(mode);
    }

    pub fn set_unicode_width_policy(&mut self, policy: crate::UnicodeWidthPolicy) {
        self.term.lock().set_unicode_width_policy(policy);
        self.tmux_display.set_unicode_width_policy(policy);
    }

    pub fn set_trigger_rules(
        &mut self,
        rules: Option<Arc<oxideterm_terminal_triggers::CompiledTriggerSet>>,
    ) {
        // Cross-chunk state is transferred to and owned by the PTY reader thread.
        let _ = self
            .notifier
            .0
            .send(LocalGraphicsMsg::SetTriggerRules(rules));
    }

    pub fn start_modem_transfer(
        &mut self,
        request: TerminalModemTransferRequest,
    ) -> Option<ModemTransfer> {
        let (response_tx, response_rx) = std::sync::mpsc::channel();
        let message = LocalGraphicsMsg::StartModemTransfer {
            request,
            response_tx,
        };
        self.notifier.0.send(message).ok()?;
        response_rx
            .recv_timeout(std::time::Duration::from_secs(1))
            .ok()?
    }

    pub fn interrupt_modem_transfer(&mut self) {
        let _ = self
            .notifier
            .0
            .send(LocalGraphicsMsg::InterruptModemTransfer);
    }

    pub fn finish_modem_transfer(&mut self) {
        let _ = self.notifier.0.send(LocalGraphicsMsg::FinishModemTransfer);
    }

    pub fn lifecycle(&self) -> TerminalLifecycle {
        self.lifecycle.clone()
    }

    pub fn process_info(&self) -> TerminalProcessInfo {
        self.process.info.clone()
    }

    pub fn launch_shell(&self) -> &crate::ShellInfo {
        &self.launch_shell
    }

    pub fn shell_integration_launch_state(&self) -> TerminalCwdIntegrationLaunchState {
        self.shell_integration_launch_state
    }

    pub fn buffer_line_count(&self) -> usize {
        // Line-count consumers do not need an immutable cell snapshot. Reading the emulator's
        // geometry avoids copying the full scrollback for hidden or detached local sessions.
        self.display_term().lock().total_lines()
    }

    pub fn process_info_probe(&self) -> Option<TerminalProcessProbe> {
        self.lifecycle
            .is_running()
            .then(|| self.process.probe())
            .flatten()
    }

    pub fn apply_process_info(&mut self, info: TerminalProcessInfo) -> bool {
        self.retire_program(false);
        self.process.apply_probe_result(info)
    }

    pub fn refresh_process_info(&mut self) {
        if self.lifecycle.is_running() {
            self.process.refresh();
        }
    }

    pub fn terminate_active_task(&mut self) -> Result<()> {
        if self.tmux_display.is_active() {
            return self.write_input(b"\x03");
        }
        self.signal_active_task(TerminalSignal::Terminate)
    }

    pub fn kill_active_task(&mut self) -> Result<()> {
        if self.tmux_display.is_active() {
            return self.write_input(b"\x03");
        }
        self.signal_active_task(TerminalSignal::Kill)
    }

    fn signal_active_task(&mut self, signal: TerminalSignal) -> Result<()> {
        if self.shell_channel_owned() {
            anyhow::bail!("Terminal is owned by an IDE");
        }
        self.refresh_process_info();
        let foreground_group = self.process.info.foreground_process_group_id;
        let shell_pid = self.process.info.shell_pid;
        if foreground_group.is_none() || foreground_group == shell_pid {
            anyhow::bail!("no foreground terminal task is active");
        }

        signal_process_group(foreground_group, signal)
    }

    pub fn paste_text(&mut self, text: &str) -> Result<()> {
        let bytes = self
            .input_encoder
            .encode_paste(text, self.mode().contains(TermMode::BRACKETED_PASTE));
        self.write_transport_bytes(Cow::Owned(bytes), false)
    }

    pub(crate) fn maintenance_mode(&self) -> TermMode {
        if self.tmux_display.is_active() { return self.mode(); }
        TermMode::from_bits_retain(self.published_mode.load(std::sync::atomic::Ordering::Acquire))
    }

    pub fn mode(&self) -> TermMode {
        let term = self.display_term();
        *term.lock().mode()
    }

    pub fn select_tmux_pane_at(&mut self, col: usize, row: usize) -> Result<bool> {
        let Some(command) = self.tmux_display.select_pane_command(col, row) else {
            return Ok(false);
        };
        self.write_control_bytes(command, None)?;
        Ok(true)
    }

    pub fn tmux_local_point(&self, col: usize, row: usize) -> (usize, usize) {
        self.tmux_display.local_point(col, row)
    }

    pub fn tmux_state(&self) -> Option<std::sync::Arc<crate::TmuxUiState>> {
        self.tmux_display.ui_state()
    }

    pub fn tmux_action(
        &mut self,
        action: crate::TmuxAction,
        audit: oxideterm_audit::AuditOperation,
    ) -> Result<bool> {
        let Some((command, reply)) = self.tmux_display.action_command_with_audit(&action, audit)
        else {
            return Ok(false);
        };
        self.write_control_bytes(command, Some(reply))?;
        Ok(true)
    }

    pub fn tmux_separator_at(&self, col: usize, row: usize) -> Option<crate::TmuxSeparator> {
        self.tmux_display.separator_at(col, row)
    }

    pub fn resize_tmux_separator(
        &mut self,
        separator: crate::TmuxSeparator,
        delta: i32,
    ) -> Result<bool> {
        let Some(command) = self.tmux_display.resize_separator_command(separator, delta) else {
            return Ok(false);
        };
        self.write_control_bytes(command, None)?;
        Ok(true)
    }

    pub(crate) fn display_term(&self) -> Arc<FairMutex<Term<LocalEventListener>>> {
        self.tmux_display
            .term()
            .unwrap_or_else(|| self.term.clone())
    }

    pub fn set_focused(&mut self, focused: bool) -> Result<()> {
        let should_report = {
            let term = self.display_term();
            let mut term = term.lock();
            term.is_focused = focused;
            term.mode().contains(TermMode::FOCUS_IN_OUT)
        };

        if let Some(report) = focus_report_sequence(should_report, focused) {
            self.write_protocol_bytes(report)?;
        }

        Ok(())
    }

    fn handle_alacritty_event(&mut self, event: AlacEvent) -> bool {
        match event {
            AlacEvent::Title(title) => {
                self.title = Some(title.clone());
                self.pending_events.push(TerminalEvent::TitleChanged(title));
                false
            }
            AlacEvent::ResetTitle => {
                self.title = None;
                self.pending_events.push(TerminalEvent::TitleReset);
                false
            }
            AlacEvent::MimeClipboard(request) => {
                self.pending_events
                    .push(TerminalEvent::MimeClipboard(request));
                false
            }
            AlacEvent::ProgramResume(body) => {
                if let Some(resume) = self.resume.as_mut()
                    && let Some(update) = resume.receive(&body)
                {
                    self.pending_events
                        .push(TerminalEvent::SaveResume(Arc::new(update)));
                }
                false
            }
            AlacEvent::Activity(signals) => {
                self.pending_events.push(TerminalEvent::Activity(signals));
                false
            }
            AlacEvent::Notification(when) => {
                self.pending_events.push(TerminalEvent::Notification(when));
                false
            }
            AlacEvent::Bell => {
                self.pending_events.push(TerminalEvent::Bell);
                false
            }
            AlacEvent::Wakeup => {
                self.pending_events.push(TerminalEvent::Wakeup);
                true
            }
            AlacEvent::MouseCursorDirty => {
                // Scrolling and mouse-mode changes need repainting, not content invalidation.
                self.pending_events.push(TerminalEvent::Wakeup);
                false
            }
            AlacEvent::CursorBlinkingChange => {
                let blinking = self.display_term().lock().cursor_style().blinking;
                self.pending_events
                    .push(TerminalEvent::BlinkChanged(blinking));
                true
            }
            AlacEvent::PtyWriteC1(bytes) => {
                let _ = self.write_protocol_bytes(&bytes);
                false
            }
            AlacEvent::PtyWrite(text) => {
                let _ = self.write_protocol_bytes(text.as_bytes());
                false
            }
            AlacEvent::ClipboardStore(target, text) => {
                self.pending_events
                    .push(TerminalEvent::ClipboardStore(target, text));
                false
            }
            AlacEvent::ClipboardLoad(target, formatter) => {
                self.pending_events
                    .push(TerminalEvent::ClipboardLoad(target, formatter));
                false
            }
            AlacEvent::ColorSchemeRequest => {
                let _ = self.write_protocol_bytes(self.palette.color_scheme_report().as_bytes());
                false
            }
            AlacEvent::ColorBatch(batch) => {
                let response = self.palette.color_batch_reply(&batch);
                let _ = self.write_protocol_bytes(response.as_bytes());
                false
            }
            AlacEvent::ColorRequest(index, formatter) => {
                let color = self.palette.base_color(index);
                let _ = self.write_protocol_bytes(formatter(color).as_bytes());
                false
            }
            AlacEvent::TextAreaSizeRequest(formatter) => {
                let response = formatter(window_size(self.size));
                let _ = self.write_protocol_bytes(response.as_bytes());
                false
            }
            AlacEvent::ChildExit(status) => {
                self.tmux_display.reset();
                let code = status.code();
                self.audit_exit(
                    if status.success() {
                        oxideterm_audit::AuditOutcome::Succeeded
                    } else {
                        oxideterm_audit::AuditOutcome::Failed
                    },
                    code,
                );
                self.lifecycle = TerminalLifecycle::Exited(code);
                self.process.mark_exited();
                // Startup files are session-owned and can be removed as soon
                // as the shell exits, even if its closed pane remains mounted.
                self.shell_integration.take();
                self.retire_program(true);
                self.pending_events.push(TerminalEvent::ChildExited(code));
                self.join_io_thread_if_finished();
                true
            }
            AlacEvent::Exit => false,
        }
    }

    pub(crate) fn forget_resume(&mut self)->Option<crate::resume::Update>{
        self.resume.take()?.retire(true)
    }

    pub fn shutdown(&mut self) {
        self.shutdown_inner(false);
    }

    pub(crate) fn close_interactive(&mut self) {
        self.shutdown_inner(cfg!(unix));
    }

    fn shutdown_inner(&mut self, background: bool) {
        if matches!(self.lifecycle, TerminalLifecycle::Closed) {
            return;
        }
        let deferred = background && self.lifecycle.is_running();
        if self.lifecycle.is_running() {
            self.audit_exit(oxideterm_audit::AuditOutcome::Cancelled, None);
            #[cfg(unix)]
            if deferred {
                let notifier = self.notifier.0.clone();
                self.process_tree.retire(move || {
                    let _ = notifier.send(LocalGraphicsMsg::Shutdown);
                });
            }
            if !deferred { self.process_tree.terminate(); }
        }
        // An exited child can still have a reader draining its recorded tail.
        if !deferred { let _ = self.notifier.0.send(LocalGraphicsMsg::Shutdown); }
        self.detach_io_thread();

        self.lifecycle = TerminalLifecycle::Closed;
        self.tmux_display.reset();
        self.process.mark_exited();
        self.shell_integration.take();
    }

    fn audit_exit(&mut self, outcome: oxideterm_audit::AuditOutcome, exit_code: Option<i32>) {
        if let Some(context) = self.audit.take() {
            let operation = oxideterm_audit::AuditOperation::in_context(
                Some(&context),
                oxideterm_audit::AuditCategory::Connection,
                "local_terminal_exit",
                None,
            );
            operation.finish(
                outcome,
                if exit_code.is_some() {
                    oxideterm_audit::AuditEvidence::ExitCode
                } else {
                    oxideterm_audit::AuditEvidence::Lifecycle
                },
                exit_code,
                None,
            );
        }
    }

    fn join_io_thread_if_finished(&mut self) {
        // Child exit does not mean its recording tail has finished. Pane event
        // handling must never wait for disk capacity while reaping this thread.
        if self
            .io_thread
            .as_ref()
            .is_none_or(|thread| !thread.is_finished())
        {
            return;
        }
        if let Some(io_thread) = self.io_thread.take() {
            if let Err(error) = io_thread.join() {
                tracing::debug!(
                    ?error,
                    "terminal graphics event loop thread panicked during shutdown"
                );
            }
        }
    }

    fn detach_io_thread(&mut self) {
        let _ = self.io_thread.take();
    }

    pub fn resize(&mut self, cols: usize, rows: usize) -> Result<()> {
        self.apply_resize(TerminalResize::new(
            cols,
            rows,
            self.size.cell_width,
            self.size.cell_height,
        ))
    }

    pub fn resize_with_cell_size(
        &mut self,
        cols: usize,
        rows: usize,
        cell_width: u16,
        cell_height: u16,
    ) -> Result<()> {
        self.apply_resize(TerminalResize::new(cols, rows, cell_width, cell_height))
    }

    fn apply_resize(&mut self, resize: TerminalResize) -> Result<()> {
        let next = TerminalSize {
            cols: resize.cols,
            rows: resize.rows,
            cell_width: resize.cell_width,
            cell_height: resize.cell_height,
        };

        if next.cols == self.size.cols
            && next.rows == self.size.rows
            && next.cell_width == self.size.cell_width
            && next.cell_height == self.size.cell_height
            && !self.resize_pending()
        {
            return Ok(());
        }

        if self.resize_pending() || next.cols != self.size.cols || next.rows != self.size.rows {
            self.term.lock().resize(next);
        }
        self.notifier.on_resize(window_size(next));
        if let Some(command) = self.tmux_display.resize_command(next.cols, next.rows) {
            self.write_control_bytes(command, None)?;
        }
        self.size = next;
        Ok(())
    }

    fn resize_pending(&self) -> bool {
        self.resize_completed
            .load(std::sync::atomic::Ordering::Acquire)
            != self.resize_requested
    }

    fn request_resize(&mut self, resize: TerminalResize) -> Result<()> {
        let next = TerminalSize {
            cols: resize.cols,
            rows: resize.rows,
            cell_width: resize.cell_width,
            cell_height: resize.cell_height,
        };
        let sequence = self.resize_requested.wrapping_add(1);
        self.notifier
            .0
            .send(crate::local_graphics_event_loop::LocalGraphicsMsg::Resize(
                window_size(next),
                Some(resize),
                Some((sequence, self.resize_completed.clone())),
            ))?;
        self.resize_requested = sequence;
        self.size = next;
        if let Some(command) = self.tmux_display.resize_command(next.cols, next.rows) {
            self.write_control_bytes(command, None)?;
        }
        Ok(())
    }

    pub fn scroll_lines(&mut self, delta: i32) {
        if delta != 0 {
            self.display_term()
                .lock()
                .scroll_display(Scroll::Delta(delta));
        }
    }

    pub fn scroll_lines_snapshot_incremental(
        &mut self,
        delta: i32,
        previous: &TerminalSnapshot,
    ) -> TerminalSnapshot {
        if self.tmux_display.is_active() {
            self.scroll_lines(delta);
            if let Some(snapshot) = self.tmux_display.snapshot(self.size, Some(previous)) {
                return snapshot;
            }
        }
        let term = self.display_term();
        let mut term = term.lock();
        scroll_snapshot_from_term(
            &mut term,
            self.size,
            &self.graphics,
            &self.palette,
            delta,
            previous,
        )
    }

    pub fn page_up(&mut self) {
        self.display_term().lock().scroll_display(Scroll::PageUp);
    }

    pub fn page_down(&mut self) {
        self.display_term().lock().scroll_display(Scroll::PageDown);
    }

    pub fn scroll_to_top(&mut self) {
        self.display_term().lock().scroll_display(Scroll::Top);
    }

    pub fn scroll_to_bottom(&mut self) {
        self.display_term().lock().scroll_display(Scroll::Bottom);
    }

    pub fn scroll_to_display_offset(&mut self, offset: usize) {
        let term = self.display_term();
        let mut term = term.lock();
        let max_offset = term.total_lines().saturating_sub(term.screen_lines());
        let target = offset.min(max_offset);
        let current = term.grid().display_offset();
        let delta = target as i32 - current as i32;
        if delta != 0 {
            term.scroll_display(Scroll::Delta(delta));
        }
    }

    pub fn retained_grid_bounds(&self) -> TerminalRetainedBounds {
        retained_grid_bounds_from_term(&self.display_term().lock())
    }

    pub fn extract_grid_text(&self, request: GridTextExtractRequest) -> GridTextExtractResult {
        extract_grid_text_from_term(&self.display_term().lock(), request)
    }

    pub fn search_matches(&self, query: &str) -> Vec<TerminalSearchMatch> {
        let term = self.display_term();
        let term = term.lock();
        search_matches_from_term(&term, self.size.cols, query)
    }

    pub fn set_selection(&self, selection: Option<crate::TerminalSelectionRange>) {
        crate::selection::set_term_selection(&mut self.display_term().lock(), selection);
    }

    pub fn selection(&self) -> Option<crate::TerminalSelectionRange> {
        crate::selection::term_selection(&self.display_term().lock())
    }

    pub fn search_source(&self) -> TerminalSearchSource {
        TerminalSearchSource::new(self.display_term(), self.size.cols)
    }

    /// Best-effort non-blocking estimate of outer grid, graphics, and tmux pane memory.
    pub fn try_memory_bytes_into(
        &self,
        seen_image_buffers: &mut std::collections::HashSet<usize>,
    ) -> Option<usize> {
        let grid_bytes = self.term.try_lock_unfair()?.memory_bytes();
        let tmux_bytes = self
            .tmux_display
            .try_memory_bytes_into(seen_image_buffers)?;
        Some(
            grid_bytes
                .saturating_add(self.graphics.memory_bytes_into(seen_image_buffers))
                .saturating_add(tmux_bytes),
        )
    }

    pub fn clear_buffer(&mut self) {
        let _ = self.clear_buffer_for_shell();
    }

    pub(crate) fn clear_buffer_for_shell(&mut self) -> Option<u64> {
        if let Some(target) = self.tmux_display.clear_target() {
            target.clear_buffer();
            return target.shell_id;
        }
        let term = self.term.clone();
        let mut term = term.lock();
        crate::session::clear_terminal_buffer(&mut term);
        self.graphics.clear();
        Some(0)
    }

    pub fn snapshot(&self) -> TerminalSnapshot {
        if let Some(snapshot) = self.tmux_display.snapshot(self.size, None) {
            return snapshot;
        }
        let term = self.display_term();
        let term = term.lock();
        snapshot_from_term(&term, self.size, &self.graphics, &self.palette)
    }

    /// Full snapshot that also clears grid damage under the same term lock, so
    /// the result can be installed as a pane baseline without leaving stale
    /// scroll damage that would re-shift an already scrolled previous snapshot.
    pub fn snapshot_consuming_damage(&self) -> TerminalSnapshot {
        if let Some(snapshot) = self.tmux_display.snapshot(self.size, None) {
            return snapshot;
        }
        let term = self.display_term();
        let mut term = term.lock();
        oxideterm_terminal_emulator::convert::snapshot_consuming_damage(&mut term, self.size, &self.graphics, &self.palette)
    }

    pub fn snapshot_incremental(&self, previous: &TerminalSnapshot) -> TerminalSnapshot {
        if let Some(snapshot) = self.tmux_display.snapshot(self.size, Some(previous)) {
            return snapshot;
        }
        let term = self.display_term();
        let mut term = term.lock();
        incremental_snapshot_from_term(
            &mut term,
            self.size,
            &self.graphics,
            &self.palette,
            previous,
        )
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
        self.try_render_from(oxideterm_terminal_emulator::convert::SnapshotSource::Shared(previous), allow_defer)
    }

    pub(crate) fn try_render_from(
        &self,
        source: oxideterm_terminal_emulator::convert::SnapshotSource<'_>,
        allow_defer: bool,
    ) -> Option<(
        TerminalSnapshot,
        Option<crate::TerminalSelectionRange>,
        TermMode,
    )> {
        if self.resize_pending() {
            return None;
        }
        // The tmux compositor owns multiple grids and retains its existing snapshot contract.
        if self.tmux_display.is_active() {
            return Some((
                self.snapshot_incremental(source.previous()),
                self.selection(),
                self.mode(),
            ));
        }
        let mut term = if allow_defer {
            self.term.try_lock_unfair()?
        } else {
            self.term.try_lock_until(
                std::time::Instant::now() + crate::backpressure::PARSER_TURN_BUDGET,
            )?
        };
        let snapshot = oxideterm_terminal_emulator::convert::render_snapshot_from_term(
            &mut term,
            self.size,
            &self.graphics,
            &self.palette,
            source,
        );
        // Selection coordinates must describe this grid revision, without a second blocking lock.
        let selection = crate::selection::term_selection(&term);
        Some((snapshot, selection, *term.mode()))
    }

    pub fn capture_logical_viewport(
        &self,
        request: crate::LogicalViewportRequest,
    ) -> Option<crate::LogicalViewport> {
        if let Some(view) = self.tmux_display.logical_viewport(request) {
            return Some(view);
        }
        Some(oxideterm_terminal_emulator::logical_viewport::capture_logical_viewport_with_graphics(
            &self.term.lock(),
            &self.palette,
            request,
            &self.graphics,
        ))
    }

    pub(crate) fn try_fold_grid(&self, access: crate::FoldAccess<'_>) -> Option<()> {
        if self.resize_pending() || self.tmux_display.is_active() {
            return None;
        }
        let mut term = self.term.try_lock_unfair()?;
        access.visit(&mut term, self.size, &self.graphics, &self.palette);
        Some(())
    }

    pub fn snapshot_with_display_offset(
        &self,
        display_offset: usize,
        rows: usize,
        previous: Option<&TerminalSnapshot>,
    ) -> TerminalSnapshot {
        let requested_size = TerminalSize { rows, ..self.size };
        if let Some(snapshot) = self.tmux_display.snapshot(requested_size, None) {
            return snapshot;
        }
        let term = self.display_term();
        let term = term.lock();
        snapshot_from_term_with_display_offset(
            &term,
            self.size,
            &self.graphics,
            &self.palette,
            display_offset,
            rows,
            previous,
        )
    }
}

#[cfg(target_os = "windows")]
fn windows_shell_pid(pty: &tty::Pty) -> Option<u32> {
    let handle = windows::Win32::Foundation::HANDLE(pty.child_watcher().raw_handle());
    let pid = unsafe { windows::Win32::System::Threading::GetProcessId(handle) };
    (pid != 0).then_some(pid)
}

#[cfg(test)]
mod incremental_snapshot_tests {
    use oxideterm_terminal_engine::TerminalParser;

    use super::*;

    #[test]
    fn scroll_snapshot_preserves_redraws_received_after_the_previous_frame() {
        for delta in [0, 1] {
            let mut terminal =
                crate::TerminalSession::recording_playback(40, 6, Default::default(), 100);
            terminal.feed_recording_output(
                b"old0\r\nold1\r\nold2\r\nold3\r\nold4\r\nold5\r\nold6\r\nold7\r\n",
            );
            let previous = terminal.snapshot();
            let previous = terminal.snapshot_incremental(&previous);
            // A shell redraw can reach the parser before the UI processes its wakeup.
            terminal.feed_recording_output(b"\x1b[H\x1b[Jprompt> ");
            let scrolled = terminal.scroll_lines_snapshot_incremental(delta, &previous);
            let current = terminal.scroll_lines_snapshot_incremental(-delta, &scrolled);
            for snapshot in [&current, &terminal.snapshot_incremental(&current)] {
                assert_eq!(
                    snapshot
                        .lines
                        .iter()
                        .map(|row| row.text().trim_end().to_string())
                        .collect::<Vec<_>>(),
                    ["prompt>", "", "", "", "", ""],
                    "scroll delta {delta}",
                );
                assert_eq!((snapshot.cursor_row, snapshot.cursor_col), (0, 8));
            }
        }
    }

    #[test]
    fn search_source_always_matches_hard_breaks_in_literal_and_regex_queries() {
        let size = TerminalSize {
            cols: 8,
            rows: 40,
            cell_width: 0,
            cell_height: 0,
        };
        let (listener, _events) = local_event_channel();
        let term = Arc::new(FairMutex::new(Term::new(
            Config::default(),
            &size,
            listener,
        )));
        let mut parser = TerminalParser::new();
        {
            let mut term = term.lock();
            // Place a wrapped line and a hard break across the search lock chunk boundary.
            parser.advance(&mut *term, "\r\n".repeat(30).as_bytes());
            parser.advance(&mut *term, b"123456Foo\r\nbar");
        }
        let source = TerminalSearchSource::new(term, size.cols);
        let options = crate::TerminalSearchOptions {
            case_sensitive: false,
            regex: true,
        };
        let hits = source.search_matches_with_options(r"foo\nbar", options, &|| false);
        assert_eq!(
            hits.iter()
                .map(|hit| hit
                    .ranges
                    .iter()
                    .map(|range| (range.line, range.start_col, range.end_col))
                    .collect::<Vec<_>>())
                .collect::<Vec<_>>(),
            vec![vec![(30, 6, 8), (31, 0, 1), (32, 0, 3)]]
        );
        assert_eq!(source.search_matches("Foo\nbar", &|| false), hits);
        assert_eq!(
            source.search_matches_with_options(r"foo\nbar", options, &|| true),
            vec![]
        );
    }

    #[test]
    fn search_source_preserves_written_spaces_and_unicode_cell_widths() {
        let size = TerminalSize {
            cols: 12,
            rows: 4,
            cell_width: 0,
            cell_height: 0,
        };
        let (listener, _events) = local_event_channel();
        let term = Arc::new(FairMutex::new(Term::new(
            Config::default(),
            &size,
            listener,
        )));
        TerminalParser::new().advance(
            &mut *term.lock(),
            "a中文be\u{301}\r\nfoo \r\nbar".as_bytes(),
        );
        let source = TerminalSearchSource::new(term, size.cols);
        for (query, expected) in [
            ("中", vec![(0, 1, 3)]),
            ("中文", vec![(0, 1, 5)]),
            ("文b", vec![(0, 3, 6)]),
            ("\u{301}", vec![(0, 6, 7)]),
            ("foo ", vec![(1, 0, 4)]),
            ("foo \nbar", vec![(1, 0, 4), (2, 0, 3)]),
        ] {
            for regex in [false, true] {
                let hits = source.search_matches_with_options(
                    query,
                    crate::TerminalSearchOptions {
                        regex,
                        ..Default::default()
                    },
                    &|| false,
                );
                assert_eq!(
                    hits.iter()
                        .flat_map(|hit| hit.ranges.iter())
                        .map(|range| (range.line, range.start_col, range.end_col))
                        .collect::<Vec<_>>(),
                    expected,
                    "query={query:?}, regex={regex}"
                );
            }
        }
        let spanning = source.search_matches_with_options(
            r"(?s)中文.*bar",
            crate::TerminalSearchOptions {
                regex: true,
                ..Default::default()
            },
            &|| false,
        );
        assert_eq!(
            spanning
                .iter()
                .flat_map(|hit| &hit.ranges)
                .map(|range| (range.line, range.start_col, range.end_col))
                .collect::<Vec<_>>(),
            vec![(0, 1, 7), (1, 0, 4), (2, 0, 3)]
        );
    }

    #[test]
    fn search_results_follow_surviving_rows_and_reject_overwritten_matches() {
        let size = TerminalSize {
            cols: 12,
            rows: 3,
            cell_width: 0,
            cell_height: 0,
        };
        let (listener, _events) = local_event_channel();
        let term = Arc::new(FairMutex::new(Term::new(
            Config::default(),
            &size,
            listener,
        )));
        let mut parser = TerminalParser::new();
        parser.advance(&mut *term.lock(), b"hit one\r\nhit two\r\ntail");
        let source = TerminalSearchSource::new(term.clone(), size.cols);
        let query = crate::TerminalSearchQuery::new("hit", Default::default()).unwrap();
        let result = source.search(&query, &|| false);
        let cross_line =
            crate::TerminalSearchQuery::new("hit one\nhit two", Default::default()).unwrap();
        let cross_line_result = source.search(&cross_line, &|| false);
        let anchored = crate::TerminalSearchQuery::new(
            r"tail\z",
            crate::TerminalSearchOptions {
                regex: true,
                ..Default::default()
            },
        )
        .unwrap();
        let anchored_result = source.search(&anchored, &|| false);
        parser.advance(&mut *term.lock(), b"\r\nextra\x1b[1;1Hchanged");
        assert_eq!(
            source
                .resolve_search_result(result)
                .iter()
                .map(|hit| (hit.line, hit.start_col, hit.end_col))
                .collect::<Vec<_>>(),
            vec![(-1, 0, 3)]
        );
        assert_eq!(source.resolve_search_result(cross_line_result), vec![]);
        assert_eq!(source.resolve_search_result(anchored_result), vec![]);
        let rewritten = crate::TerminalSearchQuery::new("extra", Default::default()).unwrap();
        let rewritten_result = source.search(&rewritten, &|| false);
        parser.advance(
            &mut *term.lock(),
            b"\x1b[3;1H\x1b[2Kgone\r\nnext\r\nlast\r\nend",
        );
        assert_eq!(source.resolve_search_result(rewritten_result), vec![]);
    }

    #[test]
    fn search_source_honors_cancellation_and_finds_completed_work() {
        let size = TerminalSize {
            cols: 16,
            rows: 3,
            cell_width: 0,
            cell_height: 0,
        };
        let (listener, _events) = local_event_channel();
        let term = Arc::new(FairMutex::new(Term::new(
            Config::default(),
            &size,
            listener,
        )));
        let mut parser = TerminalParser::new();
        {
            let mut term = term.lock();
            parser.advance(&mut *term, b"prefix needle suffix");
        }
        let source = TerminalSearchSource::new(term, size.cols);

        assert!(source.search_matches("needle", &|| true).is_empty());
        assert_eq!(source.search_matches("needle", &|| false).len(), 1);
    }
}
