impl TerminalSessionBackend for LocalPtySession {
    fn audit_context(&self) -> Option<oxideterm_audit::AuditContext> {
        self.audit.clone()
    }

    fn local_pty(&self) -> Option<&LocalPtySession> {
        Some(self)
    }

    fn kind(&self) -> TerminalSessionKind {
        TerminalSessionKind::LocalPty
    }

    fn title(&self) -> Option<String> {
        self.title.clone()
    }

    fn lifecycle(&self) -> TerminalLifecycle {
        LocalPtySession::lifecycle(self)
    }

    fn is_interactive(&self) -> bool {
        self.lifecycle.is_running() && !self.shell_channel_owned()
    }

    fn process_info(&self) -> TerminalProcessInfo {
        LocalPtySession::process_info(self)
    }

    fn launch_shell(&self) -> Option<crate::ShellInfo> {
        Some(LocalPtySession::launch_shell(self).clone())
    }

    fn take_local_history_file(&mut self) -> Option<crate::LocalShellHistoryFile> {
        LocalPtySession::take_local_history_file(self)
    }

    fn process_info_probe(&self) -> Option<TerminalProcessProbe> {
        LocalPtySession::process_info_probe(self)
    }

    fn cwd_integration_launch_state(&self) -> TerminalCwdIntegrationLaunchState {
        LocalPtySession::shell_integration_launch_state(self)
    }

    fn apply_process_info(&mut self, info: TerminalProcessInfo) -> bool {
        LocalPtySession::apply_process_info(self, info)
    }

    fn refresh_process_info(&mut self) {
        LocalPtySession::refresh_process_info(self);
    }

    fn buffer_line_count(&self) -> usize {
        LocalPtySession::buffer_line_count(self)
    }

    fn read_pending(&mut self) -> bool {
        self.drain_output()
    }

    fn read_pending_with_budget(&mut self, budget: TerminalDrainBudget) -> TerminalDrainReport {
        LocalPtySession::drain_output_with_budget(self, budget)
    }

    fn activity_receiver(&self) -> TerminalActivityReceiver {
        self.event_rx.activity_receiver()
    }

    fn take_events(&mut self) -> Vec<TerminalEvent> {
        LocalPtySession::take_events(self)
    }

    fn shell_channel_owned(&self) -> bool {
        LocalPtySession::shell_channel_owned(self)
    }

    fn acquire_shell_channel(&mut self) -> Result<crate::ShellChannelAcquisition> {
        LocalPtySession::acquire_shell_channel(self)
    }

    fn automatic_input_count(&self) -> u64 {
        self.prompt_changes
            .load(std::sync::atomic::Ordering::Acquire)
    }

    fn write_observed_input(
        &mut self,
        input: &[u8],
        text: bool,
        observed: (u64, u64, u64),
        input_version: Arc<std::sync::atomic::AtomicU64>,
        cancelled: tokio_util::sync::CancellationToken,
    ) -> Result<tokio::sync::oneshot::Receiver<crate::ObservedInputOutcome>> {
        let mut encoded = if text {
            self.input_encoder.encode_text(std::str::from_utf8(input)?)
        } else {
            std::borrow::Cow::Borrowed(input)
        };
        let epoch = self.tmux_display.epoch();
        let commands = self.tmux_display.pinned_commands(&encoded);
        let tmux_epoch = commands.is_some().then_some(epoch);
        let (bytes, tmux_replies) = if let Some((commands, replies)) = commands {
            if let std::borrow::Cow::Owned(encoded) = &mut encoded {
                zeroize::Zeroize::zeroize(encoded);
            }
            anyhow::ensure!(!commands.is_empty(), "The tmux pane is unavailable");
            let commands = zeroize::Zeroizing::new(commands);
            let mut end = 0;
            let replies = commands
                .iter()
                .zip(replies)
                .map(|(command, reply)| {
                    end += command.len();
                    (end, reply)
                })
                .collect();
            (commands.concat(), replies)
        } else {
            (encoded.into_owned(), Default::default())
        };
        let (reply, completed) = tokio::sync::oneshot::channel();
        self.notifier
            .0
            .send(
                crate::local_graphics_event_loop::LocalGraphicsMsg::ObservedInput(Box::new(
                    crate::local_graphics_event_loop::LocalObservedInput {
                        bytes: zeroize::Zeroizing::new(bytes),
                        tmux_epoch,
                        tmux_replies,
                        observed,
                        input_version,
                        cancelled,
                        reply,
                    },
                )),
            )
            .map_err(|_| anyhow::anyhow!("The local PTY writer is unavailable"))?;
        Ok(completed)
    }

