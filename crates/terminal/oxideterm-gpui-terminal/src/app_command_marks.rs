#[derive(Default)]
struct CommandMarkWindow {
    // The parser acknowledges consecutive clears together, in output order.
    pending_host_clears: u64,
    // Only a running command may still receive a shell result after its rows disappear.
    cleared_alias: Option<(String, String)>,
    // A matching shell execution may already be queued behind the pane submission.
    cleared_submission: Option<Box<TerminalCommandMark>>,
    inference: command_inference::CommandInference,
    // The latest audited input can precede the first shell execution event.
    pending_audit: Option<TerminalCommandMark>,
    // Physical indices stay stable during output bursts. Only a structural
    // mark change needs to materialize the accumulated scrollback eviction.
    origin: usize,
    index: std::cell::OnceCell<Vec<(usize, usize)>>,
    rendered: Option<(Range<usize>, usize, usize)>,
    // Only the open provisional mark needs evidence outside the viewport.
    provisional_prompt: Option<(String, Zeroizing<String>)>,
    pending_copy: Option<(String, render::CommandBlockCopy)>,
    copy_feedback: Option<(render::CommandCopyFeedback, gpui::Task<()>)>,
}

impl TerminalPane {
    fn mark_index(&self) -> &[(usize, usize)] {
        if self.command_marks.is_empty() {
            return &[];
        }
        self.mark_window.index.get_or_init(|| {
            let mut index: Vec<_> = self
                .command_marks
                .iter()
                .enumerate()
                .filter(|(_, m)| !m.stale && !m.is_bookmark())
                .map(|(i, _)| (i, 0))
                .collect();
            index.sort_unstable_by_key(|&(i, _)| (self.command_marks[i].start_line, i));
            let mut end = 0;
            for (i, prefix) in &mut index {
                let mark = &self.command_marks[*i];
                end = end.max(mark.end_line.unwrap_or(usize::MAX).max(mark.start_line));
                *prefix = end;
            }
            index
        })
    }

    fn mark_retained(&self, mark: &TerminalCommandMark) -> bool {
        !mark.stale
            && !mark.is_bookmark()
            && (mark.command_line >= self.mark_window.origin || !mark.inferred())
            && mark
                .end_line
                .is_none_or(|line| line >= self.mark_window.origin)
    }

    fn command_header_visible(&self, mark: &TerminalCommandMark) -> bool {
        self.mark_retained(mark)
            && !self
                .command_folding
                .hides_line(mark.command_line.saturating_sub(self.mark_window.origin))
    }

    fn mark_by_id(&self, id: &str) -> Option<&TerminalCommandMark> {
        self.command_marks
            .iter()
            .rev()
            .find(|m| m.command_id == id && self.mark_retained(m))
    }

    fn mark_candidates(&self, lines: Range<usize>) -> Range<usize> {
        let index = self.mark_index();
        let origin = self.mark_window.origin;
        let end = index.partition_point(|&(i, _)| {
            self.command_marks[i].start_line < lines.end.saturating_add(origin)
        });
        let start =
            index[..end].partition_point(|&(_, last)| last < lines.start.saturating_add(origin));
        start..end
    }

    fn marks_overlapping(
        &self,
        lines: Range<usize>,
    ) -> impl DoubleEndedIterator<Item = &TerminalCommandMark> {
        let first = lines.start.saturating_add(self.mark_window.origin);
        self.mark_index()[self.mark_candidates(lines)]
            .iter()
            .map(|&(i, _)| &self.command_marks[i])
            .filter(move |m| m.end_line.is_none_or(|end| end >= first))
    }

    fn advance_command_origin(&mut self, lines: usize) {
        self.autosuggest_input_start = self.autosuggest_input_start.and_then(|mut start| {
            start.line = start.line.checked_sub(lines)?;
            Some(start)
        });
        self.last_shell_prompt_start_line = self
            .last_shell_prompt_start_line
            .and_then(|line| line.checked_sub(lines));
        if let Some(prompt) = &mut self.ai_command_prompt {
            prompt.prompt_start_line = prompt
                .prompt_start_line
                .and_then(|line| line.checked_sub(lines));
            if let PromptObservation::Returned { line, column } = prompt.observation {
                prompt.observation = match line.checked_sub(lines) {
                    Some(line) => PromptObservation::Returned { line, column },
                    None => PromptObservation::Unknown,
                };
            }
            prompt.start_line = prompt.start_line.saturating_sub(lines);
        }
        self.command_fact_ledger.trim_history(lines);
        if self.command_marks.is_empty() && self.mark_window.pending_audit.is_none() {
            return;
        }
        self.mark_window.origin += lines;
        self.trim_fold_origin(lines);
        self.reconcile_command_selection();
    }

    fn reconcile_command_selection(&mut self) {
        if self.mark_window.inference.reflow {
            return;
        }
        if self
            .selected_command_mark_id
            .as_deref()
            .is_some_and(|id| self.mark_by_id(id).is_none())
        {
            self.set_selected_command_mark(None);
        }
        if self
            .hovered_command_mark_id
            .as_deref()
            .is_some_and(|id| self.mark_by_id(id).is_none())
        {
            self.hovered_command_mark_id = None;
        }
    }

    fn materialize_command_origin(&mut self) {
        let origin = std::mem::take(&mut self.mark_window.origin);
        if origin == 0 {
            return;
        }
        let len = self.command_marks.len();
        // Pending inferred anchors still refer to the pre-resize layout.
        let reflow = self.mark_window.inference.reflow;
        if let Some(mark) = &mut self.mark_window.pending_audit {
            mark.trim_history(origin);
        }
        self.command_marks
            .retain_mut(|m| (reflow && m.inferred()) || m.trim_history(origin));
        if len != self.command_marks.len() {
            self.prune_command_mark_aliases();
        }
        self.command_marks_changed();
    }

    fn physical_mark_window(&self, snapshot: &TerminalSnapshot) -> Range<usize> {
        if let Some(view) = self.logical_viewport() {
            let top = view.rows.first().map_or(0, |r| r.absolute_line);
            let end = view.rows.last().map_or(top, |r| {
                (view.history_size as i64 + i64::from(r.last_grid_line) + 1).max(0) as usize
            });
            return top..end;
        }
        let top = snapshot
            .scrollback_lines
            .saturating_sub(snapshot.display_offset);
        self.command_folding.physical_line(top)
            ..self
                .command_folding
                .physical_line(top + snapshot.lines.len())
    }

    fn mark_display_line(&self, physical: usize) -> usize {
        if let Some(view) = self.logical_viewport() {
            let display = self.displayed_snapshot();
            let top = display
                .scrollback_lines
                .saturating_sub(display.display_offset);
            if view
                .rows
                .first()
                .is_some_and(|r| physical < r.absolute_line)
            {
                return top.saturating_sub(1);
            }
            let line = physical as i64 - view.history_size as i64;
            return top
                + view
                    .rows
                    .partition_point(|r| i64::from(r.last_grid_line) < line);
        }
        self.command_folding.visible_line(physical)
    }

    fn refresh_visible_command_marks(&mut self, snapshot: &TerminalSnapshot) {
        let lines = self.physical_mark_window(snapshot);
        let candidates = self.mark_candidates(lines);
        if candidates.is_empty() {
            if !self.command_marks_render_cache.is_empty() {
                self.command_marks_render_cache = Arc::from([]);
            }
            self.mark_window.rendered = None;
            self.command_marks_render_cache_dirty = false;
            return;
        }
        let origin = self.mark_window.origin;
        let live_end = self.mark_index()[candidates.clone()]
            .iter()
            .rev()
            .map(|&(i, _)| &self.command_marks[i])
            .find(|m| !m.is_closed)
            .map_or(0, |m| self.selectable_command_mark_end_line(m));
        let key = (candidates.clone(), origin, live_end);
        if !self.command_marks_render_cache_dirty
            && self.mark_window.rendered.as_ref() == Some(&key)
        {
            return;
        }
        let interactive = !self.long_line_view_enabled();
        let marks = self.mark_index()[candidates]
            .iter()
            .map(|&(i, _)| &self.command_marks[i])
            .filter(|m| self.command_header_visible(m))
            .map(|source| {
                let mut mark = command_mark_annotation(source);
                let map = |line: usize| self.mark_display_line(line.saturating_sub(origin));
                mark.command_line_clipped |= source.command_line < origin;
                mark.start_line = map(source.start_line);
                mark.command_line = map(source.command_line);
                mark.output_start_line = map(source.output_start_line());
                mark.end_line =
                    Some(self.mark_display_line(self.selectable_command_mark_end_line(source)));
                mark.foldable_output = mark
                    .foldable_output
                    .filter(|_| interactive && !mark.command_line_clipped)
                    .map(|r| map(r.start)..map(r.end));
                mark
            })
            .collect();
        self.command_marks_render_cache = marks;
        self.mark_window.rendered = Some(key);
        self.command_marks_render_cache_dirty = false;
    }

    fn observe_terminal_cwd_action_from_closed_command_mark(
        &mut self,
        mark: &TerminalCommandMark,
        cx: &mut Context<Self>,
    ) {
        if self.apply_pending_cwd_from_closed_command_mark(mark, cx) {
            return;
        }
        if !command_mark_allows_cwd_fallback(mark.exit_code) {
            return;
        }
        if !self.settings.current_directory_awareness_enabled {
            return;
        }
        // OSC 7 owns cwd updates once it has actually reported a cwd. Some
        // shells emit command marks without cwd metadata; keep simple `cd`
        // actions usable for those partially integrated sessions.
        if self.cwd_is_shell_integrated() {
            return;
        }
        let Some(command) = mark.command.as_deref() else {
            return;
        };
        let Some(cwd) = cwd_after_simple_cd_command(command, self.cwd.as_deref()) else {
            return;
        };
        let source = self.command_directory_source(mark, &cwd);
        self.set_command_directory(cwd, source, cx);
    }

    fn command_directory_source(
        &self,
        mark: &TerminalCommandMark,
        path: &str,
    ) -> TerminalWorkingDirectorySource {
        // A selected path or a command closed without a status is a UI hint,
        // not authority to navigate a remote browser. Resolve relative paths
        // only against a directory already confirmed by this shell.
        if mark.is_closed
            && !mark.stale
            && mark.closed_by == Some(TerminalCommandMarkClosedBy::ShellIntegration)
            && mark.exit_code == Some(0)
            && let Some(command) = mark.command.as_deref()
            && cwd_after_simple_cd_command(command, self.confirmed_directory_base()).as_deref()
                == Some(path)
        {
            return TerminalWorkingDirectorySource::ConfirmedCommand;
        }
        TerminalWorkingDirectorySource::VisibleCommand
    }

    fn confirmed_directory_base(&self) -> Option<&str> {
        match self.cwd_source? {
            TerminalWorkingDirectorySource::ShellIntegration
            | TerminalWorkingDirectorySource::ConfirmedCommand => self.cwd.as_deref(),
            _ => None,
        }
    }

    pub fn confirmed_working_directory(&self) -> Option<&str> {
        if self.pending_cwd.is_some() || self.terminal_exited || self.ssh_reconnect_pending() {
            return None;
        }
        self.confirmed_directory_base()
    }

    fn apply_pending_cwd_from_closed_command_mark(
        &mut self,
        mark: &TerminalCommandMark,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(command) = mark.command.as_deref().map(str::trim) else {
            return false;
        };
        let Some(pending) = self
            .pending_cwd
            .take_if(|pending| command == pending.command)
        else {
            return false;
        };

        if command_mark_allows_cwd_fallback(mark.exit_code) {
            let source = self.command_directory_source(mark, &pending.path);
            self.set_command_directory(pending.path, source, cx);
        } else {
            cx.notify();
        }
        true
    }

    pub fn begin_command_mark(
        &mut self,
        command: &str,
        source: TerminalCommandMarkDetectionSource,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.begin_command_mark_with_parent(command, source, None, cx)
    }

