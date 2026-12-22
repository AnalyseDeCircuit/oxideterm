use super::*;
use oxideterm_settings::TerminalIdleKeepalive;

impl TerminalPane {
    pub(super) fn supports_idle_keepalive(&self) -> bool {
        matches!(
            self.session_kind,
            TerminalSessionKind::SshPty | TerminalSessionKind::Telnet | TerminalSessionKind::Serial
        )
    }

    fn idle_keepalive(&self) -> &TerminalIdleKeepalive {
        self.session_idle_keepalive
            .as_ref()
            .unwrap_or(&self.preferences.idle_keepalive)
    }

    pub(super) fn set_session_idle_keepalive(&mut self, options: Option<TerminalIdleKeepalive>) {
        self.session_idle_keepalive = options;
        self.idle_keepalive_since = Instant::now();
        self.wake_terminal_scheduler();
    }

    pub(super) fn idle_keepalive_remaining(&self, now: Instant) -> Option<Duration> {
        let interval = self.idle_keepalive().interval()?;
        if self.terminal_exited || !self.supports_idle_keepalive() {
            return None;
        }
        let since = self.idle_keepalive_since.max(self.last_terminal_input);
        Some(interval.saturating_sub(now.saturating_duration_since(since)))
    }

    pub(super) fn send_idle_keepalive_if_due(&mut self, now: Instant, mode: TermMode) {
        if !self
            .idle_keepalive_remaining(now)
            .is_some_and(|d| d.is_zero())
        {
            return;
        }
        // A busy session or a suspended laptop must never build up a backlog of writes.
        self.idle_keepalive_since = now;
        if self.ssh_reconnect_pending()
            || self.modem_transfer_active()
            || self.trzsz_prompt_active
            || self.line_paste_task.is_some()
            || self.marked_text.is_some()
            || self.paste_editor.is_some()
            || self.tmux_prompt.is_some()
            || self.ai_waiting_for_secret()
            || self.privilege_prompt_inline_hint.is_some()
            || self.idle_keepalive_untracked_input
            || self.input_tracker.untracked
            || self.input_tracker.recovered_from_screen
            || !self.input_tracker.value.is_empty()
            || (self.shell_integration_status.detected && !self.autosuggest_prompt_active)
            || mode.intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE)
        {
            return;
        }
        let mut terminal = self.terminal.lock();
        if !self.terminal_accepts_input_with_interactive_state(terminal.is_interactive())
            || terminal.shell_channel_owned()
            || (self.session_kind == TerminalSessionKind::SshPty && !terminal.ssh_shell_started())
        {
            return;
        }
        let snapshot = terminal.snapshot();
        if snapshot
            .lines
            .get(snapshot.cursor_row)
            .is_some_and(|row| ssh_history_secret_prompt(&Zeroizing::new(row.text())))
        {
            return;
        }
        let Some(input) = self.idle_keepalive().input() else {
            return;
        };
        // Encode text once, bypassing interactive newline conversion, history and broadcasts.
        let bytes =
            oxideterm_terminal::RawTerminalInputEncoder::new(self.preferences.terminal_encoding)
                .encode_text(&input);
        if terminal.write_protocol_bytes(&bytes).is_err() {
            tracing::warn!(session_kind = ?self.session_kind, "Terminal idle keepalive write failed");
        }
    }
}
