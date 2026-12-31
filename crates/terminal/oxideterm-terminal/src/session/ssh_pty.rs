const SSH_OUTPUT_PARSE_SLICE_BYTES: usize = 4 * 1024;
const SSH_OUTPUT_BULK_SLICE_BYTES: usize = 16 * SSH_OUTPUT_PARSE_SLICE_BYTES;

struct PendingSshOutput {
    chunk: SshOutputChunk,
    consumed_bytes: usize,
}

impl PendingSshOutput {
    fn new(chunk: SshOutputChunk) -> Self {
        Self {
            chunk,
            consumed_bytes: 0,
        }
    }

    fn remaining_len(&self) -> usize {
        self.chunk.len().saturating_sub(self.consumed_bytes)
    }
}

pub(crate) struct SshPtyCore {
    audit: Option<oxideterm_audit::AuditContext>,
    config: SshSessionConfig,
    parser_state: SshParser,
    activity: crate::activity::TerminalActivitySender,
    lifecycle: TerminalLifecycle,
    runtime: Option<Arc<Runtime>>,
    connect_task: Option<tokio::task::JoinHandle<()>>,
    consumed_sequence: u64,
    worker_control_pending: bool,
    last_parse_completed: Option<Instant>,
    connect_rx: Receiver<Result<SshPtyHandle, String>>,
    handle: Option<SshPtyHandle>,
    layout_resize_seen: bool,
    post_connect_input_sent: bool,
    login_echo: Option<crate::login::Echo>,
    output_queue: VecDeque<PendingSshOutput>,
    output_queue_bytes: usize,
}

impl SshPtyCore {
    pub(super) fn device_reply(
        &mut self,
        bytes: zeroize::Zeroizing<Vec<u8>>,
        cancel: tokio_util::sync::CancellationToken,
        done: tokio::sync::oneshot::Sender<bool>,
    ) {
        self.parser_state.device_reply(bytes, cancel, done);
    }

    fn render_from(&self, source: oxideterm_terminal_emulator::convert::SnapshotSource<'_>) -> TerminalSnapshot {
        let size = TerminalSize {
            cols: self.parser_state.resize.cols,
            rows: self.parser_state.resize.rows,
            cell_width: self.parser_state.resize.cell_width,
            cell_height: self.parser_state.resize.cell_height,
        };
        if let Some(snapshot) = self
            .parser_state
            .tmux_display
            .snapshot(size, Some(source.previous()))
        {
            return snapshot;
        }
        let term = self.parser_state.display_term();
        let mut term = term.lock();
        oxideterm_terminal_emulator::convert::render_snapshot_from_term(
            &mut term,
            size,
            &self.parser_state.graphics,
            &self.parser_state.palette,
            source,
        )
    }

    pub fn new(
        config: SshSessionConfig,
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
    ) -> Self {
        Self::new_inner(
            config,
            None,
            cols,
            rows,
            graphics_options,
            encoding,
            scrollback_lines,
            true,
        )
    }

    pub(crate) fn new_with_audit(
        config: SshSessionConfig,
        audit: Option<oxideterm_audit::AuditContext>,
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
    ) -> Self {
        Self::new_inner(
            config,
            audit,
            cols,
            rows,
            graphics_options,
            encoding,
            scrollback_lines,
            true,
        )
    }

    #[cfg(test)]
    pub(crate) fn new_disconnected_for_test(
        config: SshSessionConfig,
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
    ) -> Self {
        // State-only tests must not create a runtime or attempt a network connection.
        Self::new_inner(
            config,
            None,
            cols,
            rows,
            graphics_options,
            encoding,
            scrollback_lines,
            false,
        )
    }

    fn new_inner(
        mut config: SshSessionConfig,
        audit: Option<oxideterm_audit::AuditContext>,
        cols: usize,
        rows: usize,
        graphics_options: GraphicsOptions,
        encoding: TerminalEncoding,
        scrollback_lines: usize,
        start_connection: bool,
    ) -> Self {
        let audit = audit.or_else(|| config.audit_context());
        let resize = TerminalResize::new(cols, rows, 0, 0);
        let (parser_state, activity) = SshParser::new(
            &config,
            resize,
            graphics_options,
            encoding,
            scrollback_lines,
        );
        parser_state.term.lock().set_terminal_name(config.term_type.as_deref());

        // GPUI owns a backend runtime for SSH-adjacent work; standalone
        // terminal sessions keep this fallback runtime alive for compatibility.
        let runtime = if start_connection {
            config
                .runtime
                .take()
                .or_else(ssh_worker::standalone_runtime)
        } else {
            None
        };
        let (connect_tx, connect_rx) = unbounded();
        drop(connect_tx);
        let mut core = Self {
            audit,
            parser_state,
            config,
            activity,
            lifecycle: TerminalLifecycle::Running,
            runtime,
            connect_task: None,
            consumed_sequence: 0,
            worker_control_pending: false,
            last_parse_completed: None,
            connect_rx,
            handle: None,
            layout_resize_seen: false,
            post_connect_input_sent: false,
            login_echo: None,
            output_queue: VecDeque::new(),
            output_queue_bytes: 0,
        };
        if start_connection {
            core.start_connection();
        }
        core
    }