    pub fn begin_command_mark_with_parent(
        &mut self,
        command: &str,
        source: TerminalCommandMarkDetectionSource,
        parent_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let command = command.trim();
        if command.is_empty() {
            return None;
        }
        // Independently observed submissions (e.g. an OSC 7 prompt with
        // audit enabled) keep their original audit path. Only verified echo
        // or a protocol event may supply their visual PTY range.
        let audit_only = source == TerminalCommandMarkDetectionSource::UserInputObserved
            && self.supports_command_inference();
        let (boundary, mut audit) = {
            let terminal = self.terminal.lock();
            if !command_mark_ui_available(true, terminal.maintenance_mode()) {
                return None;
            }
            (
                terminal.try_command_boundary(!audit_only),
                terminal.audit_context(),
            )
        };
        let (grid, start_line, command_line, prompt) = match boundary {
            Some((grid, start, line, prompt)) => (Some(grid), start, line, prompt),
            None => {
                // A busy producer must not delay dispatch. This provisional
                // position is display-only until the shell supplies an anchor.
                let line = self.absolute_cursor_line();
                (None, self.prompt_block_start_line(line), line, None)
            }
        };
        self.materialize_command_origin();
        let now = now_millis();
        if !audit_only {
            self.retire_inference();
            self.close_open_command_marks_before(
                start_line,
                TerminalCommandMarkClosedBy::NextCommand,
                TerminalCommandMarkConfidence::High,
                cx,
            );
        }

        let mark = TerminalCommandMark {
            command_id: next_command_mark_id(),
            command: Some(command.into()),
            grid,
            start_line,
            command_line,
            command_line_clipped: false,
            output_start: None,
            output_end: None,
            end_line: None,
            is_closed: false,
            closed_by: None,
            exit_code: None,
            duration_ms: None,
            detection_source: source,
            submitted_by: None,
            confidence: command_mark_confidence(source),
            output_confidence: TerminalCommandMarkConfidence::Unknown,
            stale: false,
            started_at: now,
            finished_at: None,
        };
        let command_id = mark.command_id.clone();
        if audit_only {
            self.command_fact_ledger.set_audit_context(audit);
            self.command_fact_ledger.create_from_mark(&mark);
            self.mark_window.pending_audit = Some(mark);
            return Some(command_id);
        }
        self.mark_window.pending_audit = None;
        // User submissions can already be echoed; injected commands may still
        // be at the bare prompt. Never retain the command row or a pending draft.
        self.mark_window.provisional_prompt = prompt.as_deref().and_then(|row| {
            let prefix = mark.echo_prompt_prefix(row).or_else(|| {
                (source != TerminalCommandMarkDetectionSource::UserInputObserved
                    && is_prompt_candidate(row.trim_end()))
                .then_some(row.as_str())
            })?;
            (!prefix.trim().is_empty() && prefix.len() <= MAX_PROMPT_BYTES)
                .then(|| (command_id.clone(), Zeroizing::new(prefix.to_owned())))
        });
        // Retain only the current AI command's prompt, independently of the exit ledger.
        self.ai_command_prompt = if source == TerminalCommandMarkDetectionSource::Ai {
            let prompt_start_line = self
                .last_shell_prompt_start_line
                .filter(|&line| !self.command_reflow_pending && line <= command_line);
            let prompt =
                prompt.and_then(|text| captured_ai_prompt(text, prompt_start_line.is_some()));
            let target_path = prompt
                .as_deref()
                .and_then(|text| cd_prompt_target(command, text));
            Some(AiCommandPrompt {
                command_id: command_id.clone(),
                prompt_start_line,
                start_line: command_line,
                start_output_generation: self.terminal_output_generation,
                prompt,
                target_path,
                observation: PromptObservation::Unknown,
            })
        } else {
            None
        };
        if let (Some(context), Some(parent_id)) = (&mut audit, parent_id) {
            context.parent_id = Some(parent_id.to_string());
        }
        self.command_fact_ledger.set_audit_context(audit);
        self.command_fact_ledger.create_from_mark(&mark);
        self.command_marks.push(mark);
        self.command_marks_changed();
        self.trim_command_marks();
        cx.notify();
        Some(command_id)
    }
}
impl TerminalPane {
    fn absolute_cursor_line(&self) -> usize {
        self.snapshot
            .scrollback_lines
            .saturating_add(self.snapshot.cursor_row)
            .saturating_sub(self.snapshot.display_offset)
    }

    fn prompt_block_start_line(&self, command_line: usize) -> usize {
        if !self
            .line_text(command_line)
            .is_some_and(is_likely_prompt_input_line)
        {
            return command_line;
        }

        let mut start_line = command_line;
        let min_line = command_line.saturating_sub(3);
        for line in (min_line..command_line).rev() {
            if !self
                .line_text(line)
                .is_some_and(is_likely_prompt_preamble_line)
            {
                break;
            }
            start_line = line;
        }
        start_line
    }

    fn mark_start(&self, mark: &TerminalCommandMark) -> usize {
        mark.start_line.saturating_sub(self.mark_window.origin)
    }

    pub(crate) fn selectable_command_mark_end_line(&self, mark: &TerminalCommandMark) -> usize {
        let start = self.mark_start(mark);
        if let Some(end_line) = mark.end_line {
            return end_line.saturating_sub(self.mark_window.origin).max(start);
        }
        if mark.output_start.is_some() {
            return self.absolute_cursor_line().max(start);
        }
        let prefix = self
            .mark_window
            .provisional_prompt
            .as_ref()
            .filter(|(id, _)| id == &mark.command_id)
            .map(|(_, prefix)| prefix.as_str());
        mark.provisional_snapshot_end(&self.snapshot, self.mark_window.origin, prefix)
            .saturating_sub(1)
            .max(start)
    }

    pub(crate) fn absolute_line_for_position(&self, position: Point<Pixels>) -> usize {
        let point = self.terminal_point_for_position(position);
        self.displayed_absolute_line(point.row)
    }

    pub(crate) fn command_mark_id_at_absolute_line(&self, absolute_line: usize) -> Option<String> {
        self.command_at_line(absolute_line).map(str::to_owned)
    }

    fn command_at_line(&self, absolute_line: usize) -> Option<&str> {
        if !self.command_actions_available(self.render_mode) {
            return None;
        }
        self.marks_overlapping(absolute_line..absolute_line.saturating_add(1))
            .rev()
            .find(|mark| {
                self.command_header_visible(mark)
                    && absolute_line <= self.selectable_command_mark_end_line(mark)
            })
            .map(|mark| mark.command_id.as_str())
    }

    pub(crate) fn command_mark_start_line(&self, command_mark_id: &str) -> Option<usize> {
        self.mark_by_id(command_mark_id)
            .filter(|mark| self.command_header_visible(mark))
            .map(|mark| self.mark_start(mark))
    }

    pub(crate) fn context_menu_navigation_line(
        &self,
        reference_line: usize,
        command_mark_id: Option<&str>,
    ) -> usize {
        let Some(mark) = command_mark_id.and_then(|id| self.mark_by_id(id)) else {
            return reference_line;
        };
        // Right-clicking anywhere in a command's output should let "Previous command"
        // jump back to that command's own input line, while clicking on its prompt/input
        // header (or clipped output whose input line was evicted from scrollback) anchors
        // navigation at `start_line` so it advances to an earlier command.
        let stored = reference_line.saturating_add(self.mark_window.origin);
        if !mark.command_line_clipped
            && mark.command_line >= self.mark_window.origin
            && stored > mark.command_line
            && stored >= mark.output_start_line()
        {
            reference_line
        } else {
            self.mark_start(mark)
        }
    }

    pub(crate) fn command_mark_has_command_text(&self, command_mark_id: Option<&str>) -> bool {
        command_mark_id
            .and_then(|id| self.mark_by_id(id))
            .and_then(TerminalCommandMark::copyable_command)
            .is_some()
    }

    pub(crate) fn previous_command_mark_id_before_line(
        &self,
        absolute_line: usize,
    ) -> Option<String> {
        if !self.command_actions_available(self.render_mode) {
            return None;
        }
        let marks = self.mark_index();
        let end = marks
            .partition_point(|&(i, _)| self.mark_start(&self.command_marks[i]) < absolute_line);
        marks[..end]
            .iter()
            .rev()
            .map(|&(i, _)| &self.command_marks[i])
            .find(|mark| self.command_header_visible(mark))
            .map(|mark| mark.command_id.clone())
    }

    pub(crate) fn next_command_mark_id_after_line(&self, absolute_line: usize) -> Option<String> {
        if !self.command_actions_available(self.render_mode) {
            return None;
        }
        let marks = self.mark_index();
        let start = marks
            .partition_point(|&(i, _)| self.mark_start(&self.command_marks[i]) <= absolute_line);
        marks[start..]
            .iter()
            .map(|&(i, _)| &self.command_marks[i])
            .find(|mark| self.command_header_visible(mark))
            .map(|mark| mark.command_id.clone())
    }

    pub(crate) fn copy_command_mark_command_to_clipboard(
        &mut self,
        command_mark_id: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if !self.command_actions_available(self.render_mode) {
            return;
        }
        if let Some(command) = command_mark_id
            .and_then(|id| self.mark_by_id(id))
            .and_then(TerminalCommandMark::copyable_command)
        {
            cx.write_to_clipboard(ClipboardItem::new_string(command.to_owned()));
        }
    }

    fn set_selected_command_mark(&mut self, selected: Option<String>) -> bool {
        if self.selected_command_mark_id == selected {
            return false;
        }
        // The retry and its feedback timer belong to this selection only.
        self.mark_window.pending_copy = None;
        self.mark_window.copy_feedback = None;
        self.selected_command_mark_id = selected;
        true
    }

    pub(crate) fn select_command_mark_by_id(
        &mut self,
        command_mark_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let selected = command_mark_id.filter(|id| self.mark_by_id(id).is_some());
        if self.set_selected_command_mark(selected) {
            cx.notify();
        }
    }

    pub(crate) fn jump_to_command_mark_from_context_menu(
        &mut self,
        reference_line: usize,
        direction: TerminalCommandNavigationDirection,
        cx: &mut Context<Self>,
    ) {
        let target_id = match direction {
            TerminalCommandNavigationDirection::Previous => {
                self.previous_command_mark_id_before_line(reference_line)
            }
            TerminalCommandNavigationDirection::Next => {
                self.next_command_mark_id_after_line(reference_line)
            }
        };
        if let Some(target_id) = target_id {
            self.jump_to_command_mark(target_id, cx);
        }
    }

    fn jump_to_command_mark(&mut self, target_id: String, cx: &mut Context<Self>) {
        if !self.command_actions_available(self.render_mode) {
            return;
        }
        let Some(target_line) = self.command_mark_start_line(&target_id) else {
            return;
        };
        self.set_selected_command_mark(Some(target_id));
        self.scroll_to_absolute_line(target_line, cx);
    }

    fn scroll_to_absolute_line(&mut self, absolute_line: usize, cx: &mut Context<Self>) {
        let desired_row = (self.snapshot.rows / 3).max(1);
        if self.long_line_view_active() {
            let line = absolute_line as i32 - self.snapshot.scrollback_lines as i32;
            self.seek_long_lines(Some(line), -(desired_row as i32));
            cx.notify();
            return;
        }
        if self.folding_active() {
            self.clear_smooth_scroll_remainder();
            self.request_fold_scroll(absolute_line, desired_row, false);
            cx.notify();
            return;
        }
        let target_offset = self
            .visible_scroll_history()
            .saturating_add(desired_row)
            .saturating_sub(self.command_folding.visible_line(absolute_line))
            .min(self.visible_scroll_history());
        let target_offset = self.physical_scroll_offset(target_offset);
        let snapshot = {
            let mut terminal = self.terminal.lock();
            terminal.scroll_to_display_offset(target_offset);
            terminal.snapshot_consuming_damage()
        };
        self.clear_smooth_scroll_remainder();
        self.snapshot = self.stamp_snapshot(snapshot);
        cx.notify();
    }

    fn line_text(&self, absolute_line: usize) -> Option<String> {
        let viewport_start = self
            .snapshot
            .scrollback_lines
            .saturating_sub(self.snapshot.display_offset);
        let row = absolute_line.checked_sub(viewport_start)?;
        self.snapshot.lines.get(row).map(|line| line.text())
    }

    fn close_open_command_marks_before(
        &mut self,
        next_start_line: usize,
        closed_by: TerminalCommandMarkClosedBy,
        output_confidence: TerminalCommandMarkConfidence,
        cx: &mut Context<Self>,
    ) {
        let now = now_millis();
        let mut closed_marks = Vec::new();
        for mark in self.command_marks.iter_mut().rev() {
            if mark.is_bookmark() {
                continue;
            }
            if mark.is_closed || mark.inferred() {
                break;
            }
            mark.is_closed = true;
            mark.closed_by = Some(closed_by);
            mark.output_confidence = output_confidence;
            mark.end_line = Some(mark.start_line.max(next_start_line.saturating_sub(1)));
            mark.finished_at = Some(now);
            mark.duration_ms = Some(now.saturating_sub(mark.started_at));
            self.command_fact_ledger.close_from_mark(mark);
            closed_marks.push(mark.clone());
        }
        for mark in closed_marks {
            // User-input command marks do not carry shell exit status, but a
            // later command boundary still proves the previous command returned
            // to the shell. The cwd parser remains restricted to simple `cd`.
            self.observe_terminal_cwd_action_from_closed_command_mark(&mark, cx);
        }
        self.command_marks_changed();
    }

    pub(crate) fn reset_command_marks_for_terminal_reset(&mut self) {
        self.invalidate_open_marks(TerminalCommandMarkClosedBy::TerminalReset);
        self.clear_visual_command_marks();
    }

    fn clear_host_command_marks(&mut self) {
        self.materialize_command_origin();
        let pending = self.mark_window.pending_host_clears + 1;
        let mut alias = self.mark_window.cleared_alias.take();
        let mut submission = self.mark_window.cleared_submission.take();
        if let Some(mark) = self.mark_window.pending_audit.take() {
            submission = Some(Box::new(mark));
        } else if let Some(mark) = self
            .command_marks
            .drain(..)
            .rev()
            .find(|m| !m.is_closed && !m.inferred())
        {
            if mark.detection_source == TerminalCommandMarkDetectionSource::ShellIntegration {
                alias = self.command_mark_id_aliases.iter().find_map(|(shell, id)| {
                    (id == &mark.command_id).then(|| (shell.clone(), id.clone()))
                });
            } else {
                submission = Some(Box::new(mark));
            }
        }
        if let Some(prompt) = &mut self.ai_command_prompt {
            prompt.observation = PromptObservation::Unknown;
            prompt.prompt_start_line = None;
        }
        self.clear_visual_command_marks();
        self.mark_window.pending_host_clears = pending;
        self.mark_window.cleared_alias = alias;
        self.mark_window.cleared_submission = submission;
        self.command_fact_ledger.reflow_visual_ranges(&[]);
        self.autosuggest_input_start = None;
        self.last_shell_prompt_start_line = None;
        if self.input_tracker.recovered_from_screen {
            self.input_tracker.invalidate();
            self.input_tracker.screen_recovery_allowed = true;
            self.close_suggestion_popup();
        }
    }

