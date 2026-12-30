use super::*;
use oxideterm_terminal::CommandSubmission;

#[derive(Default)]
pub(super) struct CommandInference {
    pub(super) input: Option<CommandSubmission>,
    blocked: bool,
    pub(super) reflow: bool,
    pub(super) retry: bool,
}

pub(super) fn shell_prompt(prompt: &str) -> bool {
    let prompt = prompt.trim_end();
    if prompt.is_empty() || prompt.len() > MAX_PROMPT_BYTES || ssh_history_secret_prompt(prompt) {
        return false;
    }
    if ai_prompt_identity(prompt).is_some() {
        return true;
    }
    let body = strip_leading_prompt_prefixes(prompt);
    if matches!(body, "$" | "#" | "%" | "❯" | "➜" | "λ" | "›" | "»") {
        return true;
    }
    if let Some(path) = body.strip_prefix('➜') {
        return path.starts_with(char::is_whitespace);
    }
    let Some(prefix) = body.strip_suffix(['$', '#', '%']) else {
        return false;
    };
    let prefix = prefix.trim_end();
    prefix.starts_with(['/', '~'])
        || (prefix.contains('@') && !prefix.contains(['$', '#', '>']))
        || ["sh-", "bash-", "zsh-", "ash-"].iter().any(|shell| {
            prefix.strip_prefix(shell).is_some_and(|version| {
                !version.is_empty() && version.bytes().all(|c| c.is_ascii_digit() || c == b'.')
            })
        })
}

fn prompt_returned(expected: &str, current: &str) -> bool {
    let expected = expected.trim_end();
    let current = current.trim_end();
    shell_prompt(current)
        && (ai_prompt_matches(expected, current, None, false)
            || (expected.starts_with('➜') && current.starts_with('➜'))
            || (expected.starts_with(['/', '~'])
                && current.starts_with(['/', '~'])
                && expected.chars().last() == current.chars().last()))
}

impl TerminalPane {
    pub(super) fn supports_command_inference(&self) -> bool {
        matches!(
            self.session_kind,
            TerminalSessionKind::LocalPty | TerminalSessionKind::SshPty
        )
    }

    fn inference_allowed(&self, mode: TermMode) -> bool {
        self.preferences.auto_detect_command_boundaries
            && self.supports_command_inference()
            && self.render_transport.tmux.is_none()
            && self.broadcast_parent_id.is_none()
            && !self.terminal_exited
            && !self.ssh_reconnect_pending()
            && !self.command_reflow_pending
            && self.shell_input_safe(mode)
    }

    // Sample before writing. Even a local PTY can echo and advance the
    // cursor before the write returns. A failed write never submits this row.
    pub(super) fn arm_command_inference(&mut self, bytes: &[u8]) {
        if !self.preferences.auto_detect_command_boundaries || bytes.is_empty() {
            return;
        }
        if self
            .mark_window
            .inference
            .input
            .as_ref()
            .is_some_and(CommandSubmission::submitted)
        {
            let mode = self.terminal.lock().maintenance_mode();
            self.refresh_inference(mode);
        }
        if self.mark_window.inference.input.is_some() || self.mark_window.inference.blocked {
            return;
        }
        if matches!(bytes[0], b'\r' | b'\n' | 3 | 4) {
            return;
        }
        if bytes[0] == b' ' {
            self.mark_window.inference.blocked = true;
            return;
        }
        let terminal = self.terminal.lock();
        if !self.inference_allowed(terminal.maintenance_mode()) {
            return;
        }
        let Some((grid, start, line, Some(prompt))) = terminal.try_command_boundary(true) else {
            return;
        };
        if shell_prompt(&prompt) {
            self.mark_window.inference.input =
                Some(CommandSubmission::new(grid, start, line, prompt));
        }
    }

    pub(super) fn observe_inference_input(&mut self, bytes: &[u8], mode: TermMode) {
        let ended = bytes.contains(&b'\r') || bytes.contains(&b'\n');
        let canceled = bytes.contains(&3) || bytes.contains(&4);
        if ended || canceled {
            self.mark_window.inference.blocked = false;
            self.mark_window.pending_audit = None;
        }
        if !self.inference_allowed(mode) || canceled {
            self.mark_window.inference.input = None;
        } else if let Some(input) = &mut self.mark_window.inference.input {
            input.observe(bytes);
        } else if ended {
            // A new submission without a recognized prompt (e.g. after
            // printf without a newline) invalidates the previous output end.
            self.retire_inference();
        }
    }

    fn last_inferred(&self) -> Option<usize> {
        let i = self.command_marks.iter().rposition(|m| !m.is_bookmark())?;
        let mark = &self.command_marks[i];
        (!mark.is_closed && mark.inferred() && self.mark_retained(mark)).then_some(i)
    }