    fn start_connection(&mut self) {
        let previous_task = self.connect_task.take();
        if let Some(task) = &previous_task {
            task.abort();
        }
        let config = &mut self.config;
        let resize = self.parser_state.resize;
        let activity = self.activity.clone();
        let runtime_handle = self
            .runtime
            .as_ref()
            .map(|runtime| runtime.handle().clone());
        let connect_audit = self.audit.clone();
        let mut connect_task = None;
        let (connect_tx, connect_rx) = unbounded();
        if let Some(runtime_handle) = runtime_handle {
            let term_type = config.term_type.clone();
            let connection = config.connection.take();
            let registry = config.registry.take();
            let admission = config.route_lease.take();
            let pending_route = config.pending_route.take();
            let consumer = config.consumer.take();
            let prompt_handler = config.prompt_handler.take();
            let managed_key_resolver = config.managed_key_resolver.take();
            let (cols, rows) = if config.defer_pty_until_resize() {
                (0, 0)
            } else {
                (resize.cols as u32, resize.rows as u32)
            };
            let connect_activity = activity;
            connect_task = Some(runtime_handle.spawn(async move {
                // A cancelled startup must release its consumer before the next acquire.
                if let Some(task) = previous_task {
                    let _ = task.await;
                }
                let result = async {
                let admission = match (admission, pending_route, registry.as_ref()) {
                    (None, Some(id), Some(registry)) => {
                        let admitted = registry.admit_terminal(&id)
                            .ok_or(oxideterm_ssh::SshTransportError::CommandChannelUnavailable)?;
                        Some(admitted)
                    }
                    (admission, _, _) => admission,
                };
                match connection {
                    Some(SshSessionConnection::New(mut ssh_config)) => {
                        ssh_config.cols = cols;
                        ssh_config.rows = rows;
                        let mut client = SshTransportClient::new(ssh_config).with_terminal_type(term_type)
                            .with_audit_context(connect_audit.clone());
                        if let Some(prompt_handler) = prompt_handler {
                            client = client.with_prompt_handler(prompt_handler);
                        }
                        if let Some(resolver) = managed_key_resolver {
                            client = client.with_managed_key_resolver(resolver);
                        }
                        match (registry, consumer) {
                            (Some(registry), Some(consumer)) => {
                                client.connect_shell_with_registry(registry, consumer).await
                            }
                            _ => client.connect_shell().await,
                        }
                    }
                    Some(SshSessionConnection::Existing {
                        connection_id,
                        x11_forwarding_override,
                    }) => {
                        match (registry, consumer) {
                            (Some(registry), Some(consumer)) => SshTransportClient::connect_terminal_channel(registry,connection_id,consumer,(cols,rows),x11_forwarding_override,admission,term_type).await,
                            _ => Err(oxideterm_ssh::SshTransportError::ConnectionFailed(
                                "existing SSH terminal requires a connection registry".to_string(),
                            )),
                        }
                    }
                    Some(SshSessionConnection::Dedicated {
                        mut config,
                        parent_connection_id,
                    }) => {
                        config.cols = cols;
                        config.rows = rows;
                        let mut client = SshTransportClient::new(config).with_terminal_type(term_type)
                            .with_audit_context(connect_audit.clone());
                        if let Some(prompt_handler) = prompt_handler {
                            client = client.with_prompt_handler(prompt_handler);
                        }
                        if let Some(resolver) = managed_key_resolver {
                            client = client.with_managed_key_resolver(resolver);
                        }
                        match (registry, consumer) {
                            (Some(registry), Some(consumer)) => {
                                match admission {
                                    Some(admission) => client.connect_admitted_dedicated_terminal(
                                        registry, consumer, parent_connection_id, admission,
                                    ).await,
                                    None => client.connect_shell_with_dedicated_registry(
                                        registry, consumer, parent_connection_id,
                                    ).await,
                                }
                            }
                            _ => Err(oxideterm_ssh::SshTransportError::ConnectionFailed(
                                "dedicated SSH terminal requires a connection registry".to_string(),
                            )),
                        }
                    }
                    None => Err(oxideterm_ssh::SshTransportError::ConnectionFailed(
                        "SSH terminal connection ownership was already transferred".to_string(),
                    )),
                }
                }.await.map_err(|error| error.to_string());
                let _ = connect_tx.send(result);
                connect_activity.notify();
            }));
        } else {
            let _ = connect_tx.send(Err("failed to initialize SSH runtime".to_string()));
            activity.notify();
        }

        self.connect_task = connect_task;
        self.connect_rx = connect_rx;
    }

    fn reconnect(&mut self, mut config: SshSessionConfig) -> Result<()> {
        self.cancel_login();
        self.login_echo = None;
        // Retire this channel's lease before reacquiring the same consumer identity.
        // The node and any SFTP/forwarding consumers retain their own transport owners.
        self.handle.take();
        self.parser_state.restart_transport(config.trzsz_policy());
        self.parser_state.term.lock().set_terminal_name(config.term_type.as_deref());
        self.output_queue.clear();
        self.output_queue_bytes = 0;
        self.consumed_sequence = 0;
        self.last_parse_completed = None;
        self.post_connect_input_sent = false;
        self.runtime = config.runtime.take().or_else(|| self.runtime.take());
        self.config = config;
        self.lifecycle = TerminalLifecycle::Running;
        self.parser_state
            .pending_events
            .push(TerminalEvent::SessionRestarted);
        self.start_connection();
        self.activity.notify();
        Ok(())
    }

    fn title_text(&self) -> String {
        format!("{}@{}", self.config.username(), self.config.host())
    }

    fn process_connect_result(&mut self) -> bool {
        let Ok(result) = self.connect_rx.try_recv() else {
            return false;
        };

        match result {
            Ok(mut handle) => {
                // The established transport supplies the recording identity; keep this pane's consumer ID.
                let mut audit = handle.audit_context().or_else(|| self.audit.clone());
                if let Some(context) = &mut audit {
                    context.consumer_id = self
                        .audit
                        .as_ref()
                        .and_then(|owner| owner.consumer_id.clone());
                }
                self.audit = audit;
                self.parser_state.set_recording_context(self.audit.as_ref());
                let activity = self.activity.clone();
                handle
                    .output_rx
                    .set_activity_callback(Arc::new(move || activity.notify()));
                let auth_banner_prelude = handle.take_auth_banner_prelude();
                self.parser_state.command_tx = Some(handle.command_tx.clone());
                self.handle = Some(handle);
                if !self.waiting_for_deferred_pty_resize() {
                    let _ = self.send_command(SshTransportCommand::Resize {
                        cols: self.parser_state.resize.cols as u16,
                        rows: self.parser_state.resize.rows as u16,
                    });
                }
                if !auth_banner_prelude.is_empty() {
                    // Tauri prepends SSH authentication banners when the first
                    // visible terminal becomes ready; consume them before any
                    // post-connect input so the login notice keeps that order.
                    self.parser_state
                        .feed_transport_output(&auth_banner_prelude);
                }
                self.maybe_send_post_connect_input();
                self.parser_state.title = Some(self.title_text());
                self.parser_state
                    .pending_events
                    .push(TerminalEvent::TitleChanged(self.title_text()));
                true
            }
            Err(error) => {
                self.lifecycle = TerminalLifecycle::Exited(None);
                self.parser_state.finish_transport();
                if let Some(stage) = oxideterm_ssh::SshFailureDiagnostic::shell_stage(&error) {
                    self.parser_state
                        .pending_events
                        .push(TerminalEvent::SshShellFailed(stage));
                }
                self.parser_state.feed_utf8_terminal_output(
                    format!("\r\nSSH connection failed: {error}\r\n").as_bytes(),
                );
                self.parser_state
                    .pending_events
                    .push(TerminalEvent::StartupFailed);
                true
            }
        }
    }

    fn waiting_for_deferred_pty_resize(&self) -> bool {
        self.config.defer_pty_until_resize() && !self.layout_resize_seen
    }