    fn record_cleared_command_event(&mut self, event: TerminalCommandMarkEvent) {
        match event {
            TerminalCommandMarkEvent::Created(mut mark) => {
                if let Some(candidate) = self.mark_window.cleared_submission.take()
                    && let Some(source) = self.matching_submission_source(&candidate, &mark)
                {
                    let shell = std::mem::replace(&mut mark.command_id, candidate.command_id);
                    self.mark_window.cleared_alias = Some((shell, mark.command_id.clone()));
                    mark.submitted_by = Some(source);
                }
                // A queued execution predates any new pane submission. Keep its
                // audit trail without closing or highlighting the new command.
                let mut live = crate::command_facts::PaneFacts::default();
                let submitted =
                    !self.command_marks.is_empty() || self.mark_window.pending_audit.is_some();
                if submitted {
                    self.command_fact_ledger.swap_pane(&mut live);
                }
                self.command_fact_ledger
                    .set_audit_context(self.terminal.lock().audit_context());
                self.command_fact_ledger.create_from_mark(&mark);
                if submitted {
                    self.command_fact_ledger.swap_pane(&mut live);
                } else {
                    self.command_fact_ledger.reflow_visual_ranges(&[]);
                }
            }
            TerminalCommandMarkEvent::Closed(mark) => self.close_cleared_command(mark),
            _ => {}
        }
    }

    fn close_cleared_command(&mut self, mut mark: TerminalCommandMark) {
        if let Some((_, id)) = self
            .mark_window
            .cleared_alias
            .take_if(|(shell, _)| *shell == mark.command_id)
        {
            mark.command_id = id;
        }
        self.command_fact_ledger.close_from_mark(&mark);
    }

    fn invalidate_open_marks(&mut self, reason: TerminalCommandMarkClosedBy) {
        self.mark_window.cleared_submission = None;
        self.mark_window.pending_audit = None;
        self.retire_inference();
        self.materialize_command_origin();
        self.ai_command_prompt = None;
        let now = now_millis();
        let fallback_end_line = self.absolute_cursor_line();
        for mark in &mut self.command_marks {
            if mark.is_closed {
                continue;
            }
            // Preserve the durable command fact while closing any command that
            // was active when its visual terminal coordinates were reset.
            mark.is_closed = true;
            mark.closed_by = Some(reason);
            mark.output_confidence = TerminalCommandMarkConfidence::Unknown;
            mark.end_line = Some(fallback_end_line.max(mark.start_line));
            mark.finished_at = Some(now);
            mark.duration_ms = Some(now.saturating_sub(mark.started_at));
            mark.stale = true;
            self.command_fact_ledger.close_from_mark(mark);
        }
        self.command_fact_ledger.invalidate_open(reason);
        self.command_marks_changed();
    }

    pub(crate) fn clear_visual_command_marks(&mut self) {
        // Saved-history clear starts a new terminal line-coordinate epoch.
        self.clear_visual_command_mark_ranges();
        self.command_mark_id_aliases.clear();
    }

    fn clear_visual_command_mark_ranges(&mut self) {
        self.command_reflow_pending = false;
        self.command_folding = command_folding::CommandFolding::default();
        self.mark_window = CommandMarkWindow::default();
        self.command_marks.clear();
        self.command_marks_render_cache_dirty = true;
        self.selected_command_mark_id = None;
        self.hovered_command_mark_id = None;
    }

    fn shell_integration_dedup_candidate(
        &self,
        mark: &TerminalCommandMark,
    ) -> Option<(usize, TerminalCommandMarkDetectionSource)> {
        // Only the latest outstanding submission can be adopted. Never
        // search past a completed command for an older identical string.
        let (index, candidate) = self
            .command_marks
            .iter()
            .enumerate()
            .rev()
            .find(|(_, m)| !m.is_bookmark())?;
        Some((index, self.matching_submission_source(candidate, mark)?))
    }

    fn matching_submission_source(
        &self,
        candidate: &TerminalCommandMark,
        mark: &TerminalCommandMark,
    ) -> Option<TerminalCommandMarkDetectionSource> {
        if candidate.inferred()
            || candidate.is_closed
            || candidate.stale
            || candidate.command_line_clipped
            || candidate.detection_source == TerminalCommandMarkDetectionSource::ShellIntegration
            || mark.stale
            || mark.command_line_clipped
            || mark.confidence != TerminalCommandMarkConfidence::High
            || mark.start_line.abs_diff(candidate.start_line) > COMMAND_MARK_DEDUP_LINE_DISTANCE
            || mark.started_at.abs_diff(candidate.started_at) > COMMAND_MARK_DEDUP_WINDOW_MS
        {
            return None;
        }
        let submitted = candidate.command.as_deref()?.trim();
        if submitted.is_empty() {
            return None;
        }
        if let (Some(before), Some(after)) = (&candidate.grid, &mark.grid)
            && !after.covers_submission(before)
        {
            return None;
        }
        if let Some(command) = mark.copyable_command() {
            let extracted = command.trim();
            if submitted == extracted {
                return Some(candidate.detection_source);
            }
            // Right prompts (e.g. fish_right_prompt / RPROMPT) sit on the same row
            // between OSC 133 B and C, appending >= 2 spaces and the right prompt.
            let rest = extracted.strip_prefix(submitted)?;
            if !rest.starts_with("  ") || !right_prompt_clock(rest.trim_start_matches(' ')) {
                return None;
            }
        }
        let echoed = mark
            .grid
            .as_ref()?
            .echo_prompt(submitted, right_prompt_clock)?;
        if candidate.detection_source == TerminalCommandMarkDetectionSource::UserInputObserved {
            return (candidate.command_line == mark.command_line
                && command_inference::shell_prompt(echoed))
            .then_some(candidate.detection_source);
        }
        // Some shells emit OSC 133 C without B (or capture a right prompt between B and C).
        // Neither timing nor a nearby line alone proves that this boundary belongs to the AI submission.
        let prompt = self.ai_command_prompt.as_ref()?;
        if candidate.detection_source != TerminalCommandMarkDetectionSource::Ai
            || candidate.command_id != prompt.command_id
            || candidate.grid.is_none()
            || candidate.command_line != mark.command_line
        {
            return None;
        }
        let expected = prompt.prompt.as_deref()?;
        (expected.as_str() == echoed || same_prompt_except_clock(expected, echoed))
            .then_some(candidate.detection_source)
    }

    fn trim_command_marks(&mut self) {
        while self.command_marks.len() > MAX_COMMAND_MARKS_PER_PANE {
            // Bookmarks inside a running command cannot evict its alias.
            let at = self
                .command_marks
                .iter()
                .position(|m| m.is_closed)
                .unwrap_or(0);
            let removed = self.command_marks.remove(at);
            if !self.command_mark_id_aliases.is_empty() {
                self.command_mark_id_aliases
                    .retain(|_, id| id != &removed.command_id);
            }
            if self.selected_command_mark_id.as_ref() == Some(&removed.command_id) {
                self.set_selected_command_mark(None);
            }
            if self.hovered_command_mark_id.as_ref() == Some(&removed.command_id) {
                self.hovered_command_mark_id = None;
            }
        }
    }
}
impl TerminalPane {
    fn prune_command_mark_aliases(&mut self) {
        if self.command_mark_id_aliases.is_empty() {
            return;
        }
        let retained: HashSet<&str> = self
            .command_marks
            .iter()
            .map(|mark| mark.command_id.as_str())
            .collect();
        self.command_mark_id_aliases
            .retain(|_, id| retained.contains(id.as_str()));
    }

    fn apply_reflowed_command_marks(
        &mut self,
        cols: usize,
        rows: usize,
        mut marks: Vec<TerminalCommandMark>,
    ) {
        let submissions: HashMap<&str, _> = self
            .command_marks
            .iter()
            .filter(|mark| mark.submitted_by.is_some())
            .map(|mark| (mark.command_id.as_str(), mark))
            .collect();
        for mark in &mut marks {
            if let Some(id) = self.command_mark_id_aliases.get(&mark.command_id) {
                mark.command_id = id.clone();
            }
            if let Some(old) = submissions.get(mark.command_id.as_str()) {
                mark.submitted_by = old.submitted_by;
                if (mark.submitted_by == Some(TerminalCommandMarkDetectionSource::Ai)
                    && old.command.is_some())
                    || mark.command.is_none()
                {
                    mark.command = old.command.clone();
                }
            }
        }
        // Parser events contain only protocol marks. The pane rebases
        // visual-only anchors once the producer releases the grid.
        self.mark_window.inference.reflow = false;
        for old in self.command_marks.iter().filter(|mark| mark.inferred()) {
            marks.push(old.clone());
            self.mark_window.inference.reflow = true;
        }
        let retained: HashSet<&str> = marks.iter().map(|mark| mark.command_id.as_str()).collect();
        self.command_mark_id_aliases
            .retain(|_, id| retained.contains(id.as_str()));
        let mut pending = None;
        for old in &mut self.command_marks {
            if !old.is_closed && !retained.contains(old.command_id.as_str()) {
                if self
                    .ai_command_prompt
                    .as_ref()
                    .is_some_and(|p| p.command_id == old.command_id)
                {
                    // Losing the visual range is not evidence that the process exited.
                    // Keep the fact open until a real boundary or reset retires it.
                    old.stale = true;
                    old.grid = None;
                    pending = Some(old.clone());
                    continue;
                }
                old.is_closed = true;
                old.stale = true;
                old.closed_by = Some(TerminalCommandMarkClosedBy::TerminalReset);
                old.output_confidence = TerminalCommandMarkConfidence::Unknown;
                old.finished_at = Some(now_millis());
                self.command_fact_ledger.close_from_mark(old);
            }
        }
        self.command_fact_ledger.reflow_visual_ranges(&marks);
        if let Some(prompt) = &mut self.ai_command_prompt
            && let Some(mark) = marks
                .iter()
                .find(|mark| mark.command_id == prompt.command_id)
        {
            prompt.prompt_start_line = Some(mark.start_line);
            prompt.start_line = mark.command_line;
        }
        marks.extend(pending);
        self.command_marks = marks;
        self.command_reflow_pending =
            self.last_pty_resize
                .is_some_and(|(expected_cols, expected_rows, _, _)| {
                    (cols, rows) != (expected_cols, expected_rows)
                });
        self.snapshot_dirty = true;
        self.clear_smooth_scroll_remainder();
    }
}
fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

fn next_command_mark_id() -> String {
    // Shell integration has its own sequence and can emit C in the same millisecond.
    format!(
        "term-cmd-ui-{}-{}",
        now_millis(),
        NEXT_COMMAND_MARK_ID.fetch_add(1, Ordering::Relaxed)
    )
}

fn command_mark_confidence(
    source: TerminalCommandMarkDetectionSource,
) -> TerminalCommandMarkConfidence {
    match source {
        TerminalCommandMarkDetectionSource::Heuristic
        | TerminalCommandMarkDetectionSource::UserInputObserved => {
            TerminalCommandMarkConfidence::Low
        }
        TerminalCommandMarkDetectionSource::CommandBar
        | TerminalCommandMarkDetectionSource::QuickCommand
        | TerminalCommandMarkDetectionSource::Ai
        | TerminalCommandMarkDetectionSource::Broadcast
        | TerminalCommandMarkDetectionSource::ShellIntegration => {
            TerminalCommandMarkConfidence::High
        }
    }
}

fn is_likely_prompt_input_line(text: String) -> bool {
    let trimmed = text.trim();
    trimmed.is_empty()
        || trimmed.chars().next().is_some_and(|ch| {
            matches!(
                ch,
                '❯' | '➜' | 'λ' | '>' | '$' | '#' | '%' | '❮' | '›' | '»'
            )
        })
}

fn is_likely_prompt_preamble_line(text: String) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }

    let has_private_use_glyph = trimmed
        .chars()
        .any(|ch| ('\u{e000}'..='\u{f8ff}').contains(&ch));
    let has_powerline_glyph = trimmed
        .chars()
        .any(|ch| matches!(ch, '' | '' | '' | ''));
    let has_ruler = has_repeated_ruler(trimmed);
    let has_clock = has_clock_like_text(trimmed);
    let has_prompt_context = trimmed.contains('@')
        || trimmed.contains('~')
        || trimmed.contains('/')
        || trimmed.contains('$');

    has_powerline_glyph
        || (has_private_use_glyph && (has_clock || has_ruler || has_prompt_context))
        || (has_ruler && (has_clock || has_prompt_context))
}

fn has_repeated_ruler(text: &str) -> bool {
    let mut count = 0;
    for ch in text.chars() {
        if matches!(ch, '·' | '•' | '∙' | '.') {
            count += 1;
            if count >= 6 {
                return true;
            }
        } else {
            count = 0;
        }
    }
    false
}