    pub(super) fn adopt_inferred_submission(&mut self, mark: &mut TerminalCommandMark) -> bool {
        if mark.detection_source != TerminalCommandMarkDetectionSource::ShellIntegration {
            return false;
        }
        if self
            .mark_window
            .inference
            .input
            .as_ref()
            .is_some_and(|input| input.covered_by(mark))
        {
            self.mark_window.inference.input = None;
        }
        // The protocol can arrive before the first echo is sampled, or
        // while inference is disabled. Both paths share the original audit ID.
        let audited = self
            .mark_window
            .pending_audit
            .take()
            .filter(|candidate| self.matching_submission_source(candidate, mark).is_some());
        if let Some(candidate) = audited {
            let shell_id = std::mem::replace(&mut mark.command_id, candidate.command_id);
            self.command_mark_id_aliases
                .insert(shell_id, mark.command_id.clone());
            mark.submitted_by = Some(candidate.detection_source);
        }
        let Some(i) = self.command_marks.iter().rposition(|m| !m.is_bookmark()) else {
            return mark.submitted_by.is_some();
        };
        let candidate = &self.command_marks[i];
        if !candidate.inferred()
            || candidate.stale
            || candidate.command_line_clipped
            || mark.stale
            || mark.command_line_clipped
            || candidate.grid != mark.grid
        {
            return mark.submitted_by.is_some();
        }
        if candidate.command_line != mark.command_line {
            if candidate.command_line < mark.command_line && !candidate.is_closed {
                self.retire_inference();
            }
            return mark.submitted_by.is_some();
        }
        // A late C may omit command text. In that case both ends of the
        // submitted line must agree before transferring selection and folds.
        let same = match (candidate.copyable_command(), mark.copyable_command()) {
            (Some(a), Some(b)) => a.trim_end() == b.trim_end(),
            _ => candidate.output_start.is_some() && candidate.output_start == mark.output_start,
        };
        let old = self.command_marks.remove(i);
        if same && mark.submitted_by.is_none() {
            let shell_id = std::mem::replace(&mut mark.command_id, old.command_id);
            self.command_mark_id_aliases
                .insert(shell_id, mark.command_id.clone());
        }
        true
    }

    pub(super) fn clear_inference_input(&mut self) {
        self.mark_window.inference.blocked = false;
        self.mark_window.inference.input = None;
    }

    pub(super) fn retire_inference(&mut self) {
        self.clear_inference_input();
        if let Some(i) = self.last_inferred() {
            self.command_marks[i].retire_inferred();
            self.command_marks_changed();
        }
    }

    pub(super) fn refresh_inference(&mut self, mode: TermMode) -> bool {
        self.mark_window.inference.retry = false;
        if self.mark_window.inference.reflow {
            // The live grid already includes trims queued after the resize.
            self.materialize_command_origin();
            let done = self
                .terminal
                .try_lock()
                .and_then(|session| session.try_reflow_inferred_commands(&mut self.command_marks));
            if done.is_none() {
                self.mark_window.inference.retry = true;
                return false;
            }
            self.mark_window.inference.reflow = false;
            // Millisecond timestamps can tie when the parser delivers several
            // boundaries together. Order by their rebased grid positions.
            self.command_marks.sort_by_key(|m| m.command_line);
            self.trim_command_marks();
            self.reconcile_command_selection();
            self.command_marks_changed();
        }
        if self.command_reflow_pending {
            return false;
        }
        if !self.inference_allowed(mode) {
            self.clear_inference_input();
            return false;
        }
        let submitted = self
            .mark_window
            .inference
            .input
            .as_ref()
            .is_some_and(CommandSubmission::submitted);
        if submitted {
            self.materialize_command_origin();
        }
        let index = self.last_inferred();
        if !submitted && index.is_none() {
            return false;
        }
        let result = self.terminal.try_lock().and_then(|session| {
            session.try_observe_command(
                &mut self.mark_window.inference.input,
                index.map(|i| &mut self.command_marks[i]),
                self.mark_window.origin,
                next_command_mark_id,
                prompt_returned,
            )
        });
        let Some((closed, created)) = result else {
            self.mark_window.inference.retry = true;
            return false;
        };
        if let Some(mut mark) = created {
            if let Some(audit) = &self.mark_window.pending_audit
                && self.matching_submission_source(audit, &mark).is_some()
            {
                mark.command_id.clone_from(&audit.command_id);
            }
            self.command_marks.push(mark);
            self.trim_command_marks();
        } else if !closed {
            return false;
        }
        self.command_marks_changed();
        true
    }
}