    fn maybe_send_post_connect_input(&mut self) {
        if self.post_connect_input_sent
            || self.handle.is_none()
            || self.waiting_for_deferred_pty_resize()
        {
            return;
        }

        self.post_connect_input_sent = true;
        if !self.allows_shell_automation() {
            return;
        }
        if let Some(plan) = self.config.login_actions.take() {
            self.parser_state.login = Some(crate::login::Run::start(
                plan,
                self.activity.clone(),
                &mut self.parser_state.pending_events,
            ));
            return;
        }
        self.send_startup_input();
    }

    fn send_startup_input(&mut self) {
        match self.config.post_connect_input() {
            Ok(Some(payload)) => {
                let _ = self.send_command(SshTransportCommand::Data(payload));
            }
            Ok(None) => {}
            Err(error) => {
                self.parser_state
                    .feed_utf8_terminal_output(format!("\r\n{error}\r\n").as_bytes());
            }
        }
    }

    pub(super) fn cancel_login(&mut self) {
        if self.config.login_actions.take().is_some() {
            self.post_connect_input_sent = true;
        }
        if self.parser_state.login.take().is_some() {
            self.parser_state
                .pending_events
                .push(TerminalEvent::LoginAction(None));
        }
    }

    fn poll_login(&mut self) {
        use crate::login::Poll;
        if self.parser_state.login.is_none() {
            return;
        }
        if !self.lifecycle.is_running()
            || !self.allows_shell_automation()
            || self.parser_state.shell_channel_active()
            || self.parser_state.tmux_display.is_active()
        {
            self.cancel_login();
            return;
        }
        let Some(handle) = &self.handle else {
            self.cancel_login();
            return;
        };
        let boundary = handle.output_rx.boundary_handle();
        let parser = &mut self.parser_state;
        let run = parser.login.as_mut().unwrap();
        match run.poll(
            self.consumed_sequence,
            boundary,
            &mut parser.input_encoder,
            &mut parser.pending_events,
        ) {
            Poll::Continue => {}
            Poll::Stop => parser.login = None,
            Poll::Complete => {
                parser.login = None;
                self.send_startup_input();
            }
            Poll::Write(command, echo) => {
                if !parser.observed_writer_available()
                    || parser
                        .command_tx
                        .as_ref()
                        .is_none_or(|tx| tx.try_send(command).is_err())
                {
                    if let Some(run) = parser.login.take() {
                        run.fail(&mut parser.pending_events);
                    }
                } else {
                    self.login_echo = echo;
                }
            }
        }
    }

    fn allows_shell_automation(&self) -> bool {
        self.handle.as_ref().is_some_and(|pty| {
            pty.ssh_connection_handle()
                .is_none_or(|connection| connection.allows_target_operations())
        })
    }

    fn acquire_ide_shell_channel(&mut self) -> Result<crate::ShellChannel> {
        if !self.allows_shell_automation()
            || self
                .handle
                .as_ref()
                .and_then(SshPtyHandle::ssh_connection_handle)
                .is_some_and(|connection| !connection.allows_additional_channels())
        {
            return Err(oxideterm_ssh::SshTransportError::CommandChannelUnavailable.into());
        }
        self.parser_state.acquire_shell_channel()
    }

    fn drain_transport_output(&mut self) -> TerminalDrainReport {
        self.drain_transport_output_with_budget(TerminalDrainBudget::unlimited())
    }

    fn drain_transport_output_with_budget(
        &mut self,
        budget: TerminalDrainBudget,
    ) -> TerminalDrainReport {
        let started = Instant::now();
        self.poll_login();
        if self
            .login_echo
            .as_ref()
            .is_some_and(|echo| Instant::now() >= echo.deadline)
        {
            self.login_echo = None;
        }
        let mut report = TerminalDrainReport::default();
        if let Some(status) = self
            .handle
            .as_ref()
            .and_then(SshPtyHandle::take_x11_forwarding_status)
        {
            self.parser_state
                .pending_events
                .push(TerminalEvent::X11ForwardingStatus(status));
            report.mark_changed();
        }
        loop {
            // The parser has already consumed this suffix. Retry persistence
            // before reading more transport bytes or marking EOF as complete.
            if !self.parser_state.flush_recording() {
                break;
            }
            if budget.time_exhausted(started)
                || report.drained_bytes >= budget.max_bytes
                || report.events_drained >= budget.max_events
            {
                report.budget_exhausted = !self.output_queue.is_empty()
                    || self
                        .handle
                        .as_ref()
                        .is_some_and(|handle| !handle.output_rx.is_empty());
                break;
            }

            if let Some(mut output) = self.output_queue.pop_front() {
                // The writer may have completed between the initial poll and
                // receiving the next prompt. Arm its step before parsing it.
                if self.parser_state.login.is_some() && output.consumed_bytes == 0 {
                    self.poll_login();
                }
                let remaining_budget = budget.max_bytes.saturating_sub(report.drained_bytes);
                // Never wait for another packet or cross a transport sequence boundary.
                // Small packets and transfers retain the interactive backpressure bound.
                let available = output.remaining_len().min(remaining_budget);
                let slice_len = if available >= 2 * SSH_OUTPUT_PARSE_SLICE_BYTES
                    && self.parser_state.can_parse_bulk_output()
                {
                    available.min(SSH_OUTPUT_BULK_SLICE_BYTES)
                } else {
                    available.min(SSH_OUTPUT_PARSE_SLICE_BYTES)
                };
                let slice_end = output.consumed_bytes.saturating_add(slice_len);
                report.events_drained += 1;
                let processing_started = budget.collect_performance_metrics.then(Instant::now);
                let bytes = &output.chunk[output.consumed_bytes..slice_end];
                if let Some(echo) = &mut self.login_echo {
                    let (safe, finished) = echo.filter(bytes);
                    if finished {
                        self.login_echo = None;
                    }
                    if !safe.is_empty() {
                        self.parser_state.feed_transport_output(&safe);
                    }
                } else {
                    self.parser_state.feed_transport_output(bytes);
                }
                let completed = Instant::now();
                self.last_parse_completed = Some(completed);
                report.record_data_chunk(
                    slice_len,
                    processing_started
                        .map_or(Duration::ZERO, |started| completed.duration_since(started)),
                );
                output.consumed_bytes = slice_end;
                self.output_queue_bytes = self.output_queue_bytes.saturating_sub(slice_len);
                if output.remaining_len() > 0 {
                    // Keep the transport permit and the unconsumed suffix together so
                    // backpressure and byte ordering remain unchanged across UI yields.
                    self.output_queue.push_front(output);
                } else {
                    self.consumed_sequence = output.chunk.sequence();
                    self.poll_login();
                }
                report.mark_changed();
                continue;
            }

            let result = {
                let Some(handle) = self.handle.as_mut() else {
                    break;
                };
                handle.output_rx.try_recv()
            };

            match result {
                Ok(bytes) => {
                    self.output_queue_bytes = self.output_queue_bytes.saturating_add(bytes.len());
                    self.output_queue.push_back(PendingSshOutput::new(bytes));
                }
                Err(TryRecvError::Disconnected) => {
                    if self.lifecycle.is_running() {
                        if self.parser_state.flush_buffered_modem_output(false) {
                            report.mark_changed();
                        }
                        if !self.parser_state.flush_recording() {
                            break;
                        }
                        if self
                            .handle
                            .as_ref()
                            .is_some_and(SshPtyHandle::shell_started)
                        {
                            self.parser_state.close_recording();
                        } else {
                            self.parser_state.interrupt_recording();
                        }
                        self.lifecycle = TerminalLifecycle::Exited(None);
                        self.cancel_login();
                        self.login_echo = None;
                        self.parser_state.finish_transport();
                        let event = if self
                            .handle
                            .as_ref()
                            .is_some_and(SshPtyHandle::shell_started)
                        {
                            TerminalEvent::ChildExited(None)
                        } else {
                            if let Some(stage) = self
                                .handle
                                .as_ref()
                                .and_then(SshPtyHandle::failed_shell_stage)
                            {
                                self.parser_state
                                    .pending_events
                                    .push(TerminalEvent::SshShellFailed(stage));
                            }
                            TerminalEvent::StartupFailed
                        };
                        self.parser_state.pending_events.push(event);
                        report.mark_changed();
                    }
                    break;
                }
                Err(TryRecvError::Empty) => break,
            }
        }

        report.pending_bytes = self.output_queue_bytes;
        report.drain_duration = started.elapsed();
        report
    }