fn has_clock_like_text(text: &str) -> bool {
    text.split(|ch: char| !ch.is_ascii_digit() && ch != ':')
        .any(|part| {
            let pieces = part.split(':').collect::<Vec<_>>();
            match pieces.as_slice() {
                [hour, minute] | [hour, minute, ..] => {
                    (1..=2).contains(&hour.len()) && minute.len() == 2
                }
                _ => false,
            }
        })
}

#[derive(Default)]
struct TerminalInputTracker {
    value: String,
    cursor_index: usize,
    untracked: bool,
    screen_recovery_allowed: bool,
    recovered_from_screen: bool,
    recovered_input_edited: bool,
}

impl Drop for TerminalInputTracker {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.value);
    }
}

impl TerminalInputTracker {
    fn tracked_state(&self) -> Option<TerminalAutosuggestInputState> {
        // Screen recovery is for suggestions; other editing and submission consumers
        // still require a line reconstructed entirely from observed user input.
        (!self.untracked && !self.recovered_from_screen).then(|| self.state())
    }

    fn state(&self) -> TerminalAutosuggestInputState {
        TerminalAutosuggestInputState {
            value: self.value.clone(),
            cursor_index: self.cursor_index,
            is_cursor_at_end: self.cursor_index == self.value.len(),
        }
    }

    fn apply_input(&mut self, bytes: &[u8]) -> (Option<String>, bool) {
        if bytes.is_empty() {
            return (None, false);
        }
        if !self.untracked
            && let Ok(text) = std::str::from_utf8(bytes)
            && text.chars().all(is_printable_input)
        {
            self.recovered_input_edited |= self.recovered_from_screen;
            self.value.insert_str(self.cursor_index, text);
            self.cursor_index += text.len();
            return (None, true);
        }

        // Compound edits can restore both the original length and cursor while
        // changing the text. Only these inputs need a before/after comparison.
        let previous = Zeroizing::new(self.value.clone());
        let cursor = self.cursor_index;
        let command = self.apply_bytes(bytes);
        (
            command,
            self.cursor_index != cursor || self.value != *previous,
        )
    }

    fn apply_bytes(&mut self, bytes: &[u8]) -> Option<String> {
        if self.recovered_from_screen && !bytes.is_empty() {
            self.recovered_input_edited = true;
        }
        let data = String::from_utf8_lossy(bytes);
        if data.contains("\u{1b}[200~") || data.contains("\u{1b}[201~") {
            self.invalidate();
            return None;
        }

        let mut completed_command = None;
        let chars = Zeroizing::new(data.chars().collect::<Vec<_>>());
        let mut index = 0;
        while index < chars.len() {
            let ch = chars[index];
            // History/completion is rendered by the shell, not echoed from these
            // bytes. Do not record search terms or subsequent edits as a command.
            if self.untracked && !matches!(ch, '\r' | '\n' | '\u{3}') {
                if matches!(ch, '\u{12}' | '\u{13}' | '\t')
                    || (ch == '\u{1b}' && !history_arrow_sequence(&chars[index..]))
                {
                    self.screen_recovery_allowed = false;
                }
                index += 1;
                continue;
            }
            match ch {
                '\r' | '\n' => {
                    if !self.recovered_from_screen && !self.value.trim().is_empty() {
                        completed_command = Some(self.value.clone());
                    }
                    self.reset();
                    index += 1;
                }
                '\u{3}' => {
                    self.reset();
                    index += 1;
                }
                '\u{10}' | '\u{e}' => {
                    self.invalidate();
                    self.screen_recovery_allowed = true;
                    index += 1;
                }
                '\u{12}' | '\u{13}' | '\t' => {
                    self.invalidate();
                    index += 1;
                }
                '\u{15}' => {
                    self.value = self.value[self.cursor_index..].to_string();
                    self.cursor_index = 0;
                    index += 1;
                }
                '\u{b}' => {
                    self.value.truncate(self.cursor_index);
                    index += 1;
                }
                '\u{1}' => {
                    self.cursor_index = 0;
                    index += 1;
                }
                '\u{5}' => {
                    self.cursor_index = self.value.len();
                    index += 1;
                }
                '\u{7f}' | '\u{8}' => {
                    self.backspace();
                    index += 1;
                }
                '\u{1b}' => {
                    if history_arrow_sequence(&chars[index..]) {
                        self.invalidate();
                        self.screen_recovery_allowed = true;
                        index += 3;
                        continue;
                    }
                    let consumed = self.apply_escape_sequence(&chars[index..]);
                    if consumed > 0 {
                        index += consumed;
                    } else {
                        self.invalidate();
                        index += 1;
                    }
                }
                _ if is_printable_input(ch) => {
                    self.insert(ch);
                    index += 1;
                }
                _ => index += 1,
            }
        }
        completed_command
    }

    fn reset(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.value);
        self.cursor_index = 0;
        self.untracked = false;
        self.screen_recovery_allowed = false;
        self.recovered_from_screen = false;
        self.recovered_input_edited = false;
    }

    fn recover(&mut self, value: zeroize::Zeroizing<String>) {
        self.reset();
        self.value.push_str(&value);
        self.cursor_index = self.value.len();
        self.recovered_from_screen = true;
    }

    fn invalidate(&mut self) {
        self.reset();
        self.untracked = true;
    }

    fn insert(&mut self, ch: char) {
        self.value.insert(self.cursor_index, ch);
        self.cursor_index += ch.len_utf8();
    }

    fn backspace(&mut self) {
        if self.cursor_index == 0 {
            return;
        }
        let Some((previous_index, _)) = self.value[..self.cursor_index].char_indices().last()
        else {
            return;
        };
        self.value.drain(previous_index..self.cursor_index);
        self.cursor_index = previous_index;
    }

    fn apply_escape_sequence(&mut self, chars: &[char]) -> usize {
        if starts_with_chars(chars, &['\u{1b}', '[', 'D'])
            || starts_with_chars(chars, &['\u{1b}', 'O', 'D'])
        {
            self.cursor_index = previous_char_boundary(&self.value, self.cursor_index);
            return 3;
        }
        if starts_with_chars(chars, &['\u{1b}', '[', 'C'])
            || starts_with_chars(chars, &['\u{1b}', 'O', 'C'])
        {
            self.cursor_index = next_char_boundary(&self.value, self.cursor_index);
            return 3;
        }
        if starts_with_chars(chars, &['\u{1b}', '[', 'H'])
            || starts_with_chars(chars, &['\u{1b}', 'O', 'H'])
        {
            self.cursor_index = 0;
            return 3;
        }
        if starts_with_chars(chars, &['\u{1b}', '[', '1', '~'])
            || starts_with_chars(chars, &['\u{1b}', '[', '7', '~'])
        {
            self.cursor_index = 0;
            return 4;
        }
        if starts_with_chars(chars, &['\u{1b}', '[', 'F'])
            || starts_with_chars(chars, &['\u{1b}', 'O', 'F'])
        {
            self.cursor_index = self.value.len();
            return 3;
        }
        if starts_with_chars(chars, &['\u{1b}', '[', '4', '~'])
            || starts_with_chars(chars, &['\u{1b}', '[', '8', '~'])
        {
            self.cursor_index = self.value.len();
            return 4;
        }
        if starts_with_chars(chars, &['\u{1b}', '[', '3', '~']) {
            if self.cursor_index < self.value.len() {
                let next = next_char_boundary(&self.value, self.cursor_index);
                self.value.drain(self.cursor_index..next);
            }
            return 4;
        }
        0
    }
}

fn history_arrow_sequence(chars: &[char]) -> bool {
    matches!(chars, ['\u{1b}', '[' | 'O', 'A' | 'B', ..])
}

fn starts_with_chars(chars: &[char], prefix: &[char]) -> bool {
    chars.len() >= prefix.len() && chars.iter().zip(prefix).all(|(left, right)| left == right)
}

fn previous_char_boundary(value: &str, cursor_index: usize) -> usize {
    value[..cursor_index]
        .char_indices()
        .last()
        .map(|(index, _)| index)
        .unwrap_or(0)
}

fn next_char_boundary(value: &str, cursor_index: usize) -> usize {
    if cursor_index >= value.len() {
        return value.len();
    }
    value[cursor_index..]
        .char_indices()
        .nth(1)
        .map(|(offset, _)| cursor_index + offset)
        .unwrap_or(value.len())
}

fn is_printable_input(ch: char) -> bool {
    let code = ch as u32;
    code >= 0x20 && code != 0x7f
}

fn command_mark_allows_cwd_fallback(exit_code: Option<i32>) -> bool {
    // Some shells do not expose exit status through shell integration or user
    // input observation. Treat an absent status as an unknown-but-complete
    // command boundary, while still rejecting explicit failures.
    matches!(exit_code, None | Some(0))
}

pub(super) fn cwd_after_simple_cd_command(
    command: &str,
    current_cwd: Option<&str>,
) -> Option<String> {
    let target = simple_cd_target(command)?;
    resolve_cd_target(current_cwd, &target.value, !target.quoted)
}

fn simple_cd_target(command: &str) -> Option<SimpleCdWord> {
    let words = split_simple_cd_words(command.trim())?;
    let [program, args @ ..] = words.as_slice() else {
        return None;
    };
    if program.value != "cd" || program.quoted {
        return None;
    }
    let target = match args {
        [] => SimpleCdWord::unquoted("~"),
        [target] => target.clone(),
        [flag, target] if flag.value == "--" && !flag.quoted => target.clone(),
        _ => return None,
    };
    Some(target)
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct SimpleCdWord {
    value: String,
    quoted: bool,
}

impl SimpleCdWord {
    fn unquoted(value: &str) -> Self {
        Self {
            value: value.to_string(),
            quoted: false,
        }
    }
}

fn split_simple_cd_words(command: &str) -> Option<Vec<SimpleCdWord>> {
    if command.is_empty() {
        return None;
    }

    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    let mut escaped = false;
    let mut started = false;
    let mut quoted_word = false;
    for ch in command.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            started = true;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            started = true;
            continue;
        }
        if let Some(active_quote) = quote {
            if ch == active_quote {
                quote = None;
                started = true;
            } else if active_quote == '"' && matches!(ch, '$' | '`') {
                return None;
            } else {
                current.push(ch);
                started = true;
            }
            continue;
        }
        if matches!(ch, '\'' | '"') {
            quote = Some(ch);
            started = true;
            quoted_word = true;
            continue;
        }
        if ch.is_whitespace() {
            if started {
                push_simple_cd_word(&mut words, &mut current, quoted_word)?;
                started = false;
                quoted_word = false;
            }
            continue;
        }
        if is_simple_cd_shell_meta(ch) || ch.is_control() {
            return None;
        }
        current.push(ch);
        started = true;
    }
    if escaped || quote.is_some() {
        return None;
    }
    if started {
        push_simple_cd_word(&mut words, &mut current, quoted_word)?;
    }
    Some(words)
}

fn push_simple_cd_word(
    words: &mut Vec<SimpleCdWord>,
    current: &mut String,
    quoted: bool,
) -> Option<()> {
    if current.is_empty() {
        return None;
    }
    words.push(SimpleCdWord {
        value: std::mem::take(current),
        quoted,
    });
    Some(())
}

fn is_simple_cd_shell_meta(ch: char) -> bool {
    // Compound commands, redirections, expansions and globs depend on shell
    // evaluation. Leave those to OSC7/shell integration instead of guessing.
    matches!(
        ch,
        ';' | '|'
            | '&'
            | '<'
            | '>'
            | '`'
            | '$'
            | '('
            | ')'
            | '{'
            | '}'
            | '*'
            | '?'
            | '['
            | ']'
            | '!'
            | '#'
    )
}

fn resolve_cd_target(
    current_cwd: Option<&str>,
    target: &str,
    tilde_expansion_allowed: bool,
) -> Option<String> {
    let target = target.trim();
    if target.is_empty()
        || target == "-"
        || target == "--"
        || target.chars().any(char::is_control)
        || (target.starts_with('~')
            && (!tilde_expansion_allowed || (target != "~" && !target.starts_with("~/"))))
    {
        return None;
    }

    let raw = if matches!(target, "" | "~") || target.starts_with("~/") {
        return None;
    } else if target.starts_with('/') {
        target.to_string()
    } else {
        // Relative cd tracking is only authoritative after a shell-integrated
        // or process-owned absolute cwd exists. Guessing from "~" makes remote
        // Git/SFTP probes look valid while they still lack a real path.
        join_posix_display_path(current_cwd?, target)?
    };
    normalize_posix_display_path(&raw)
}

fn join_posix_display_path(base: &str, relative: &str) -> Option<String> {
    let base = base.trim_end_matches('/');
    if base.is_empty() || !base.starts_with('/') {
        return None;
    }
    let joined = if base == "/" {
        format!("/{relative}")
    } else {
        format!("{base}/{relative}")
    };
    Some(joined)
}