    fn write_input(&mut self, bytes: &[u8]) -> Result<()> {
        LocalPtySession::write_input(self, bytes)
    }

    fn reply_to_tmux(
        &mut self,
        origin: crate::TmuxReplyTarget,
        bytes: zeroize::Zeroizing<Vec<u8>>,
    ) -> Result<()> {
        self.reply_to_origin(origin, bytes)
    }

    fn write_protocol_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        LocalPtySession::write_protocol_bytes(self, bytes)
    }

    fn write_text(&mut self, text: &str) -> Result<()> {
        LocalPtySession::write_text(self, text)
    }

    fn paste_text(&mut self, text: &str) -> Result<()> {
        LocalPtySession::paste_text(self, text)
    }

    fn set_encoding(&mut self, encoding: TerminalEncoding) {
        LocalPtySession::set_encoding(self, encoding);
    }

    fn set_output_processor(&mut self, processor: Option<TerminalOutputProcessor>) {
        LocalPtySession::set_output_processor(self, processor);
    }

    fn set_manual_recording(
        &mut self,
        feed: Option<oxideterm_terminal_recording::RecordingFeed>,
    ) -> Result<()> {
        LocalPtySession::set_manual_recording(self, feed)
    }

    fn set_output_capture(&mut self, capture: crate::OutputCapture) {
        LocalPtySession::set_output_capture(self, capture);
    }

    fn set_graphics_limits(&mut self, limits: crate::GraphicsLimits) {
        LocalPtySession::set_graphics_limits(self, limits);
    }

    fn set_palette(&mut self, palette: TerminalPalette) {
        LocalPtySession::set_palette(self, palette);
    }

    fn function_key(&self,n:u8,shift:bool,alt:bool)->Option<std::sync::Arc<zeroize::Zeroizing<Vec<u8>>>> {
        self.display_term().lock().function_key(n,shift,alt)
    }

    fn set_legacy_keys(&mut self,keys:oxideterm_terminal_engine::attributes::LegacyKeys) {
        self.apply_legacy_keys(keys);
    }

    fn set_emulation_mode(&mut self, mode: crate::TerminalEmulationMode) {
        LocalPtySession::set_emulation_mode(self, mode);
    }

    fn set_unicode_width_policy(&mut self, policy: crate::UnicodeWidthPolicy) {
        LocalPtySession::set_unicode_width_policy(self, policy);
    }

    fn set_trigger_rules(
        &mut self,
        rules: Option<Arc<oxideterm_terminal_triggers::CompiledTriggerSet>>,
    ) {
        LocalPtySession::set_trigger_rules(self, rules);
    }

    fn start_modem_transfer(
        &mut self,
        request: TerminalModemTransferRequest,
    ) -> Option<ModemTransfer> {
        LocalPtySession::start_modem_transfer(self, request)
    }

    fn interrupt_modem_transfer(&mut self) {
        LocalPtySession::interrupt_modem_transfer(self);
    }

    fn finish_modem_transfer(&mut self) {
        LocalPtySession::finish_modem_transfer(self);
    }

    fn maintenance_mode(&self) -> TermMode { LocalPtySession::maintenance_mode(self) }

    fn mode(&self) -> TermMode {
        LocalPtySession::mode(self)
    }

    fn select_tmux_pane_at(&mut self, col: usize, row: usize) -> Result<bool> {
        LocalPtySession::select_tmux_pane_at(self, col, row)
    }

    fn tmux_local_point(&self, col: usize, row: usize) -> (usize, usize) {
        LocalPtySession::tmux_local_point(self, col, row)
    }

    fn tmux_state(&self) -> Option<std::sync::Arc<crate::TmuxUiState>> {
        LocalPtySession::tmux_state(self)
    }

    fn tmux_action(
        &mut self,
        action: crate::TmuxAction,
        audit: oxideterm_audit::AuditOperation,
    ) -> Result<bool> {
        LocalPtySession::tmux_action(self, action, audit)
    }

    fn tmux_separator_at(&self, col: usize, row: usize) -> Option<crate::TmuxSeparator> {
        LocalPtySession::tmux_separator_at(self, col, row)
    }

    fn resize_tmux_separator(
        &mut self,
        separator: crate::TmuxSeparator,
        delta: i32,
    ) -> Result<bool> {
        LocalPtySession::resize_tmux_separator(self, separator, delta)
    }

    fn set_focused(&mut self, focused: bool) -> Result<()> {
        LocalPtySession::set_focused(self, focused)
    }

    fn resize_with_cell_size(&mut self, resize: TerminalResize) -> Result<()> {
        self.apply_resize(resize)
    }

    fn request_resize(&mut self, resize: TerminalResize) -> Result<()> {
        LocalPtySession::request_resize(self, resize)
    }

    fn scroll_lines(&mut self, delta: i32) {
        LocalPtySession::scroll_lines(self, delta);
    }

    fn scroll_lines_snapshot_incremental(
        &mut self,
        delta: i32,
        previous: &TerminalSnapshot,
    ) -> TerminalSnapshot {
        LocalPtySession::scroll_lines_snapshot_incremental(self, delta, previous)
    }

    fn page_up(&mut self) {
        LocalPtySession::page_up(self);
    }

    fn page_down(&mut self) {
        LocalPtySession::page_down(self);
    }

    fn scroll_to_top(&mut self) {
        LocalPtySession::scroll_to_top(self);
    }

    fn scroll_to_bottom(&mut self) {
        LocalPtySession::scroll_to_bottom(self);
    }

    fn scroll_to_display_offset(&mut self, offset: usize) {
        LocalPtySession::scroll_to_display_offset(self, offset);
    }

    fn retained_grid_bounds(&self) -> TerminalRetainedBounds {
        LocalPtySession::retained_grid_bounds(self)
    }

    fn extract_grid_text(&self, request: GridTextExtractRequest) -> GridTextExtractResult {
        LocalPtySession::extract_grid_text(self, request)
    }

    fn search_matches(&self, query: &str) -> Vec<TerminalSearchMatch> {
        LocalPtySession::search_matches(self, query)
    }

    fn search_source(&self) -> Option<crate::TerminalSearchSource> {
        Some(LocalPtySession::search_source(self))
    }

    fn try_memory_bytes_into(
        &self,
        seen_image_buffers: &mut std::collections::HashSet<usize>,
    ) -> Option<usize> {
        LocalPtySession::try_memory_bytes_into(self, seen_image_buffers)
    }

    fn set_selection(&self, selection: Option<crate::TerminalSelectionRange>) {
        LocalPtySession::set_selection(self, selection);
    }

    fn selection(&self) -> Option<crate::TerminalSelectionRange> {
        LocalPtySession::selection(self)
    }

    fn clear_buffer(&mut self) {
        LocalPtySession::clear_buffer(self);
    }

    fn clear_buffer_for_shell(&mut self) -> Option<u64> {
        LocalPtySession::clear_buffer_for_shell(self)
    }

    fn history_capture(
        &self,
        alternate: bool,
        screen: bool,
        previous: Option<&crate::TerminalHistoryStamp>,
        byte_limit: usize,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<crate::TerminalHistoryCapture, crate::TerminalHistoryError> {
        let term = self.display_term();
        let term = term.lock();
        crate::history::freeze_history(&term, alternate, screen, previous, byte_limit, cancelled)
    }

    fn buffer_text(&self) -> String {
        let term = self.display_term();
        let term = term.lock();
        terminal_buffer_text_from_term(&term, self.size.cols)
    }

    fn command_output_text(&self, mark: &TerminalCommandMark) -> String {
        let term = self.display_term();
        let term = term.lock();
        command_output_text_from_term(&term, mark)
    }

    fn snapshot(&self) -> TerminalSnapshot {
        LocalPtySession::snapshot(self)
    }

    fn snapshot_consuming_damage(&self) -> TerminalSnapshot {
        LocalPtySession::snapshot_consuming_damage(self)
    }

    fn snapshot_incremental(&self, previous: &TerminalSnapshot) -> TerminalSnapshot {
        LocalPtySession::snapshot_incremental(self, previous)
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
        LocalPtySession::try_render_from(self, source, allow_defer)
    }

    fn capture_logical_viewport(
        &self,
        request: crate::LogicalViewportRequest,
    ) -> Option<crate::LogicalViewport> {
        LocalPtySession::capture_logical_viewport(self, request)
    }

    fn try_fold_access(&self, access: FoldAccess<'_>) -> Option<()> {
        self.try_fold_grid(access)
    }

    fn snapshot_with_display_offset(
        &self,
        display_offset: usize,
        rows: usize,
        previous: Option<&TerminalSnapshot>,
    ) -> TerminalSnapshot {
        LocalPtySession::snapshot_with_display_offset(self, display_offset, rows, previous)
    }

    fn terminate_active_task(&mut self) -> Result<()> {
        LocalPtySession::terminate_active_task(self)
    }

    fn kill_active_task(&mut self) -> Result<()> {
        LocalPtySession::kill_active_task(self)
    }

    fn forget_resume(&mut self)->Option<crate::resume::Update>{LocalPtySession::forget_resume(self)}
    fn shutdown(&mut self) {
        LocalPtySession::close_interactive(self);
    }
}