    fn send_command(&mut self, command: SshTransportCommand) -> Result<()> {
        self.parser_state.send_command(command)
    }
}

impl TerminalSessionBackend for SshPtyCore {
    fn kind(&self) -> TerminalSessionKind {
        TerminalSessionKind::SshPty
    }

    fn title(&self) -> Option<String> {
        Some(
            self.parser_state
                .title
                .clone()
                .unwrap_or_else(|| self.title_text()),
        )
    }

    fn lifecycle(&self) -> TerminalLifecycle {
        self.lifecycle.clone()
    }

    fn is_interactive(&self) -> bool {
        self.lifecycle.is_running() && self.handle.is_some()
    }
    fn ssh_shell_started(&self) -> bool {
        self.lifecycle.is_running()
            && self
                .handle
                .as_ref()
                .is_some_and(SshPtyHandle::shell_started)
    }

    fn process_info(&self) -> TerminalProcessInfo {
        TerminalProcessInfo::default()
    }

    fn refresh_process_info(&mut self) {}

    fn read_pending(&mut self) -> bool {
        let mut changed = self.process_connect_result();
        changed |= self.drain_transport_output().changed;
        changed |= self
            .parser_state
            .flush_buffered_modem_output(self.lifecycle.is_running());
        changed |= self.parser_state.flush_tmux_commands();
        changed |= self.parser_state.flush_trzsz_server_writes();
        changed |= self.parser_state.flush_modem_server_writes();
        while let Ok(event) = self.parser_state.event_rx.try_recv() {
            if self.parser_state.handle_alacritty_event(event) {
                changed = true;
            }
        }
        changed
    }

    fn read_pending_with_budget(&mut self, budget: TerminalDrainBudget) -> TerminalDrainReport {
        let started = Instant::now();
        let mut report = TerminalDrainReport::default();
        if self.process_connect_result() {
            report.mark_changed();
        }
        report.combine(self.drain_transport_output_with_budget(budget));
        if self
            .parser_state
            .flush_buffered_modem_output(self.lifecycle.is_running())
        {
            report.mark_changed();
        }
        if self.parser_state.flush_tmux_commands() {
            report.mark_changed();
        }
        if self.parser_state.flush_trzsz_server_writes() {
            report.mark_changed();
        }
        if self.parser_state.flush_modem_server_writes() {
            report.mark_changed();
        }

        while report.events_drained < budget.max_events && !budget.time_exhausted(started) {
            let Ok(event) = self.parser_state.event_rx.try_recv() else {
                break;
            };
            report.events_drained += 1;
            if self.parser_state.handle_alacritty_event(event) {
                report.mark_changed();
            }
        }

        if (report.events_drained >= budget.max_events || budget.time_exhausted(started))
            && !self.parser_state.event_rx.is_empty()
        {
            report.budget_exhausted = true;
        }
        report.drain_duration = started.elapsed();
        report
    }

    fn pending_output_flush_delay(&self) -> Option<Duration> {
        self.parser_state
            .modem_consumer
            .pending_plain_output_delay()
            .into_iter()
            .chain(
                self.parser_state
                    .sync_deadline()
                    .map(|at| at.saturating_duration_since(Instant::now())),
            )
            .chain(
                self.parser_state
                    .login
                    .as_ref()
                    .map(|run| run.deadline.saturating_duration_since(Instant::now())),
            )
            .chain(
                self.login_echo
                    .as_ref()
                    .map(|echo| echo.deadline.saturating_duration_since(Instant::now())),
            )
            .min()
    }

    fn activity_receiver(&self) -> TerminalActivityReceiver {
        self.parser_state.event_rx.activity_receiver()
    }

    fn take_events(&mut self) -> Vec<TerminalEvent> {
        std::mem::take(&mut self.parser_state.pending_events)
    }

    fn shell_channel_owned(&self) -> bool {
        self.parser_state.shell_channel_active()
    }