fn normalize_posix_display_path(path: &str) -> Option<String> {
    let (prefix, body) = if path == "~" {
        return Some("~".to_string());
    } else if let Some(rest) = path.strip_prefix("~/") {
        ("~", rest)
    } else if let Some(rest) = path.strip_prefix('/') {
        ("/", rest)
    } else {
        return None;
    };

    let mut parts: Vec<&str> = Vec::new();
    for part in body.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            parts.pop();
        } else {
            parts.push(part);
        }
    }

    if prefix == "~" {
        if parts.is_empty() {
            Some("~".to_string())
        } else {
            Some(format!("~/{}", parts.join("/")))
        }
    } else if parts.is_empty() {
        Some("/".to_string())
    } else {
        Some(format!("/{}", parts.join("/")))
    }
}

#[cfg(test)]
mod input_tracker_tests {
    use super::{
        TerminalInputTracker, command_mark_allows_cwd_fallback, cwd_after_simple_cd_command,
    };

    #[test]
    fn input_tracker_handles_submission_editing_state_and_reset_sequences() {
        let mut tracker = TerminalInputTracker::default();

        assert_eq!(tracker.apply_bytes(b"pwd"), None);
        assert_eq!(tracker.apply_bytes(b"\r"), Some("pwd".to_string()));
        assert_eq!(tracker.apply_bytes(b"\r"), None);

        assert_eq!(tracker.apply_bytes(b"  printf 'a  b'  "), None);
        assert_eq!(
            tracker.apply_bytes(b"\r"),
            Some("  printf 'a  b'  ".to_string())
        );

        let mut tracker = TerminalInputTracker::default();

        assert_eq!(tracker.apply_bytes(b"abc"), None);
        assert_eq!(tracker.apply_bytes(b"\x1b[D"), None);
        assert_eq!(tracker.apply_bytes(b"\x7f"), None);
        assert_eq!(tracker.apply_bytes(b"Z\r"), Some("aZc".to_string()));

        let mut tracker = TerminalInputTracker::default();

        assert_eq!(tracker.apply_bytes(b"abc"), None);
        assert_eq!(tracker.apply_bytes(b"\x1b[D"), None);
        assert_eq!(tracker.apply_bytes(b"Z"), None);

        let state = tracker.state();
        assert_eq!(state.value, "abZc");
        assert_eq!(state.cursor_index, 3);
        assert!(!state.is_cursor_at_end);
        assert_eq!(tracker.apply_input("中文".as_bytes()), (None, true));
        assert_eq!(tracker.cursor_index, "abZ中文".len());
        assert_eq!(tracker.apply_input(b"\r").0.as_deref(), Some("abZ中文c"));

        let mut tracker = TerminalInputTracker::default();

        assert_eq!(tracker.apply_bytes(b"rm -rf"), None);
        assert_eq!(tracker.apply_bytes(b"\x03"), None);
        assert_eq!(tracker.apply_bytes(b"\r"), None);

        assert_eq!(tracker.apply_bytes(b"echo before"), None);
        assert_eq!(tracker.apply_bytes(b"\x1b[200~pasted\x1b[201~"), None);
        assert_eq!(tracker.apply_bytes(b"\r"), None);
    }

    #[test]
    fn history_search_does_not_record_the_query_as_a_command() {
        let mut tracker = TerminalInputTracker::default();
        tracker.apply_bytes(b"old\x12bravo\x05");
        assert!(tracker.state().value.is_empty());
        assert_eq!(tracker.apply_bytes(b" edited\r"), None);
        assert_eq!(tracker.apply_bytes(b"pwd\r"), Some("pwd".into()));
        tracker.recover(zeroize::Zeroizing::new("echo recalled".into()));
        assert!(tracker.tracked_state().is_none());
        assert_eq!(tracker.apply_bytes(b" edited\r"), None);
    }

    #[test]
    fn cd_cwd_action_resolves_literal_paths_and_rejects_shell_dependent_forms() {
        let cases = [
            ("cd /var/log/../tmp", Some("/home/lipsc"), Some("/var/tmp")),
            (
                "cd .oxideterm",
                Some("/home/lipsc"),
                Some("/home/lipsc/.oxideterm"),
            ),
            ("cd ..", Some("/home/lipsc/OxideTerm"), Some("/home/lipsc")),
            ("cd", Some("/home/lipsc"), None),
            (
                "cd 'dir with spaces'",
                Some("/home/lipsc"),
                Some("/home/lipsc/dir with spaces"),
            ),
            (
                "cd -- 'dir with spaces'",
                Some("/tmp"),
                Some("/tmp/dir with spaces"),
            ),
            ("cd '~/literal space'", Some("/home/lipsc"), None),
            ("cd $HOME/project", Some("/tmp"), None),
            ("cd main && ls", Some("/tmp"), None),
            ("cd -", Some("/tmp"), None),
            ("cd ~root", Some("/tmp"), None),
            ("cd src", None, None),
            ("cd src", Some("~"), None),
            ("cd /tmp/src", None, Some("/tmp/src")),
        ];

        for (command, cwd, expected) in cases {
            assert_eq!(
                cwd_after_simple_cd_command(command, cwd).as_deref(),
                expected
            );
        }
    }

    #[test]
    fn cd_cwd_fallback_accepts_unknown_status_but_rejects_failures() {
        assert!(command_mark_allows_cwd_fallback(None));
        assert!(command_mark_allows_cwd_fallback(Some(0)));
        assert!(!command_mark_allows_cwd_fallback(Some(1)));
        assert!(!command_mark_allows_cwd_fallback(Some(127)));
    }
}

// A returned prompt is evidence that input is available, not an exit status.
struct AiCommandPrompt {
    command_id: String,
    prompt_start_line: Option<usize>,
    start_line: usize,
    start_output_generation: u64,
    prompt: Option<zeroize::Zeroizing<String>>,
    target_path: Option<PromptCdTarget>,
    observation: PromptObservation,
}

#[derive(Clone, Copy)]
enum PromptObservation {
    Unknown,
    Repaint,
    // A identifies the prompt row, B also confirms the exact input column.
    Returned { line: usize, column: Option<usize> },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PromptIdentity<'a> {
    UserHost { host: &'a str, suffix: char },
    WindowsDrive { powershell: bool, drive: char },
    DistinctGlyph(char),
}

fn parse_ascii_digits_range(bytes: &[u8], max_value: u32) -> Option<u32> {
    let mut value = 0u32;
    for &byte in bytes {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value * 10 + u32::from(byte - b'0');
    }
    (value <= max_value).then_some(value)
}

fn parse_time_core(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let hour_len = if bytes.len() >= 2 && bytes[0].is_ascii_digit() && bytes[1].is_ascii_digit() {
        2
    } else if !bytes.is_empty() && bytes[0].is_ascii_digit() {
        1
    } else {
        return None;
    };
    let hour = parse_ascii_digits_range(&bytes[..hour_len], 23)?;
    let mut pos = hour_len;
    if bytes.get(pos) != Some(&b':') || bytes.len() < pos + 3 {
        return None;
    }
    pos += 1;
    parse_ascii_digits_range(&bytes[pos..pos + 2], 59)?;
    pos += 2;
    if bytes.get(pos) == Some(&b':') {
        if bytes.len() < pos + 3 {
            return None;
        }
        pos += 1;
        parse_ascii_digits_range(&bytes[pos..pos + 2], 60)?;
        pos += 2;
        if bytes.get(pos) == Some(&b'.') {
            let frac_start = pos + 1;
            let mut frac_end = frac_start;
            while frac_end < bytes.len()
                && frac_end - frac_start < 9
                && bytes[frac_end].is_ascii_digit()
            {
                frac_end += 1;
            }
            if frac_end == frac_start {
                return None;
            }
            pos = frac_end;
        }
    }
    // Reject longer colon-separated tuples (IPv6, MAC addresses) and overlong numbers.
    if bytes
        .get(pos)
        .is_some_and(|byte| byte.is_ascii_digit() || *byte == b':')
    {
        return None;
    }
    let meridian_start = if bytes.get(pos) == Some(&b' ') {
        pos + 1
    } else {
        pos
    };
    let rest = &text[meridian_start..];
    let meridian_len = ["a.m.", "p.m.", "am", "pm"]
        .iter()
        .find_map(|tag| {
            rest.get(..tag.len())
                .filter(|slice| slice.eq_ignore_ascii_case(tag))
                .map(|_| tag.len())
        })
        .filter(|&len| {
            (1..=12).contains(&hour)
                && !rest
                    .as_bytes()
                    .get(len)
                    .is_some_and(u8::is_ascii_alphanumeric)
        });
    if let Some(len) = meridian_len {
        return Some(meridian_start + len);
    }
    if bytes.get(pos).is_some_and(u8::is_ascii_alphanumeric) {
        return None;
    }
    Some(pos)
}

fn parse_date_prefix(text: &str, allow_short: bool) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.len() >= 11
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && matches!(bytes[4], b'-' | b'/')
        && bytes[7] == bytes[4]
        && matches!(bytes[10], b' ' | b'T' | b't')
    {
        let month = parse_ascii_digits_range(&bytes[5..7], 12)?;
        let day = parse_ascii_digits_range(&bytes[8..10], 31)?;
        if month >= 1 && day >= 1 {
            return Some(11);
        }
    }
    if allow_short && bytes.len() >= 6 && matches!(bytes[2], b'-' | b'/') && bytes[5] == b' ' {
        let month = parse_ascii_digits_range(&bytes[..2], 12)?;
        let day = parse_ascii_digits_range(&bytes[3..5], 31)?;
        if month >= 1 && day >= 1 {
            return Some(6);
        }
    }
    None
}

fn parse_prompt_clock_at(text: &str, at: usize) -> Option<usize> {
    let tail = text.get(at..)?;
    let first = tail.chars().next()?;
    if matches!(first, '[' | '(') {
        let close = if first == '[' { ']' } else { ')' };
        let close_offset = tail[1..].find(close)?;
        let inner = tail[1..1 + close_offset].trim();
        if inner.is_empty() || inner.contains('@') {
            return None;
        }
        let matched_full = parse_time_core(inner) == Some(inner.len())
            || parse_date_prefix(inner, true).is_some_and(|date_len| {
                let after_date = inner[date_len..].trim_start();
                parse_time_core(after_date) == Some(after_date.len())
            });
        return matched_full.then_some(at + 1 + close_offset + 1);
    }
    if first.is_ascii_digit() {
        if let Some(prev) = text[..at].chars().next_back()
            && (prev.is_ascii_alphanumeric() || matches!(prev, ':' | '.' | '/'))
        {
            return None;
        }
        if let Some(date_len) = parse_date_prefix(tail, false)
            && let Some(time_len) = parse_time_core(&tail[date_len..])
        {
            return Some(at + date_len + time_len);
        }
        return parse_time_core(tail).map(|len| at + len);
    }
    None
}

fn is_prompt_duration_token(token: &str) -> bool {
    let inner = token
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .or_else(|| {
            token
                .strip_prefix('(')
                .and_then(|rest| rest.strip_suffix(')'))
        })
        .unwrap_or(token);
    if inner.is_empty() || !inner.bytes().next().is_some_and(|b| b.is_ascii_digit()) {
        return false;
    }
    let rest = inner
        .strip_suffix("ms")
        .or_else(|| inner.strip_suffix(['s', 'm', 'h']));
    let Some(number) = rest else {
        return false;
    };
    if number.is_empty() {
        return false;
    }
    let mut saw_dot = false;
    number.bytes().all(|b| {
        if b == b'.' && !saw_dot {
            saw_dot = true;
            true
        } else {
            b.is_ascii_digit()
        }
    })
}

fn strip_leading_prompt_prefixes(mut text: &str) -> &str {
    loop {
        let trimmed = text.trim_start();
        // Strip leading clock tokens like `[14:23:05] `, `(14:23:05) `, `14:23:05 `, `[02:23:05 PM] `.
        if let Some(end) = parse_prompt_clock_at(trimmed, 0)
            && trimmed[end..].starts_with(char::is_whitespace)
        {
            text = trimmed[end..].trim_start();
            continue;
        }
        // Strip virtual-env / conda / status prefixes like `(base) `, `(.venv) `, `(1) `.
        if let Some(rest) = trimmed.strip_prefix('(')
            && let Some((env_name, after)) = rest.split_once(')')
            && !env_name.is_empty()
            && !env_name.chars().any(char::is_whitespace)
            && after.starts_with(char::is_whitespace)
        {
            text = after.trim_start();
            continue;
        }
        // Strip short vi-mode (`[I]`, `[N]`, `[V]`) or numeric exit-status (`[1]`, `[127]`) badges.
        if let Some(rest) = trimmed.strip_prefix('[')
            && let Some((badge, after)) = rest.split_once(']')
            && !badge.is_empty()
            && badge.len() <= 3
            && (badge.bytes().all(|b| b.is_ascii_uppercase())
                || badge.bytes().all(|b| b.is_ascii_digit()))
            && after.starts_with(char::is_whitespace)
        {
            text = after.trim_start();
            continue;
        }
        // Strip leading command-duration badges like `1.2s ` or `[450ms] `.
        if let Some(token) = trimmed.split_whitespace().next()
            && is_prompt_duration_token(token)
            && trimmed[token.len()..].starts_with(char::is_whitespace)
        {
            text = trimmed[token.len()..].trim_start();
            continue;
        }
        return trimmed;
    }
}