    fn acquire_shell_channel(&mut self) -> Result<crate::ShellChannelAcquisition> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let mut result = self.acquire_ide_shell_channel();
        if let Ok(channel) = &mut result {
            channel.set_audit_context(self.audit_context());
        }
        let _ = tx.send(result);
        Ok(rx)
    }

    fn write_input(&mut self, bytes: &[u8]) -> Result<()> {
        self.cancel_login();
        self.parser_state.write_input(bytes)
    }

    fn reply_to_tmux(
        &mut self,
        origin: crate::TmuxReplyTarget,
        bytes: zeroize::Zeroizing<Vec<u8>>,
    ) -> Result<()> {
        self.parser_state.reply_to_tmux(origin, bytes)
    }

    fn write_protocol_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        self.cancel_login();
        self.parser_state.write_protocol_bytes(bytes)
    }

    fn write_text(&mut self, text: &str) -> Result<()> {
        self.cancel_login();
        self.parser_state.write_text(text)
    }

    fn paste_text(&mut self, text: &str) -> Result<()> {
        self.cancel_login();
        self.parser_state.paste_text(text)
    }

    fn set_encoding(&mut self, encoding: TerminalEncoding) {
        self.parser_state.set_encoding(encoding)
    }

    fn set_graphics_limits(&mut self, limits: crate::GraphicsLimits) {
        self.parser_state.set_graphics_limits(limits);
    }

    fn set_palette(&mut self, palette: TerminalPalette) {
        self.parser_state.set_palette(palette)
    }

    fn function_key(&self,n:u8,shift:bool,alt:bool)->Option<std::sync::Arc<zeroize::Zeroizing<Vec<u8>>>> {
        self.parser_state.display_term().lock().function_key(n,shift,alt)
    }

    fn set_legacy_keys(&mut self,keys:oxideterm_terminal_engine::attributes::LegacyKeys) {
        self.parser_state.set_legacy_keys(keys);
    }

    fn set_emulation_mode(&mut self, mode: crate::TerminalEmulationMode) {
        self.parser_state.set_emulation_mode(mode);
    }

    fn set_unicode_width_policy(&mut self, policy: crate::UnicodeWidthPolicy) {
        self.parser_state.set_unicode_width_policy(policy)
    }

    fn set_output_processor(&mut self, processor: Option<TerminalOutputProcessor>) {
        self.parser_state.set_output_processor(processor)
    }

    fn set_manual_recording(
        &mut self,
        feed: Option<oxideterm_terminal_recording::RecordingFeed>,
    ) -> Result<()> {
        self.parser_state.set_manual_recording(feed)
    }

    fn set_output_capture(&mut self, capture: crate::OutputCapture) {
        self.parser_state.set_output_capture(capture)
    }

    fn set_trigger_rules(
        &mut self,
        rules: Option<Arc<oxideterm_terminal_triggers::CompiledTriggerSet>>,
    ) {
        self.parser_state.set_trigger_rules(rules)
    }

    fn set_trzsz_policy(&mut self, policy: Option<TrzszTransferPolicy>) {
        self.parser_state.set_trzsz_policy(policy)
    }

    fn take_trzsz_transfer(&mut self) -> Option<TrzszTransfer> {
        self.parser_state.take_trzsz_transfer()
    }

    fn feed_trzsz_terminal_output(&mut self, bytes: &[u8]) {
        self.parser_state.feed_trzsz_terminal_output(bytes)
    }

    fn interrupt_trzsz_transfer(&mut self) {
        self.parser_state.interrupt_trzsz_transfer()
    }

    fn finish_trzsz_transfer(&mut self) {
        self.parser_state.finish_trzsz_transfer()
    }

    fn start_modem_transfer(
        &mut self,
        request: TerminalModemTransferRequest,
    ) -> Option<ModemTransfer> {
        self.parser_state.start_modem_transfer(request)
    }

    fn interrupt_modem_transfer(&mut self) {
        self.parser_state.interrupt_modem_transfer()
    }

    fn finish_modem_transfer(&mut self) {
        self.parser_state.finish_modem_transfer()
    }

    fn mode(&self) -> TermMode {
        self.parser_state.mode()
    }

    fn select_tmux_pane_at(&mut self, col: usize, row: usize) -> Result<bool> {
        self.parser_state.select_tmux_pane_at(col, row)
    }

    fn tmux_local_point(&self, col: usize, row: usize) -> (usize, usize) {
        self.parser_state.tmux_local_point(col, row)
    }

    fn tmux_state(&self) -> Option<std::sync::Arc<crate::TmuxUiState>> {
        self.parser_state.tmux_state()
    }

    fn tmux_action(
        &mut self,
        action: crate::TmuxAction,
        audit: oxideterm_audit::AuditOperation,
    ) -> Result<bool> {
        self.parser_state.tmux_action(action, audit)
    }

    fn tmux_separator_at(&self, col: usize, row: usize) -> Option<crate::TmuxSeparator> {
        self.parser_state.tmux_separator_at(col, row)
    }

    fn resize_tmux_separator(
        &mut self,
        separator: crate::TmuxSeparator,
        delta: i32,
    ) -> Result<bool> {
        self.parser_state.resize_tmux_separator(separator, delta)
    }

    fn set_focused(&mut self, focused: bool) -> Result<()> {
        self.parser_state.set_focused(focused)
    }

    fn resize_with_cell_size(&mut self, resize: TerminalResize) -> Result<()> {
        let opening_shell = self.lifecycle.is_running()
            && self
                .handle
                .as_ref()
                .is_none_or(|handle| !handle.shell_started());
        self.layout_resize_seen = true;
        self.parser_state.resize_with_cell_size(resize)?;
        if opening_shell {
            // A larger viewport can pull history back onto the screen before login output arrives.
            self.parser_state
                .term
                .lock()
                .reset_session_preserving_history();
        }
        // Deferred SSH sessions use this first real GPUI layout resize as the
        // remote PTY allocation boundary. Post-connect input must follow it so
        // the transport cannot fall back to a synthetic 120x40 shell.
        self.maybe_send_post_connect_input();
        Ok(())
    }

    fn scroll_lines(&mut self, delta: i32) {
        if delta != 0 {
            self.parser_state
                .display_term()
                .lock()
                .scroll_display(Scroll::Delta(delta));
        }
    }

    fn scroll_lines_snapshot_incremental(
        &mut self,
        delta: i32,
        previous: &TerminalSnapshot,
    ) -> TerminalSnapshot {
        if self.parser_state.tmux_display.is_active() {
            self.scroll_lines(delta);
            let size = TerminalSize {
                cols: self.parser_state.resize.cols,
                rows: self.parser_state.resize.rows,
                cell_width: self.parser_state.resize.cell_width,
                cell_height: self.parser_state.resize.cell_height,
            };
            if let Some(snapshot) = self
                .parser_state
                .tmux_display
                .snapshot(size, Some(previous))
            {
                return snapshot;
            }
        }
        let term = self.parser_state.display_term();
        let mut term = term.lock();
        scroll_snapshot_from_term(
            &mut term,
            TerminalSize {
                cols: self.parser_state.resize.cols,
                rows: self.parser_state.resize.rows,
                cell_width: self.parser_state.resize.cell_width,
                cell_height: self.parser_state.resize.cell_height,
            },
            &self.parser_state.graphics,
            &self.parser_state.palette,
            delta,
            previous,
        )
    }

    fn page_up(&mut self) {
        self.parser_state
            .display_term()
            .lock()
            .scroll_display(Scroll::PageUp);
    }

    fn page_down(&mut self) {
        self.parser_state
            .display_term()
            .lock()
            .scroll_display(Scroll::PageDown);
    }

    fn scroll_to_top(&mut self) {
        self.parser_state
            .display_term()
            .lock()
            .scroll_display(Scroll::Top);
    }

    fn scroll_to_bottom(&mut self) {
        self.parser_state
            .display_term()
            .lock()
            .scroll_display(Scroll::Bottom);
    }

    fn scroll_to_display_offset(&mut self, offset: usize) {
        let term = self.parser_state.display_term();
        let mut term = term.lock();
        let max_offset = term.total_lines().saturating_sub(term.screen_lines());
        let target = offset.min(max_offset);
        let current = term.grid().display_offset();
        let delta = target as i32 - current as i32;
        if delta != 0 {
            term.scroll_display(Scroll::Delta(delta));
        }
    }

    fn retained_grid_bounds(&self) -> TerminalRetainedBounds {
        retained_grid_bounds_from_term(&self.parser_state.display_term().lock())
    }

    fn extract_grid_text(&self, request: GridTextExtractRequest) -> GridTextExtractResult {
        extract_grid_text_from_term(&self.parser_state.display_term().lock(), request)
    }

    fn search_matches(&self, query: &str) -> Vec<TerminalSearchMatch> {
        let term = self.parser_state.display_term();
        let term = term.lock();
        search_matches_from_term(&term, self.parser_state.resize.cols, query)
    }

    fn search_source(&self) -> Option<crate::TerminalSearchSource> {
        Some(crate::TerminalSearchSource::new(
            self.parser_state.display_term(),
            self.parser_state.resize.cols,
        ))
    }

    fn try_memory_bytes_into(
        &self,
        seen_image_buffers: &mut std::collections::HashSet<usize>,
    ) -> Option<usize> {
        self.parser_state.try_memory_bytes_into(seen_image_buffers)
    }

    fn set_selection(&self, selection: Option<crate::TerminalSelectionRange>) {
        crate::selection::set_term_selection(
            &mut self.parser_state.display_term().lock(),
            selection,
        );
    }

    fn selection(&self) -> Option<crate::TerminalSelectionRange> {
        crate::selection::term_selection(&self.parser_state.display_term().lock())
    }

    fn clear_buffer(&mut self) {
        let _ = self.clear_buffer_for_shell();
    }

    fn clear_buffer_for_shell(&mut self) -> Option<u64> {
        self.parser_state.clear_buffer()
    }

    fn command_output_text(&self, mark: &TerminalCommandMark) -> String {
        let term = self.parser_state.display_term();
        let term = term.lock();
        command_output_text_from_term(&term, mark)
    }

    fn history_capture(
        &self,
        alternate: bool,
        screen: bool,
        previous: Option<&crate::TerminalHistoryStamp>,
        byte_limit: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<crate::TerminalHistoryCapture, crate::TerminalHistoryError> {
        let term = self.parser_state.display_term();
        let term = term.lock();
        crate::history::freeze_history(&term, alternate, screen, previous, byte_limit, cancelled)
    }

    fn buffer_text(&self) -> String {
        let term = self.parser_state.display_term();
        let term = term.lock();
        terminal_buffer_text_from_term(&term, self.parser_state.resize.cols)
    }

    fn snapshot(&self) -> TerminalSnapshot {
        let size = TerminalSize {
            cols: self.parser_state.resize.cols,
            rows: self.parser_state.resize.rows,
            cell_width: self.parser_state.resize.cell_width,
            cell_height: self.parser_state.resize.cell_height,
        };
        if let Some(snapshot) = self.parser_state.tmux_display.snapshot(size, None) {
            return snapshot;
        }
        let term = self.parser_state.display_term();
        let term = term.lock();
        snapshot_from_term(
            &term,
            size,
            &self.parser_state.graphics,
            &self.parser_state.palette,
        )
    }

    fn snapshot_consuming_damage(&self) -> TerminalSnapshot {
        let size = TerminalSize {
            cols: self.parser_state.resize.cols,
            rows: self.parser_state.resize.rows,
            cell_width: self.parser_state.resize.cell_width,
            cell_height: self.parser_state.resize.cell_height,
        };
        if let Some(snapshot) = self.parser_state.tmux_display.snapshot(size, None) {
            return snapshot;
        }
        let term = self.parser_state.display_term();
        let mut term = term.lock();
        oxideterm_terminal_emulator::convert::snapshot_consuming_damage(
            &mut term,
            size,
            &self.parser_state.graphics,
            &self.parser_state.palette,
        )
    }

    fn snapshot_incremental(&self, previous: &TerminalSnapshot) -> TerminalSnapshot {
        self.render_from(oxideterm_terminal_emulator::convert::SnapshotSource::Shared(previous))
    }

    fn capture_logical_viewport(
        &self,
        request: crate::LogicalViewportRequest,
    ) -> Option<crate::LogicalViewport> {
        if let Some(view) = self.parser_state.tmux_display.logical_viewport(request) {
            return Some(view);
        }
        Some(oxideterm_terminal_emulator::logical_viewport::capture_logical_viewport_with_graphics(
            &self.parser_state.term.lock(),
            &self.parser_state.palette,
            request,
            &self.parser_state.graphics,
        ))
    }

    fn try_fold_access(&self, access: FoldAccess<'_>) -> Option<()> {
        if self.parser_state.tmux_display.is_active() {
            return None;
        }
        access.stream(
            &self.parser_state.term,
            &self.parser_state.resize,
            &self.parser_state.graphics,
            &self.parser_state.palette,
        )
    }

    fn snapshot_with_display_offset(
        &self,
        display_offset: usize,
        rows: usize,
        previous: Option<&TerminalSnapshot>,
    ) -> TerminalSnapshot {
        let size = TerminalSize {
            cols: self.parser_state.resize.cols,
            rows,
            cell_width: self.parser_state.resize.cell_width,
            cell_height: self.parser_state.resize.cell_height,
        };
        if let Some(snapshot) = self.parser_state.tmux_display.snapshot(size, None) {
            return snapshot;
        }
        let term = self.parser_state.display_term();
        let term = term.lock();
        snapshot_from_term_with_display_offset(
            &term,
            TerminalSize {
                rows: self.parser_state.resize.rows,
                ..size
            },
            &self.parser_state.graphics,
            &self.parser_state.palette,
            display_offset,
            rows,
            previous,
        )
    }

    fn terminate_active_task(&mut self) -> Result<()> {
        self.parser_state.write_protocol_bytes(b"\x03")
    }

    fn kill_active_task(&mut self) -> Result<()> {
        self.parser_state.write_protocol_bytes(b"\x03")
    }

    fn shutdown(&mut self) {
        self.cancel_login();
        self.login_echo = None;
        if matches!(self.lifecycle, TerminalLifecycle::Closed) {
            return;
        }
        self.parser_state.interrupt_recording();
        let _ = self.send_command(SshTransportCommand::Close);
        self.parser_state.command_tx = None;
        self.handle = None;
        self.config.route_lease = None;

        self.lifecycle = TerminalLifecycle::Closed;
        self.parser_state.finish_transport();
    }

    fn audit_context(&self) -> Option<oxideterm_audit::AuditContext> {
        self.audit.clone()
    }

    fn ssh_connection_handle(&self) -> Option<SshConnectionHandle> {
        self.handle
            .as_ref()
            .and_then(SshPtyHandle::ssh_connection_handle)
    }
}

#[cfg(test)]
mod ssh_startup_tests {
    use super::*;

    #[test]
    fn failed_ssh_startup_revokes_kitty_authority_without_a_child_exit() {
        let graphics = GraphicsOptions::default();
        let control = graphics.kitty_file_transmission.clone();
        let old_prompt = control.authorization_prompt().unwrap();
        assert!(old_prompt.resolve(true).unwrap());
        let mut session = SshPtyCore::new_disconnected_for_test(
            SshSessionConfig::new("localhost", 22, "test"),
            80,
            24,
            graphics,
            TerminalEncoding::Utf8,
            1000,
        );
        let (tx, rx) = crossbeam_channel::unbounded();
        session.connect_rx = rx;
        tx.send(Err("session limit reached".into())).unwrap();

        assert!(session.process_connect_result());
        assert!(matches!(
            session.lifecycle(),
            TerminalLifecycle::Exited(None)
        ));
        assert!(!old_prompt.resolve(true).unwrap());
        control.request_authorization();
        assert!(control.pending_authorization_prompt().is_none());
        assert!(control.authorization_prompt().is_none());
        let events = session.take_events();
        assert!(
            events
                .iter()
                .any(|event| matches!(event, TerminalEvent::StartupFailed))
        );
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, TerminalEvent::ChildExited(_)))
        );
    }
}