fn prompt_identity(prompt: &str) -> Option<PromptIdentity<'_>> {
    let body = strip_leading_prompt_prefixes(prompt);
    let suffix = body.chars().last()?;

    // Standard `user@host:path$` / `#` / `%` (Debian, Ubuntu, macOS, zsh, conda).
    if matches!(suffix, '$' | '#' | '%') {
        if let Some((host, _)) = body.split_once(':')
            && host.contains('@')
            && !host.chars().any(char::is_whitespace)
        {
            return Some(PromptIdentity::UserHost { host, suffix });
        }
        // Bracketed `[user@host dir]$` / `#` / `%` (CentOS, RHEL, Rocky, Fedora, Arch).
        if let Some(rest) = body.strip_prefix('[')
            && let Some((inside, after)) = rest.split_once(']')
            && after.trim().chars().eq(std::iter::once(suffix))
            && let Some(host) = inside
                .split(|ch: char| ch.is_whitespace() || ch == ':')
                .next()
            && host.contains('@')
        {
            return Some(PromptIdentity::UserHost { host, suffix });
        }
    }

    // PowerShell `PS C:\...>` and cmd.exe `C:\...>`.
    if suffix == '>' {
        let (powershell, path_part) = if let Some(rest) = body.strip_prefix("PS ") {
            (true, rest.trim_start())
        } else {
            (false, body)
        };
        let mut chars = path_part.chars();
        if let (Some(drive), Some(':'), Some(sep)) = (chars.next(), chars.next(), chars.next())
            && drive.is_ascii_alphabetic()
            && matches!(sep, '\\' | '/')
        {
            return Some(PromptIdentity::WindowsDrive {
                powershell,
                drive: drive.to_ascii_uppercase(),
            });
        }
    }

    // Distinctive modern shell glyphs (Starship / p10k / Oh-My-Zsh) that rarely appear in
    // interactive command prompts or REPLs.
    if matches!(suffix, '❯' | '➜' | 'λ') {
        return Some(PromptIdentity::DistinctGlyph(suffix));
    }

    None
}

const AI_PROMPT_QUIET: Duration = Duration::from_millis(750);

// Preserve both sides so that a changing clock cannot hide a different command or host.
fn split_prompt_clock(text: &str) -> Option<(&str, &str)> {
    for (at, _) in text.char_indices() {
        if let Some(end) = parse_prompt_clock_at(text, at) {
            return Some((&text[..at], &text[end..]));
        }
    }
    None
}

// Compare borrowed spans, keeping every non-clock byte significant. No
// additional copies of terminal text survive even on a rejected candidate.
fn same_prompt_except_clock(mut expected: &str, mut current: &str) -> bool {
    let mut changed = false;
    while let Some((left, rest)) = split_prompt_clock(expected) {
        let Some((other, tail)) = split_prompt_clock(current) else {
            return false;
        };
        if left != other {
            return false;
        }
        expected = rest;
        current = tail;
        changed = true;
    }
    changed && expected == current
}

fn right_prompt_clock(text: &str) -> bool {
    !text.is_empty() && parse_prompt_clock_at(text, 0) == Some(text.len())
}

fn is_valid_prompt_user_host(host: &str) -> bool {
    if let Some((user, machine)) = host.split_once('@') {
        !user.is_empty()
            && !machine.is_empty()
            && !machine.contains('@')
            && host
                .chars()
                .all(|ch| ch.is_alphanumeric() || "@._-".contains(ch))
    } else {
        false
    }
}

fn is_prompt_trailing_meta(mut meta: &str) -> bool {
    meta = meta.trim();
    while !meta.is_empty() {
        if let Some(end) = parse_prompt_clock_at(meta, 0) {
            meta = meta[end..].trim_start();
            continue;
        }
        // Parenthesized/bracketed git branch or status badges like `(main)`, `(main*)`,
        // `(main|MERGING)`, `[main]`, or `git:(main)`.
        let group = meta.strip_prefix("git:").unwrap_or(meta);
        if let Some(first) = group.chars().next()
            && matches!(first, '(' | '[')
        {
            let close = if first == '(' { ')' } else { ']' };
            let Some(close_offset) = group[1..].find(close) else {
                return false;
            };
            let inside = &group[1..1 + close_offset];
            if inside.is_empty()
                || inside.contains(['$', '#', '%', '>', '<', ';', '&', '❯', '➜', 'λ', '›', '»'])
            {
                return false;
            }
            meta = group[1 + close_offset + 1..].trim_start();
            continue;
        }
        let token = meta.split_whitespace().next().unwrap_or_default();
        if is_prompt_duration_token(token) {
            meta = meta[token.len()..].trim_start();
            continue;
        }
        return false;
    }
    true
}

fn shell_prompt_path(text: &str) -> Option<&str> {
    let trimmed = text.trim();
    if !trimmed.starts_with(['/', '~']) {
        return None;
    }
    // Spaces belong to the directory unless the entire remaining suffix is
    // recognized metadata. Validate literal punctuation against the submission later.
    let mut path = trimmed;
    for (at, separator) in trimmed.match_indices(char::is_whitespace) {
        let rest = &trimmed[at + separator.len()..];
        if !rest.starts_with(char::is_whitespace) && is_prompt_trailing_meta(rest) {
            path = trimmed[..at].trim_end();
            break;
        }
    }
    (path == "~" || path.starts_with("~/") || path.starts_with('/')).then_some(path)
}

struct PromptPath<'a> {
    host: Option<&'a str>,
    path: &'a str,
    suffix: char,
}

impl PromptPath<'_> {
    fn has_git_glyph(&self) -> bool {
        matches!(self.suffix, '❯' | '➜' | 'λ')
    }

    fn directory_label(&self) -> &str {
        if self.has_git_glyph() {
            without_git_counts(self.path)
        } else {
            self.path
        }
    }

    fn allows_path(&self, boundary: bool) -> bool {
        // An exact cd target is checked separately. Even on a prompt row,
        // a second sigil may be the start of an already typed command.
        if boundary {
            return !self.path.contains(self.suffix);
        }
        !self.path.contains([
            '$', '#', '%', '>', '<', ';', '|', '&', '❯', '➜', 'λ', '›', '»',
        ])
    }
}

fn path_prompt(prompt: &str) -> Option<PromptPath<'_>> {
    let body = strip_leading_prompt_prefixes(prompt);
    let suffix = body.chars().last()?;
    if !matches!(suffix, '>' | '$' | '#' | '%' | '❯' | '➜' | 'λ' | '›' | '»') {
        return None;
    }
    let prefix = body.strip_suffix(suffix)?.trim_end();
    if let Some(path) = shell_prompt_path(prefix) {
        return Some(PromptPath {
            host: None,
            path,
            suffix,
        });
    }
    if body.contains('@') && matches!(suffix, '>' | '$' | '#' | '%' | '›' | '»') {
        // Bracketed `[user@host path]>` / `$` / `#` / `%` with optional trailing clock.
        let (left, right) = split_prompt_clock(prefix).unwrap_or((prefix, ""));
        let bracketed = if left.is_empty() {
            right.trim()
        } else if right.trim().is_empty() {
            left.trim()
        } else {
            ""
        };
        if let Some(inside) = bracketed
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
            && let Some((host, rest)) = inside.split_once([':', ' ', '\t'])
            && is_valid_prompt_user_host(host)
            && !rest.trim().is_empty()
        {
            // RHEL-style prompts may display only the directory basename.
            let path = shell_prompt_path(rest)
                .or_else(|| matches!(suffix, '$' | '#' | '%').then(|| rest.trim()))?;
            return Some(PromptPath {
                host: Some(host),
                path,
                suffix,
            });
        }
        // A clock may precede the host, sit directly after it, or follow the path.
        let (host_path, trailing) = if left.is_empty() {
            (right.trim_start(), "")
        } else {
            (left.trim_end(), right.trim_start())
        };
        let (host, rest) = host_path
            .split_once([':', ' ', '\t'])
            .unwrap_or((host_path, ""));
        let path = match (rest.trim(), trailing) {
            ("", path) => path.strip_prefix(':').unwrap_or(path),
            (path, meta) if is_prompt_trailing_meta(meta) => path,
            _ => return None,
        };
        if is_valid_prompt_user_host(host) {
            return Some(PromptPath {
                host: Some(host),
                path: shell_prompt_path(path)?,
                suffix,
            });
        }
    }
    None
}

// Keep read-only prompt observation separate from empty_ssh_directory_prompt,
// which authorizes automatic command injection.
fn ai_prompt_identity(prompt: &str) -> Option<PromptIdentity<'_>> {
    let body = strip_leading_prompt_prefixes(prompt);
    let suffix = body.chars().last()?;
    if let Some(parsed) = path_prompt(prompt) {
        if !parsed.allows_path(false) {
            return None;
        }
        if let Some(host) = parsed.host {
            return Some(PromptIdentity::UserHost { host, suffix });
        }
    }
    // The generic directory detector also accepts arbitrary text following
    // a colon. Do not treat a draft ending in another sigil as an idle prompt.
    if body.contains('@') && !body.starts_with('[') {
        return None;
    }
    if body.strip_suffix(suffix)?.contains(suffix) {
        return None;
    }
    prompt_identity(prompt)
}

struct PromptCdTarget {
    literal: Zeroizing<String>,
    with_branch: Option<Zeroizing<String>>,
}

fn cd_prompt_target(command: &str, prompt: &str) -> Option<PromptCdTarget> {
    if !command.starts_with("cd") {
        return None;
    }
    let target = simple_cd_target(command)?;
    let parsed = path_prompt(prompt)?;
    let path = parsed.directory_label();
    let literal = resolve_prompt_cd(&target, path)?;
    // A bare branch is ambiguous with a directory containing spaces. Keep
    // the full path and accept the alternative only if the same badge returns.
    let with_branch = if parsed.has_git_glyph()
        && let Some((base, branch)) = path.rsplit_once(' ')
        && !branch.is_empty()
    {
        resolve_prompt_cd(&target, base).map(|mut destination| {
            destination.push(' ');
            destination.push_str(branch);
            destination
        })
    } else {
        None
    };
    Some(PromptCdTarget {
        literal,
        with_branch,
    })
}

// Resolve home-relative display paths without turning them into confirmed cwd.
fn resolve_prompt_cd(target: &SimpleCdWord, path: &str) -> Option<Zeroizing<String>> {
    let value = target.value.as_str();
    if !target.quoted && (value == "~" || value.starts_with("~/")) {
        return normalize_posix_display_path(value).map(Zeroizing::new);
    }
    if path.starts_with('~') && !value.starts_with(['/', '~']) && !matches!(value, "" | "-" | "--")
    {
        let joined = Zeroizing::new(format!("{path}/{value}"));
        return normalize_posix_display_path(&joined).map(Zeroizing::new);
    }
    resolve_cd_target(Some(path), value, !target.quoted).map(Zeroizing::new)
}

// Keep the entire directory and bare branch name. Only trailing Git counters
// such as "!1 ?2" can change without a directory change or an OSC boundary.
fn without_git_counts(mut path: &str) -> &str {
    while let Some((prefix, token)) = path.rsplit_once(' ') {
        let Some(count) = token.strip_prefix(['!', '?', '+', '~', '⇡', '⇣']) else {
            break;
        };
        if count.is_empty() || !count.bytes().all(|b| b.is_ascii_digit()) {
            break;
        }
        path = prefix.trim_end();
    }
    path
}

fn ai_prompt_matches(
    expected: &str,
    current: &str,
    target_path: Option<&PromptCdTarget>,
    boundary: bool,
) -> bool {
    if ssh_history_secret_prompt(expected) {
        return false;
    }
    if let Some(start) = path_prompt(expected) {
        let Some(end) = path_prompt(current) else {
            return false;
        };
        if start.suffix != end.suffix || start.host != end.host || start.path.contains(start.suffix)
        {
            return false;
        }
        let path = start.directory_label();
        let actual = end.directory_label();
        if path != actual
            && target_path.is_some_and(|target| {
                target.literal.as_str() == actual
                    || target
                        .with_branch
                        .as_deref()
                        .is_some_and(|label| label == actual)
            })
        {
            return true;
        }
        if !end.allows_path(boundary) {
            return false;
        }
        return boundary
            || start.host.is_some()
            || (path == actual
                && (start.has_git_glyph()
                    || expected == current
                    || same_prompt_except_clock(expected, current)));
    }
    if let Some(identity) = ai_prompt_identity(expected) {
        return Some(identity) == ai_prompt_identity(current);
    }
    // An arbitrary changing "label >" can just as easily be an interactive
    // menu. For unstructured prompts require an independent shell boundary.
    if !boundary && (!is_prompt_candidate(expected) || expected.ends_with('>')) {
        return false;
    }
    expected == current || same_prompt_except_clock(expected, current)
}

impl AiCommandPrompt {
    fn observe_boundary(
        &mut self,
        event: &oxideterm_terminal::ShellIntegrationEvent,
        prompt_start: Option<usize>,
        generation: u64,
        resizing: bool,
    ) {
        use oxideterm_terminal::ShellIntegrationEventKind::{CommandStart, PromptStart};
        self.observation = PromptObservation::Unknown;
        if !matches!(event.kind, PromptStart | CommandStart) {
            return;
        }
        self.observation = PromptObservation::Repaint;
        if resizing {
            return;
        }
        let first = prompt_start.unwrap_or(event.line);
        // A repaint may jump to the first row of a multi-line prompt. A
        // clear can move above it, but only a known anchor proves that.
        let new_input = event.kind == CommandStart && event.line > self.start_line;
        if !new_input
            && first <= self.start_line
            && !(self.prompt_start_line.is_some_and(|old| first < old)
                && generation != self.start_output_generation)
        {
            return;
        }
        self.observation = if event.kind == CommandStart {
            PromptObservation::Returned {
                line: event.line,
                column: Some(event.col),
            }
        } else {
            let height = self
                .start_line
                .saturating_sub(self.prompt_start_line.unwrap_or(self.start_line));
            PromptObservation::Returned {
                line: first.saturating_add(height),
                column: None,
            }
        };
    }

    fn returned(
        &self,
        snapshot: &TerminalSnapshot,
        output_generation: u64,
        quiet: Duration,
        blocked: bool,
    ) -> bool {
        if blocked || quiet < AI_PROMPT_QUIET {
            return false;
        }
        let line = snapshot
            .scrollback_lines
            .saturating_add(snapshot.cursor_row);
        // Checking `output_generation` prevents permanent stalls once scrollback
        // reaches its configured cap and `scrollback_lines + cursor_row` stops growing.
        if line <= self.start_line && output_generation == self.start_output_generation {
            return false;
        }
        self.matches_input(snapshot)
    }

    fn matches_input(&self, snapshot: &TerminalSnapshot) -> bool {
        let line = snapshot
            .scrollback_lines
            .saturating_add(snapshot.cursor_row);
        let boundary = match self.observation {
            PromptObservation::Returned { line: row, column } => {
                if row != line || column.is_some_and(|col| col != snapshot.cursor_col) {
                    return false;
                }
                true
            }
            PromptObservation::Repaint if line <= self.start_line => return false,
            _ => false,
        };
        let Some(current) = idle_input_line(snapshot) else {
            return false;
        };
        if ssh_history_secret_prompt(&current) {
            return false;
        }
        let Some(expected) = self.prompt.as_deref() else {
            // If the starting prompt could not be captured (for example due to an
            // unrecognized preamble), allow recovery only on a structured shell prompt.
            return is_prompt_candidate(&current) && ai_prompt_identity(&current).is_some();
        };
        ai_prompt_matches(expected, &current, self.target_path.as_ref(), boundary)
    }
}

fn cursor_has_adjacent_text(snapshot: &TerminalSnapshot) -> bool {
    let Some(row) = snapshot.lines.get(snapshot.cursor_row) else {
        return true;
    };
    let mut cells = row.cells.iter().enumerate().skip(snapshot.cursor_col);
    let Some((first, _)) =
        cells.find(|(_, c)| (c.ch != '\0' && !c.ch.is_whitespace()) || !c.zerowidth().is_empty())
    else {
        return false;
    };
    if first - snapshot.cursor_col < 2 {
        return true;
    }
    // A gap by itself is not proof of RPROMPT. Never ignore a padded draft.
    let end = row
        .cells
        .iter()
        .rposition(|c| (c.ch != '\0' && !c.ch.is_whitespace()) || !c.zerowidth().is_empty())
        .unwrap()
        + 1;
    if end < snapshot.cols.saturating_sub(1) || end - first > MAX_PROMPT_BYTES {
        return true;
    }
    let mut right = Zeroizing::new(String::with_capacity(end - first));
    for cell in &row.cells[first..end] {
        right.push(if cell.ch == '\0' { ' ' } else { cell.ch });
        right.push_str(cell.zerowidth());
    }
    !right_prompt_clock(&right)
}

fn idle_input_line(snapshot: &TerminalSnapshot) -> Option<zeroize::Zeroizing<String>> {
    if snapshot.display_offset != 0
        || snapshot.cursor_col == 0
        || cursor_has_adjacent_text(snapshot)
    {
        return None;
    }
    let row = snapshot.lines.get(snapshot.cursor_row)?;
    if row.wrapped {
        return None;
    }
    let mut text = zeroize::Zeroizing::new(String::new());
    for (_, cell) in row
        .text_cells()
        .take_while(|&(col, _)| col < snapshot.cursor_col)
    {
        text.push(if cell.ch == '\0' { ' ' } else { cell.ch });
        text.push_str(cell.zerowidth());
        if text.len() > MAX_PROMPT_BYTES {
            return None;
        }
    }
    captured_ai_prompt(text, true)
}

fn ai_idle_prompt(snapshot: &TerminalSnapshot) -> Option<Zeroizing<String>> {
    idle_input_line(snapshot).filter(|text| is_prompt_candidate(text))
}

fn empty_ssh_directory_prompt(snapshot: &TerminalSnapshot) -> bool {
    let Some(prompt) = ai_idle_prompt(snapshot) else {
        return false;
    };
    let Some(PromptIdentity::UserHost { host, suffix }) = prompt_identity(&prompt) else {
        return false;
    };
    // Unlike read-only prompt observation, injecting a command must reject
    // a wrapped draft, a right-hand edit and input ending in another '$'.
    let row = &snapshot.lines[snapshot.cursor_row];
    if row.wrapped
        || snapshot.cursor_col > row.cells.len()
        || (snapshot.cursor_col >= 2 && row.cells[snapshot.cursor_col - 2].ch.is_whitespace())
        || (snapshot.cursor_row > 0 && snapshot.lines[snapshot.cursor_row - 1].wrapped)
        || row
            .cells
            .iter()
            .skip(snapshot.cursor_col)
            .any(|cell| cell.ch != ' ' || !cell.zerowidth().is_empty())
        || ssh_history_secret_prompt(&prompt)
    {
        return false;
    }
    let Some((user, machine)) = host.split_once('@') else {
        return false;
    };
    if user.is_empty() || machine.is_empty() || machine.contains('@') {
        return false;
    }
    let body = strip_leading_prompt_prefixes(&prompt);
    let Some(prefix) = body.strip_suffix(suffix) else {
        return false;
    };
    if prefix.contains(['$', '#', '%', '>', '<', ';', '|', '&']) {
        return false;
    }
    if prefix.starts_with('[') {
        return prefix.ends_with(']');
    }
    prefix
        .strip_prefix(host)
        .and_then(|s| s.strip_prefix(':'))
        .is_some_and(|path| path.starts_with(['/', '~']))
}

const MAX_PROMPT_BYTES: usize = 512;

fn is_prompt_candidate(text: &str) -> bool {
    // Do not mistake continuation prompts or credential/menu questions for a shell.
    text != ">"
        && text.len() <= MAX_PROMPT_BYTES
        && text.ends_with(['$', '#', '%', '>', '❯', '➜', 'λ', '›', '»'])
}

fn captured_ai_prompt(mut text: Zeroizing<String>, boundary: bool) -> Option<Zeroizing<String>> {
    let len = text.trim_end().len();
    text.truncate(len);
    (!text.is_empty()
        && text.len() <= MAX_PROMPT_BYTES
        && text.as_str() != ">"
        && (boundary || is_prompt_candidate(&text)))
    .then_some(text)
}

impl TerminalPane {
    /// Quiet output can be collected before a prompt is stable. Keep observing
    /// a candidate until the input guard can make the same decision.
    pub fn ai_command_prompt_settling(&self, command_id: &str) -> bool {
        let Some(prompt) = self
            .ai_command_prompt
            .as_ref()
            .filter(|p| p.command_id == command_id)
        else {
            return false;
        };
        if self.last_terminal_activity.elapsed() >= AI_PROMPT_QUIET
            || self.command_reflow_pending
            || self.ai_waiting_for_secret()
            || self.ai_screen_is_alternate_buffer()
        {
            return false;
        }
        let snapshot = self.terminal.lock().snapshot_with_display_offset(
            0,
            self.snapshot.rows,
            Some(&self.snapshot),
        );
        prompt.matches_input(&snapshot)
    }

    pub fn ai_command_prompt_returned(&self, command_id: &str) -> bool {
        let Some(prompt) = self
            .ai_command_prompt
            .as_ref()
            .filter(|prompt| prompt.command_id == command_id)
        else {
            return false;
        };
        if self.last_terminal_activity.elapsed() < AI_PROMPT_QUIET {
            return false;
        }
        let blocked = self.command_reflow_pending
            || self.ai_waiting_for_secret()
            || self.ai_screen_is_alternate_buffer()
            || !self.ai_accepts_input();
        // Rendering may defer its snapshot while the pane is hidden; observe the live emulator.
        prompt.returned(
            &self.terminal.lock().snapshot_with_display_offset(
                0,
                self.snapshot.rows,
                Some(&self.snapshot),
            ),
            self.terminal_output_generation,
            self.last_terminal_activity.elapsed(),
            blocked,
        )
    }

    pub fn ai_command_input_pending(&self) -> bool {
        self.ai_pending_command_id().is_some()
    }

    pub fn ai_pending_command_id(&self) -> Option<&str> {
        self.ai_command_prompt
            .as_ref()
            .filter(|prompt| {
                self.ai_command_status(&prompt.command_id)
                    == Some(crate::TerminalCommandFactStatus::Open)
                    && !self.ai_command_prompt_returned(&prompt.command_id)
            })
            .map(|prompt| prompt.command_id.as_str())
    }
}

#[cfg(test)]
mod ai_prompt_return_tests {
    use super::*;
    use oxideterm_terminal::{
        TerminalAttrs, TerminalCell, TerminalColor, TerminalCursorShape, TerminalRow,
    };

    fn snapshot_with_row(
        text: &str,
        cursor_col: usize,
        scrollback_lines: usize,
    ) -> TerminalSnapshot {
        let cells = text
            .chars()
            .map(|ch| {
                TerminalCell::new(
                    ch,
                    TerminalColor::rgb(0xe6, 0xe8, 0xeb),
                    TerminalColor::rgb(0x0d, 0x0f, 0x12),
                    TerminalAttrs::default(),
                    Default::default(),
                )
            })
            .collect::<Vec<_>>();
        TerminalSnapshot {
            row_reuse: None,
            logical_context: Vec::new(),
            generation: 1,
            cols: cells.len().max(cursor_col + 1),
            rows: 1,
            cursor_row: 0,
            cursor_col,
            mouse_cursor: None,
            cursor_shape: TerminalCursorShape::Block,
            scrollback_lines,
            display_offset: 0,
            lines: vec![TerminalRow {
                line_id: 0,
                source_id: 0,
                absolute_line: scrollback_lines as i64,
                cells: Arc::new(cells),
                wrapped: false,
                active_input: false,
                signature: 0,
                timestamp_signature: None,
                hints: Default::default(),
            }]
            .into(),
            images: Vec::new(),
        }
    }

    #[test]
    fn dynamic_prompts_require_a_matching_shell_and_fresh_idle_input() {
        let snapshot = |text: &str| snapshot_with_row(text, text.chars().count(), 12);
        let quiet = Duration::from_secs(60);
        let tracker = |text: &str| AiCommandPrompt {
            command_id: "cmd".into(),
            prompt_start_line: Some(12),
            start_line: 12,
            start_output_generation: 1,
            prompt: ai_idle_prompt(&snapshot(text)),
            target_path: None,
            observation: PromptObservation::Unknown,
        };
        for (before, after) in [
            ("dev@box[15:45:34] ~ > ", "dev@box[15:45:35] ~ > "),
            ("dev@box[15:45:34] ~ > ", "dev@box[16:01:00] /tmp > "),
            (
                "(env) dev@box ~/src [12:01:02] % ",
                "dev@box /tmp [12:01:03] % ",
            ),
            ("12:01:02 dev@box:~$ ", "12:01:04 dev@box:/tmp$ "),
            ("work [12:01:02.123] $ ", "work [12:01:03.456] $ "),
        ] {
            let command = tracker(before);
            let current = snapshot(after);
            assert!(!command.returned(&current, 1, quiet, false));
            assert!(!command.returned(&current, 2, Duration::ZERO, false));
            assert!(!command.returned(&current, 2, quiet, true));
            assert!(command.returned(&current, 2, quiet, false), "{after}");
        }
        let command = tracker("dev@box[15:45:34] ~ > ");
        for other in [
            "dev@other[15:45:35] ~ > ",
            "root@box[15:45:35] ~ > ",
            "dev@box[15:45:35] ~ $ ",
            "dev@box[15:45:35] ~ > echo > ",
            "dev@box[15:45:35] Password > ",
            "dev@box[15:45:35] ~ > ls",
            "Select [15:45:35] > ",
            ">>> ",
            "> ",
        ] {
            assert!(
                !command.returned(&snapshot(other), 2, quiet, false),
                "{other}"
            );
        }
        assert!(!empty_ssh_directory_prompt(&snapshot(
            "dev@box[15:45:35] ~ > "
        )));
    }