#[cfg(test)]
mod ssh_output_protocol_tests {
    use super::*;
    use oxideterm_modem_transfer::{
        DetectedModemProtocol, ModemIo,
        zmodem::{ZFrameType, encode_hex_header, position_header},
    };

    fn session() -> SshPtyCore {
        let config = SshSessionConfig::new("localhost", 22, "test")
            .with_trzsz_policy(Some(TrzszTransferPolicy::default()));
        let mut session = SshPtyCore::new_disconnected_for_test(
            config,
            80,
            24,
            Default::default(),
            Default::default(),
            100,
        );
        // Display transforms must never touch a transfer's byte stream.
        session.set_output_processor(Some(Arc::new(|bytes| bytes.to_ascii_uppercase())));
        session.set_output_events_enabled(true);
        session
    }

    #[test]
    fn ssh_parser_records_display_output_after_trzsz_filter_without_ui_events() {
        use oxideterm_audit::{
            AuditContext, AuditKeyProvider, AuditPolicy, AuditService, AuditSource, RecordingState,
            StoredRecordingFrameKind,
        };
        use zeroize::Zeroizing;

        struct Keys;
        impl AuditKeyProvider for Keys {
            fn load(
                &self,
                _: &str,
            ) -> std::result::Result<Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
                Ok(Zeroizing::new(vec![13; 32]))
            }
            fn create(
                &self,
                id: &str,
            ) -> std::result::Result<Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
                self.load(id)
            }
        }

        let directory = tempfile::tempdir().unwrap();
        let service =
            AuditService::with_key_provider(directory.path().join("audit.db"), Keys).unwrap();
        let client = service.client();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime
            .block_on(client.set_policy(AuditPolicy {
                enabled: true,
                record_output: true,
                ..Default::default()
            }))
            .unwrap();
        let context = AuditContext::new(client.clone(), AuditSource::User)
            .session("ssh", "test@example.invalid:22")
            .consumer();
        let mut session = session();
        session.set_output_events_enabled(false);
        session.parser_state.set_recording_context(Some(&context));
        session
            .parser_state
            .feed_transport_output(b"visible-shell-output\r\n");
        let handshake = b"::TRZSZ:TRANSFER:R:1.1.6:9\n";
        let config = b"#CFG:eJyrVkrKzEssqlSySkvMKU7VUUrJLEpNLsmHi9QCANctDJE=\n";
        session.parser_state.feed_transport_output(handshake);
        let _transfer = session.take_trzsz_transfer().expect("transfer worker");
        session.parser_state.feed_transport_output(config);
        session.parser_state.close_recording();

        let deadline = Instant::now() + Duration::from_secs(5);
        let recording_id = loop {
            let list = runtime.block_on(client.list_recordings(None, 10)).unwrap();
            if let Some(recording) = list.recordings.first()
                && recording.state == RecordingState::Finished
            {
                break recording.id.clone();
            }
            assert!(
                Instant::now() < deadline,
                "SSH parser recording should close"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        let page = runtime
            .block_on(client.read_recording_page(recording_id, None, None, 10))
            .unwrap();
        let output: Vec<u8> = page
            .chunks
            .iter()
            .flat_map(|chunk| &chunk.frames)
            .filter_map(|frame| match &frame.kind {
                StoredRecordingFrameKind::Output(bytes) => Some(bytes.as_slice()),
                _ => None,
            })
            .flatten()
            .copied()
            .collect();
        assert!(
            output
                .windows(b"VISIBLE-SHELL-OUTPUT".len())
                .any(|window| window == b"VISIBLE-SHELL-OUTPUT")
        );
        assert!(!output.windows(config.len()).any(|window| window == config));
        assert!(
            session
                .take_events()
                .into_iter()
                .all(|event| !matches!(event, TerminalEvent::Output(_)))
        );
    }

    #[test]
    fn trzsz_split_handshake_routes_config_to_taken_worker_before_display_processing() {
        let handshake = b"::TRZSZ:TRANSFER:R:1.1.6:9\n";
        // zlib/base64 encoding of {"binary":false,"directory":false}.
        let config = b"#CFG:eJyrVkrKzEssqlSySkvMKU7VUUrJLEpNLsmHi9QCANctDJE=\n";
        for split in 0..=handshake.len() {
            let mut session = session();
            session
                .parser_state
                .feed_transport_output(&handshake[..split]);
            session
                .parser_state
                .feed_transport_output(&handshake[split..]);
            let events = session.take_events();
            assert_eq!(
                events
                    .iter()
                    .filter(|event| matches!(event, TerminalEvent::TrzszTransferPrompt { .. }))
                    .count(),
                1
            );
            let mut transfer = session.take_trzsz_transfer().expect("transfer worker");
            for chunk in config.chunks(7) {
                session.parser_state.feed_transport_output(chunk);
            }
            assert!(
                !session
                    .take_events()
                    .iter()
                    .any(|event| matches!(event, TerminalEvent::Output(_))),
                "protocol data entered recording"
            );
            let config = transfer.recv_config().expect("unmodified protocol config");
            assert_eq!(config["binary"].as_bool(), Some(false));
            assert_eq!(config["directory"].as_bool(), Some(false));
            session.interrupt_trzsz_transfer();
            assert!(
                matches!(transfer.recv_config(), Err(oxideterm_trzsz::TrzszError::InvalidState(reason)) if reason == "Stopped"),
                "subsequent protocol reads must report cancellation"
            );
            session.parser_state.feed_transport_output(b"\r\nafter\r\n");
            session
                .parser_state
                .flush_buffered_modem_output(session.lifecycle.is_running());
            assert!(session.buffer_text().contains("AFTER"));
        }
    }

    #[test]
    fn restart_transport_discards_stopped_modem_and_partial_detection() {
        let mut session = session();
        let header = encode_hex_header(ZFrameType::ZrqInit, position_header(0), true);
        let parser = &mut session.parser_state;
        parser.feed_transport_output(&header);
        parser.interrupt_modem_transfer();
        let stopped = parser.modem_consumer.active_transfer_input().unwrap();
        assert!(!stopped.server_writes_drained());
        parser.restart_transport(Some(TrzszTransferPolicy::default()));
        let (tx, mut rx) = tokio::sync::mpsc::channel(4);
        parser.command_tx = Some(tx.into());
        parser.flush_modem_server_writes();
        assert!(matches!(
            rx.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty)
        ));
        parser.feed_transport_output(b"fresh shell\r\n");
        assert!(session.buffer_text().contains("FRESH SHELL"));

        let parser = &mut session.parser_state;
        parser.feed_transport_output(&header[..5]);
        parser.restart_transport(Some(TrzszTransferPolicy::default()));
        parser.feed_transport_output(&header[5..]);
        assert!(parser.modem_consumer.active_transfer_input().is_none());
    }

    #[test]
    fn active_zmodem_owns_embedded_trzsz_magic_until_finish() {
        let mut session = session();
        let header = encode_hex_header(ZFrameType::ZrqInit, position_header(0), true);
        session.parser_state.feed_transport_output(&header);
        let transfer = session
            .parser_state
            .modem_consumer
            .active_transfer_input()
            .unwrap();
        assert_eq!(transfer.drain_remote_output(), header);
        let magic = b"::TRZSZ:TRANSFER:S:1.1.6:1234567890120\r\n";
        session.parser_state.feed_transport_output(magic);
        assert_eq!(transfer.drain_remote_output(), magic);
        assert!(
            !session
                .take_events()
                .iter()
                .any(|event| matches!(event, TerminalEvent::TrzszTransferPrompt { .. }))
        );

        session.parser_state.feed_transport_output(magic);
        session.finish_modem_transfer();
        assert!(
            session
                .take_events()
                .iter()
                .any(|event| matches!(event, TerminalEvent::TrzszTransferPrompt { .. }))
        );
    }

    #[test]
    fn zmodem_split_handshake_preserves_binary_data_and_returns_trailing_prompt() {
        let header = encode_hex_header(ZFrameType::ZrqInit, position_header(0), true);
        let binary: Vec<u8> = (0..=255).collect();
        for split in 0..=header.len() {
            let mut session = session();
            session.parser_state.feed_transport_output(b"before\r\n");
            session.parser_state.feed_transport_output(&header[..split]);
            session.parser_state.feed_transport_output(&header[split..]);
            assert_eq!(
                session
                    .take_events()
                    .iter()
                    .filter(|event| matches!(event, TerminalEvent::ModemTransferPrompt { .. }))
                    .count(),
                1
            );
            let mut transfer = session
                .parser_state
                .modem_consumer
                .active_transfer()
                .unwrap()
                .clone();
            assert_eq!(transfer.drain_remote_output(), header);
            for chunk in binary.chunks(13) {
                session.parser_state.feed_transport_output(chunk);
            }
            assert_eq!(transfer.drain_remote_output(), binary);
            assert!(
                !session
                    .take_events()
                    .iter()
                    .any(|event| matches!(event, TerminalEvent::Output(_))),
                "binary data entered recording"
            );
            session
                .parser_state
                .feed_transport_output(b"OO\r\n$ after ");
            assert_eq!(transfer.read_byte(Duration::from_millis(10)).unwrap(), b'O');
            assert_eq!(transfer.read_byte(Duration::from_millis(10)).unwrap(), b'O');
            session.finish_modem_transfer();
            assert!(session.buffer_text().contains("$ AFTER"));
        }
    }

    #[test]
    fn lrzsz_xy_negotiation_survives_bytewise_input_with_trzsz_enabled() {
        let cases: &[(&[u8], DetectedModemProtocol)] = &[
            (b"\r\n$ lrx upload.bin\r\nC", DetectedModemProtocol::Xmodem),
            (b"\r\n$ lrb\r\nC", DetectedModemProtocol::Ymodem),
        ];
        for (input, protocol) in cases {
            let mut session = session();
            for byte in *input {
                session.parser_state.feed_transport_output(&[*byte]);
            }
            assert!(session.take_events().iter().any(|event| matches!(event,
                TerminalEvent::ModemTransferPrompt { request, .. } if request.protocol == *protocol
            )));
            let transfer = session
                .parser_state
                .modem_consumer
                .active_transfer()
                .unwrap()
                .clone();
            assert_eq!(transfer.drain_remote_output(), b"C");
            session.interrupt_modem_transfer();
            assert_eq!(
                transfer.take_server_write().as_deref(),
                Some([oxideterm_modem_transfer::xymodem::CAN; 8].as_slice()),
                "the transport must receive the X/YMODEM cancellation sequence"
            );
            session.finish_modem_transfer();
            session.parser_state.feed_transport_output(b"\r\nafter\r\n");
            session
                .parser_state
                .flush_buffered_modem_output(session.lifecycle.is_running());
            assert!(session.buffer_text().contains("AFTER"));
        }
    }
}