    #[test]
    fn recognizes_conda_bracketed_windows_and_right_aligned_prompts_without_accepting_repls() {
        let conda_start = snapshot_with_row("(base) gpu@node01:~$ ", 21, 10);
        let conda_end = snapshot_with_row("(base) gpu@node01:/tmp$ ", 24, 15);
        let tracker = AiCommandPrompt {
            command_id: "cmd-1".into(),
            prompt_start_line: Some(10),
            start_line: 10,
            start_output_generation: 1,
            prompt: ai_idle_prompt(&conda_start),
            target_path: None,
            observation: PromptObservation::Unknown,
        };
        assert!(tracker.returned(&conda_end, 2, Duration::from_secs(1), false));

        // Bracketed RHEL/CentOS prompt with scrollback capped (same start_line) unlocks via output_generation.
        let rhel_start = snapshot_with_row("[root@gpu-01 ~]$ ", 17, 10_000);
        let rhel_end = snapshot_with_row("[root@gpu-01 /var]$ ", 20, 10_000);
        let rhel_tracker = AiCommandPrompt {
            command_id: "cmd-2".into(),
            prompt_start_line: Some(10_000),
            start_line: 10_000,
            start_output_generation: 5,
            prompt: ai_idle_prompt(&rhel_start),
            target_path: None,
            observation: PromptObservation::Unknown,
        };
        assert!(!rhel_tracker.returned(&rhel_end, 5, Duration::from_secs(1), false));
        assert!(rhel_tracker.returned(&rhel_end, 6, Duration::from_secs(1), false));

        // Right-aligned RPROMPT (separated by >= 2 spaces) is tolerated; mid-line text is rejected.
        let rprompt = snapshot_with_row("~/project ❯     17:05:12", 12, 20);
        assert_eq!(
            ai_idle_prompt(&rprompt).as_deref().map(String::as_str),
            Some("~/project ❯")
        );
        let mid_line = snapshot_with_row("~/project ❯ nvidia-smi", 12, 20);
        assert!(ai_idle_prompt(&mid_line).is_none());
        let padded_draft = snapshot_with_row("~/project ❯     || echo other", 12, 20);
        assert!(ai_idle_prompt(&padded_draft).is_none());

        // When starting prompt could not be sampled, structured shell prompts still recover,
        // while interactive REPL / question prompts stay blocked.
        let unknown_start = AiCommandPrompt {
            command_id: "cmd-3".into(),
            prompt_start_line: Some(10),
            start_line: 10,
            start_output_generation: 1,
            prompt: None,
            target_path: None,
            observation: PromptObservation::Unknown,
        };
        let ps_prompt = snapshot_with_row(r"PS C:\Users\dev> ", 17, 14);
        assert!(unknown_start.returned(&ps_prompt, 2, Duration::from_secs(1), false));
        let python_repl = snapshot_with_row(">>> ", 4, 14);
        assert!(!unknown_start.returned(&python_repl, 2, Duration::from_secs(1), false));
        let menu_question = snapshot_with_row("Enter choice > ", 15, 14);
        assert!(!unknown_start.returned(&menu_question, 2, Duration::from_secs(1), false));
        assert!(empty_ssh_directory_prompt(&conda_start));
        assert!(empty_ssh_directory_prompt(&rhel_end));
        assert!(!empty_ssh_directory_prompt(&menu_question));
        assert!(!empty_ssh_directory_prompt(&python_repl));
        let draft = "dev@host:~$ echo $";
        assert!(!empty_ssh_directory_prompt(&snapshot_with_row(
            draft,
            draft.len(),
            0
        )));
        assert!(!empty_ssh_directory_prompt(&snapshot_with_row(
            "dev@host:~$   echo",
            12,
            0
        )));
    }

    #[test]
    fn fish_dynamic_timestamp_prompts_recover_without_matching_timestamped_logs() {
        let snapshot = |text: &str| snapshot_with_row(text, text.chars().count(), 12);
        let quiet = Duration::from_secs(60);
        let tracker = |text: &str| AiCommandPrompt {
            command_id: "cmd".into(),
            prompt_start_line: Some(12),
            start_line: 12,
            start_output_generation: 1,
            prompt: ai_idle_prompt(&snapshot(text)),
            target_path: None,
            observation: PromptObservation::Unknown,
        };

        for (before, after) in [
            (
                "[14:05:01] user@host ~/repo (main)> ",
                "[14:05:02] user@host ~/repo (main)> ",
            ),
            (
                "[14:05:01] user@host ~/repo (main)> ",
                "[14:05:03] user@host ~/repo (dev*)> ",
            ),
            (
                "dev@box[15:45:34] ~/repo (main) > ",
                "dev@box[15:45:35] ~/repo (main) > ",
            ),
            ("14:05:01 ~> ", "14:05:02 ~> "),
            ("dev@box:~$ ", "dev@box:/tmp/my dir$ "),
            ("[root@box ~]# ", "[root@box src]# "),
            (
                "dev@box ~/old> ",
                "dev@box ~/my repo git:(main) [14:05:03]> ",
            ),
            ("~/my repo (main) ❯ ", "~/my repo (dev*) ❯ "),
            ("~/repo main ❯ ", "~/repo main !1 ❯ "),
            ("~/my repo main !1 ?2 ➜ ", "~/my repo main ➜ "),
            ("~/repo main !1 λ ", "~/repo main +2 λ "),
            ("~/repo main ❯ ", "~/repo main ⇡1 ❯ "),
            ("~/repo main ⇣2 ➜ ", "~/repo main ⇡1 ⇣3 ➜ "),
            ("/tmp/a b git:(main) ➜ ", "/tmp/a b git:(feature) 2s ➜ "),
            ("~/project λ ", "~/project [main] λ "),
            ("(14:05:01) user@host ~> ", "(14:05:02) user@host /var> "),
            (
                "[02:05:01 PM] user@host ~> ",
                "[02:05:02 PM] user@host /tmp> ",
            ),
            (
                "[I] [14:05:01] user@host ~> ",
                "[I] [14:05:02] [1] user@host ~> ",
            ),
            (
                "[14:05:01] [user@host ~]> ",
                "[14:05:02] [user@host /tmp]> ",
            ),
        ] {
            let command = tracker(before);
            let current = snapshot(after);
            assert!(
                command.returned(&current, 2, quiet, false),
                "expected `{before}` -> `{after}` to match"
            );
        }

        // Only an observed cd or a fresh input boundary can confirm literal
        // shell punctuation. Neither authorizes a draft or a different host.
        let mut literal = tracker("dev@box:~$ ");
        let punctuated = snapshot("dev@box:/tmp/a&b$ ");
        assert!(!literal.returned(&punctuated, 2, quiet, false));
        literal.target_path = cd_prompt_target("cd '/tmp/a&b'", "dev@box:~$");
        assert!(literal.returned(&punctuated, 2, quiet, false));
        for rejected in [
            "dev@other:/tmp/a&b$ ",
            "dev@box:/tmp/a&c$ ",
            "dev@box:/tmp/a&b$ echo $ ",
        ] {
            assert!(
                !literal.returned(&snapshot(rejected), 2, quiet, false),
                "{rejected}"
            );
        }
        literal.target_path = None;
        literal.observation = PromptObservation::Returned {
            line: 12,
            column: None,
        };
        assert!(literal.returned(&punctuated, 2, quiet, false));
        for rejected in ["dev@box:/tmp/a&b$ echo $ ", "dev@box:/tmp/a&b (password)$ "] {
            assert!(
                !literal.returned(&snapshot(rejected), 2, quiet, false),
                "{rejected}"
            );
        }
        assert!(!empty_ssh_directory_prompt(&punctuated));

        // Without a host, only a simple submitted cd predicts a new directory.
        for (before, submitted, after) in [
            ("14:05:01 ~> ", "cd /tmp", "14:05:03 /tmp> "),
            ("[14:05:01] ~> ", "cd -- /tmp", "[14:05:02] /tmp> "),
            ("[14:05:01] ~> ", "cd src", "[14:05:03] ~/src (main)> "),
            ("~/repo main ❯ ", "cd src", "~/repo/src main ❯ "),
            ("~/my repo main ⇡1 ❯ ", "cd src", "~/my repo/src main ⇣2 ❯ "),
            ("~/my repo ❯ ", "cd src", "~/my repo/src ❯ "),
            ("~/my repo ❯ ", "cd 'a&b'", "~/my repo/a&b ❯ "),
            (
                "[14:05:01] ~> ",
                "cd '/tmp/my dir'",
                "[14:05:02] /tmp/my dir (main)> ",
            ),
        ] {
            let mut command = tracker(before);
            assert!(!command.returned(&snapshot(after), 2, quiet, false));
            command.target_path = cd_prompt_target(submitted, before.trim_end());
            assert!(
                command.returned(&snapshot(after), 2, quiet, false),
                "{after}"
            );
            assert!(!command.returned(
                &snapshot("[14:05:04] /var/log/app.log > "),
                2,
                quiet,
                false
            ));
        }
        let mut spaced = tracker("~/my repo ❯ ");
        spaced.target_path = cd_prompt_target("cd src", "~/my repo ❯");
        for other in ["~/my/src ❯ ", "~/my/src other ❯ ", "~/my repo/other ❯ "] {
            assert!(
                !spaced.returned(&snapshot(other), 2, quiet, false),
                "{other}"
            );
        }
        for (before, after) in [
            ("~/my repo ❯ ", "~/my other ❯ "),
            ("~/repo main ❯ ", "~/repo main ⇡draft ❯ "),
            ("~/my repo main ❯ ", "~/my other main !1 ❯ "),
            ("~/repo main ❯ ", "~/repo main !draft ❯ "),
            ("~/repo main > ", "~/repo main !1 > "),
        ] {
            assert!(
                !tracker(before).returned(&snapshot(after), 2, quiet, false),
                "{after}"
            );
        }
        let project = tracker("~/my repo (main) ❯ ");
        for other in [
            "~/my other (main) ❯ ",
            "~/my repo (dev*) ➜ ",
            "~/my repo ❯ echo ❯ ",
            "~/my repo (password) ❯ ",
        ] {
            assert!(
                !project.returned(&snapshot(other), 2, quiet, false),
                "{other}"
            );
        }
        // Custom labels and a menu can have identical syntax. An OSC input
        // boundary must corroborate the custom label, including the cursor.
        for (before, after) in [
            (
                "[2026-04-12 14:05:01] fish > ",
                "[2026-04-12 14:05:02] fish > ",
            ),
            ("⏱14:05:01 mybox > ", "⏱14:05:02 mybox > "),
        ] {
            let mut command = tracker(before);
            let current = snapshot(after);
            assert!(!command.returned(&current, 2, quiet, false));
            command.observation = PromptObservation::Returned {
                line: 12,
                column: Some(current.cursor_col),
            };
            assert!(command.returned(&current, 2, quiet, false));
            assert!(!command.returned(&snapshot(&format!("{after}draft")), 2, quiet, false));
        }
        assert!(!tracker("Select [14:05:01] > ").returned(
            &snapshot("Select [14:05:02] > "),
            2,
            quiet,
            false
        ));
        // Timestamped command output lines must never trigger false early completion.
        let fish_repo = tracker("[14:05:01] user@host ~/repo (main)> ");
        for log_or_other in [
            "[14:05:02] INFO starting server",
            "[14:05:02] INFO processing > ",
            "[14:05:02] WARN redirect > ",
            "2026-04-12 14:05:02 INFO done > ",
            "[14:05:02] other@host ~/repo (main)> ",
            "[14:05:02] user@host Password > ",
            "[14:05:02] user@host ~/repo (main)> echo > ",
            ">>> ",
            "> ",
        ] {
            assert!(
                !fish_repo.returned(&snapshot(log_or_other), 2, quiet, false),
                "must not match `{log_or_other}`"
            );
        }

        let fish_path = tracker("[14:05:01] ~> ");
        for log_or_other in [
            "[14:05:02] INFO processing > ",
            "[14:05:02] /var/log/app.log error > ",
            "[14:05:02] /var/log/app.log > ",
            "[14:05:02] /var/log/app.log [INFO] > ",
            "~/output> ",
            "Select [14:05:02] > ",
            ">>> ",
            "> ",
        ] {
            assert!(
                !fish_path.returned(&snapshot(log_or_other), 2, quiet, false),
                "must not match `{log_or_other}` for path prompt"
            );
        }

        // Wide glyphs and leading wrap padding store spacer cells in TerminalSnapshot;
        // ai_idle_prompt must filter both via Row::text_cells() to match grid extraction.
        let mut wide_snapshot = snapshot_with_row("🐟 [14:05:01] ~> ", 17, 12);
        let mut wide_cells = wide_snapshot.lines[0].cells.as_ref().clone();
        wide_cells[0].wide = true;
        wide_cells.insert(
            1,
            TerminalCell::new(
                ' ',
                TerminalColor::rgb(0xe6, 0xe8, 0xeb),
                TerminalColor::rgb(0x0d, 0x0f, 0x12),
                TerminalAttrs::default(),
                Default::default(),
            ),
        );
        wide_cells.insert(
            0,
            TerminalCell::new(
                ' ',
                TerminalColor::rgb(0xe6, 0xe8, 0xeb),
                TerminalColor::rgb(0x0d, 0x0f, 0x12),
                TerminalAttrs::default(),
                oxideterm_terminal::TerminalStyleOrigin::default().with_leading_wide_spacer(),
            ),
        );
        wide_snapshot.cursor_col = wide_cells.len();
        wide_snapshot.cols = wide_cells.len() + 1;
        wide_snapshot.lines = vec![TerminalRow {
            cells: Arc::new(wide_cells),
            ..wide_snapshot.lines[0].clone()
        }]
        .into();
        assert_eq!(
            ai_idle_prompt(&wide_snapshot)
                .as_deref()
                .map(String::as_str),
            Some("🐟 [14:05:01] ~>")
        );
    }
}
