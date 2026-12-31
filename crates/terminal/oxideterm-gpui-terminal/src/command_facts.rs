use std::{
    collections::{HashMap, VecDeque},
    fmt,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use indexmap::IndexMap;
use oxideterm_terminal::{
    TerminalCommandMark, TerminalCommandMarkClosedBy, TerminalCommandMarkConfidence,
    TerminalCommandMarkDetectionSource, folded_autosuggest_score,
};
use parking_lot::Mutex;
use zeroize::Zeroize;

mod persistence;
pub use persistence::TerminalHistoryStore;

use crate::terminal_ui::MAX_HIGHLIGHT_PATTERN_LENGTH;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalCommandFactStatus {
    Open,
    Closed,
    Stale,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TerminalCommandFact {
    pub fact_id: String,
    pub client_mark_id: String,
    pub source: TerminalCommandMarkDetectionSource,
    pub submitted_by: Option<TerminalCommandMarkDetectionSource>,
    pub command: Option<String>,
    pub start_global_line: usize,
    pub command_global_line: usize,
    pub output_start_global_line: usize,
    pub end_global_line: Option<usize>,
    pub status: TerminalCommandFactStatus,
    pub confidence: TerminalCommandMarkConfidence,
    pub closed_by: Option<TerminalCommandMarkClosedBy>,
    pub exit_code: Option<i32>,
    pub created_at: u64,
    pub closed_at: Option<u64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TerminalAiCommandRecord {
    pub command_id: String,
    pub command: String,
    pub source: TerminalCommandMarkDetectionSource,
    pub status: TerminalCommandFactStatus,
    pub started_at: u64,
    pub finished_at: Option<u64>,
    pub exit_code: Option<i32>,
    pub start_line: usize,
    pub end_line: Option<usize>,
}

#[derive(Clone, Eq, PartialEq)]
pub struct TerminalAutosuggestCommandRecord {
    pub command_id: String,
    pub command: String,
    pub started_at: u64,
    pub finished_at: u64,
}

impl fmt::Debug for TerminalAutosuggestCommandRecord {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TerminalAutosuggestCommandRecord")
            .field("command_id", &self.command_id)
            // Command lines can contain credentials and must not enter diagnostic output.
            .field("command", &"<redacted>")
            .field("started_at", &self.started_at)
            .field("finished_at", &self.finished_at)
            .finish()
    }
}

#[derive(Clone, Eq, PartialEq)]
pub struct TerminalQuickCommandSuggestion {
    pub id: String,
    pub name: String,
    pub command: String,
    pub description: Option<String>,
    pub requires_modal: bool,
}

impl fmt::Debug for TerminalQuickCommandSuggestion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TerminalQuickCommandSuggestion")
            .field("id", &self.id)
            .field("name", &self.name)
            // Quick command bodies may contain sensitive values and must not enter diagnostics.
            .field("command", &"<redacted>")
            .field("requires_modal", &self.requires_modal)
            .finish()
    }
}

#[derive(Clone, Eq, PartialEq)]
pub(crate) enum TerminalAutosuggestCandidateKind {
    History,
    QuickCommand {
        id: String,
        name: String,
        requires_modal: bool,
    },
}

#[derive(Clone, Eq, PartialEq)]
pub(crate) struct TerminalAutosuggestCandidate {
    pub(crate) command: String,
    pub(crate) kind: TerminalAutosuggestCandidateKind,
    pub(crate) use_count: usize,
    pub(crate) last_used_at: u64,
}

const MAX_AUTOSUGGEST_RECORDS: usize = 10_000;
const TERMINAL_AUTOSUGGEST_MAX_CANDIDATES: usize = 8;
const SHELL_HISTORY_PREFIX: &str = "shell-history-";

#[derive(Clone, Default)]
pub struct SharedTerminalCommandHistory {
    state: Arc<Mutex<TerminalCommandHistoryState>>,
}

/// Panes own live histories. Only a small recent set survives its last pane.
#[derive(Default)]
pub struct LocalShellHistories {
    files: HashMap<
        oxideterm_terminal::LocalShellHistoryFile,
        std::sync::Weak<Mutex<TerminalCommandHistoryState>>,
    >,
    recent: std::collections::VecDeque<SharedTerminalCommandHistory>,
}

impl LocalShellHistories {
    pub fn bind(
        &mut self,
        file: oxideterm_terminal::LocalShellHistoryFile,
        enabled: bool,
    ) -> SharedTerminalCommandHistory {
        const RECENT_FILES: usize = 8;
        let history = if let Some(state) = self.files.get(&file).and_then(std::sync::Weak::upgrade)
        {
            self.recent
                .retain(|entry| !Arc::ptr_eq(&entry.state, &state));
            SharedTerminalCommandHistory { state }
        } else {
            let history = SharedTerminalCommandHistory::default();
            history.set_local_shell_history(enabled, || file.commands());
            self.files.insert(file, Arc::downgrade(&history.state));
            history
        };
        self.recent.push_front(history.clone());
        self.recent.truncate(RECENT_FILES);
        self.files.retain(|_, state| state.strong_count() != 0);
        history
    }

    pub fn set_enabled(&self, enabled: bool) {
        for (file, history) in &self.files {
            if let Some(state) = history.upgrade() {
                SharedTerminalCommandHistory { state }
                    .set_local_shell_history(enabled, || file.commands());
            }
        }
    }
}

#[derive(Default)]
struct TerminalCommandHistoryState {
    records: VecDeque<TerminalAutosuggestCommandRecord>,
    index: Option<Arc<[SuggestionSource]>>,
    // None requires reconciliation (restore, explicit deletes, or failed commit).
    pending_tail: Option<usize>,
    evicted: Vec<String>,
    revision: u64,
    persistence: Option<persistence::HistoryBinding>,
    persistent_ids: std::collections::HashSet<String>,
    removed_before_restore: std::collections::HashSet<String>,
    restore_cleared: bool,
    restored: bool,
    paused: bool,
}

struct SuggestionSource {
    command: zeroize::Zeroizing<String>,
    folded: std::sync::OnceLock<zeroize::Zeroizing<String>>,
    use_count: usize,
    last_used_at: u64,
}
impl TerminalCommandHistoryState {
    fn invalidate(&mut self) {
        self.index = None;
        self.revision = self.revision.wrapping_add(1);
    }
    fn trim(&mut self) {
        while self.records.len() > MAX_AUTOSUGGEST_RECORDS {
            let mut old = self.records.pop_front().unwrap();
            old.command.zeroize();
            if self.persistent_ids.remove(&old.command_id) && self.pending_tail.is_some() {
                self.evicted.push(old.command_id);
            }
        }
    }
    fn suggestions(&mut self) -> Arc<[SuggestionSource]> {
        self.index
            .get_or_insert_with(|| {
                let mut unique = IndexMap::<&str, SuggestionSource>::new();
                for record in &self.records {
                    let item = unique
                        .entry(&record.command)
                        .or_insert_with(|| SuggestionSource {
                            command: zeroize::Zeroizing::new(record.command.clone()),
                            folded: Default::default(),
                            use_count: 0,
                            last_used_at: 0,
                        });
                    item.use_count += 1;
                    item.last_used_at = item.last_used_at.max(record.finished_at);
                }
                unique.into_values().collect::<Vec<_>>().into()
            })
            .clone()
    }
}

// The draft belongs to the pane, not the shared (possibly persistent) history.
// Keep only the last top matches, and erase them with the draft on invalidation.
#[derive(Default)]
pub(crate) struct SuggestionCache {
    revision: u64,
    query: String,
    matches: Box<[TerminalAutosuggestCandidate]>,
    matching: Vec<usize>,
}

impl SuggestionCache {
    pub(crate) fn draft_changed(&mut self, next: &str) {
        if next.len() > self.query.len()
            && !self.query.is_empty()
            && next.is_ascii()
            && next.starts_with(&self.query)
        {
            // The original prefix is still part of this live draft. Retain only row indices.
            for candidate in &mut self.matches {
                candidate.command.zeroize();
            }
            self.matches = Box::default();
        } else {
            *self = Self::default();
        }
    }
}
impl Drop for SuggestionCache {
    fn drop(&mut self) {
        self.query.zeroize();
        for candidate in &mut self.matches {
            candidate.command.zeroize();
        }
    }
}

impl Drop for TerminalCommandHistoryState {
    fn drop(&mut self) {
        for record in &mut self.records {
            record.command.zeroize();
        }
        for mut command in self.removed_before_restore.drain() {
            command.zeroize();
        }
    }
}

impl SharedTerminalCommandHistory {
    pub(crate) fn adopt_pending_local_commands(&self, pending: &Self) {
        if Arc::ptr_eq(&self.state, &pending.state) {
            return;
        }
        // A slow shell profile can finish after the user has already submitted input.
        let mut pending = pending.state.lock();
        let mut state = self.state.lock();
        state.records.append(&mut pending.records);
        pending.invalidate();
        state.invalidate();
        state.trim();
    }

    pub fn from_commands(commands: Vec<String>) -> Self {
        let history = Self::default();
        history.set_local_shell_history(true, || commands);
        history
    }

    /// The terminal, command bar and detached sessions share this handle. Replace only
    /// the file-backed seed; a live command can have exactly the same text as a seed.
    pub fn set_local_shell_history(&self, enabled: bool, load: impl FnOnce() -> Vec<String>) {
        let commands = if enabled { load() } else { Vec::new() };
        let now = now_millis();
        let command_count = commands.len();
        let mut records = commands
            .into_iter()
            .enumerate()
            .filter(|(_, command)| !command.trim().is_empty())
            .map(|(index, command)| {
                // Shell history is oldest-first, so retain that ordering when timestamps are absent.
                let used_at = now.saturating_sub(command_count.saturating_sub(index) as u64);
                TerminalAutosuggestCommandRecord {
                    command_id: format!("{SHELL_HISTORY_PREFIX}{used_at}-{index}"),
                    command,
                    started_at: used_at,
                    finished_at: used_at,
                }
            })
            .collect::<Vec<_>>();
        let mut state = self.state.lock();
        for mut record in state.records.drain(..) {
            if record.command_id.starts_with(SHELL_HISTORY_PREFIX) {
                record.command.zeroize();
            } else {
                records.push(record);
            }
        }
        trim_autosuggest_records(&mut records);
        state.records = records.into();
        state.invalidate();
    }

    pub fn same_history(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.state, &other.state)
    }
    pub fn history_revision(&self) -> u64 {
        self.state.lock().revision
    }
    pub fn visit_history(&self, mut visit: impl FnMut(usize, &TerminalAutosuggestCommandRecord)) {
        for (i, r) in self.state.lock().records.iter().enumerate() {
            visit(i, r)
        }
    }

    pub fn records(&self) -> Vec<TerminalAutosuggestCommandRecord> {
        self.state.lock().records.iter().cloned().collect()
    }

    pub(crate) fn candidates(
        &self,
        state: &TerminalAutosuggestInputState,
        limit: usize,
    ) -> Vec<TerminalAutosuggestCandidate> {
        if !state.is_cursor_at_end {
            return Vec::new();
        }
        let index = self.state.lock().suggestions();
        ranked_suggestions(&index, &state.value, limit, &mut (0..index.len()).collect())
    }

    pub(crate) fn pane_candidates(
        &self,
        query: &str,
        cache: &mut SuggestionCache,
    ) -> Vec<TerminalAutosuggestCandidate> {
        let mut state = self.state.lock();
        if cache.revision != state.revision || cache.query != query {
            let revision = state.revision;
            let index = state.suggestions();
            drop(state);
            // Unicode lowercasing can change a preceding character (e.g. final sigma).
            let mut matching = if cache.revision == revision
                && !cache.query.is_empty()
                && query.is_ascii()
                && query.starts_with(&cache.query)
                && !cache.query.trim().is_empty()
            {
                std::mem::take(&mut cache.matching)
            } else {
                (0..index.len()).collect()
            };
            let matches = ranked_suggestions(
                &index,
                query,
                TERMINAL_AUTOSUGGEST_MAX_CANDIDATES,
                &mut matching,
            );
            // A background restore or prune can finish while ranking without the lock.
            *cache = SuggestionCache {
                revision,
                query: query.to_owned(),
                matches: matches.into(),
                matching,
            };
            if self.state.lock().revision != revision {
                *cache = SuggestionCache::default();
                return Vec::new();
            }
        } else {
            drop(state);
        }
        cache.matches.to_vec()
    }

    pub(crate) fn ghost_text(&self, state: &TerminalAutosuggestInputState) -> Option<String> {
        let query = state.value.as_str();
        self.candidates(state, 1)
            .into_iter()
            .next()
            .and_then(|candidate| candidate.command.strip_prefix(query).map(str::to_string))
            .filter(|suffix| !suffix.is_empty())
    }

    pub(crate) fn record(&self, command: &str) -> bool {
        if command.trim().is_empty() {
            return false;
        }
        let now = now_millis();
        let mut state = self.state.lock();
        if state.paused {
            return false;
        }
        let id = uuid::Uuid::new_v4().to_string();
        let binding = state.persistence.clone();
        if binding.as_ref().is_some_and(|binding| binding.enabled()) {
            state.persistent_ids.insert(id.clone());
            if let Some(n) = &mut state.pending_tail {
                *n += 1;
            }
        } else {
            state.pending_tail = None;
        }
        state.records.push_back(TerminalAutosuggestCommandRecord {
            command_id: id,
            command: command.to_string(),
            started_at: now,
            finished_at: now,
        });
        state.invalidate();
        state.trim();

        drop(state);
        if let Some(binding) = binding.filter(|binding| binding.enabled()) {
            binding.changed();
        }
        true
    }

    pub fn remove(&self, command: &str) -> bool {
        let mut state = self.state.lock();
        state.pending_tail = None;
        let previous_len = state.records.len();
        let removed_ids = state
            .records
            .iter()
            .filter(|record| record.command == command)
            .map(|record| record.command_id.clone())
            .collect::<Vec<_>>();
        state.records.retain_mut(|record| {
            if record.command == command {
                record.command.zeroize();
                false
            } else {
                true
            }
        });
        for id in removed_ids {
            state.persistent_ids.remove(&id);
        }
        if !state.restored {
            state.removed_before_restore.insert(command.to_owned());
        }
        let binding = state.persistence.clone();
        let changed = state.records.len() != previous_len;
        if changed {
            state.invalidate();
        }
        drop(state);
        if let Some(binding) = binding {
            binding.changed();
        }
        changed
    }

    pub fn clear(&self) {
        let mut state = self.state.lock();
        for record in &mut state.records {
            record.command.zeroize();
        }
        state.records.clear();
        state.pending_tail = None;
        state.invalidate();
        state.persistent_ids.clear();
        state.restore_cleared = true;
        let binding = state.persistence.clone();
        drop(state);
        if let Some(binding) = binding {
            binding.changed();
        }
    }

    pub fn is_paused(&self) -> bool {
        self.state.lock().paused
    }

    pub fn set_paused(&self, paused: bool) {
        self.state.lock().paused = paused;
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TerminalAutosuggestInputState {
    pub value: String,
    pub cursor_index: usize,
    pub is_cursor_at_end: bool,
}

pub(crate) use oxideterm_gpui_terminal_view::TransientCommandHighlight;

#[derive(Debug, Eq, PartialEq)]
struct TransientLiteralQuery {
    query: String,
    case_sensitive: bool,
}

// The map key owns the only command ID. The two public IDs are derived on export,
// including for closed commands which can still receive a late exit status.
struct StoredCommandFact {
    source: TerminalCommandMarkDetectionSource,
    submitted_by: Option<TerminalCommandMarkDetectionSource>,
    command: Option<std::num::NonZeroUsize>,
    start_global_line: usize,
    command_global_line: usize,
    output_start_global_line: usize,
    end_global_line: Option<usize>,
    status: TerminalCommandFactStatus,
    confidence: TerminalCommandMarkConfidence,
    closed_by: Option<TerminalCommandMarkClosedBy>,
    exit_code: Option<i32>,
    created_at: u64,
    closed_at: Option<u64>,
}

#[derive(Default)]
pub(crate) struct PaneFacts {
    latest: Option<usize>,
    highlight: Option<TransientCommandHighlight>,
}

#[derive(Default)]
pub(crate) struct CommandFactLedger {
    latest: Option<usize>,
    audit: Option<oxideterm_audit::AuditContext>,
    audit_commands: HashMap<String, oxideterm_audit::AuditOperation>,
    // Preserve submission order even when the shell closes an earlier ID late.
    facts: IndexMap<Box<str>, StoredCommandFact>,
    fact_text_bytes: usize,
    // Facts are append-only: indices never change, even for late shell replies.
    commands: indexmap::IndexSet<Arc<str>>,
    ai_records: std::collections::VecDeque<(usize, u64)>,
    autosuggest_records: Vec<TerminalAutosuggestCommandRecord>,
    transient_command_highlight: Option<TransientCommandHighlight>,
}

impl CommandFactLedger {
    // Keep the chronological ledger shared; only the live range is pane-local.
    pub(crate) fn swap_pane(&mut self, state: &mut PaneFacts) {
        std::mem::swap(&mut self.latest, &mut state.latest);
        std::mem::swap(&mut self.transient_command_highlight, &mut state.highlight);
    }

    pub(crate) fn retire_pane(&mut self, state: &mut PaneFacts) {
        self.swap_pane(state);
        self.invalidate_open(TerminalCommandMarkClosedBy::SessionLost);
        if let Some((id, _)) = self.latest.and_then(|index| self.facts.get_index(index)) {
            self.audit_commands.remove(id.as_ref());
        }
        self.swap_pane(state);
    }

    pub(crate) fn set_audit_context(&mut self, context: Option<oxideterm_audit::AuditContext>) {
        // In-flight guards retain their original connection snapshot.
        self.audit = context;
    }

    pub(crate) fn with_audit(context: Option<oxideterm_audit::AuditContext>) -> Self {
        Self {
            audit: context,
            ..Self::default()
        }
    }

    pub(crate) fn audit_enabled(&self) -> bool {
        self.audit.is_some()
    }

    pub(crate) fn record_dispatch(
        &self,
        command_id: Option<&str>,
        parent_id: Option<&str>,
        source: oxideterm_audit::AuditSource,
        sent: bool,
    ) {
        let Some(mut context) = self.audit.clone() else {
            return;
        };
        let request = oxideterm_audit::AuditContext::current_request();
        if let Some(request) = &request {
            context.agent_id = request.agent_id.clone();
            if context.parent_id.is_none() {
                context.parent_id = request.parent_id.clone();
            }
        }
        let request_source = request.map(|request| request.source);
        context.source = request_source
            .filter(|source| {
                matches!(
                    source,
                    oxideterm_audit::AuditSource::Ai
                        | oxideterm_audit::AuditSource::Mcp
                        | oxideterm_audit::AuditSource::Plugin
                        | oxideterm_audit::AuditSource::Cli
                )
            })
            .unwrap_or(source);
        let inherited_parent = context.parent_id.clone();
        context.parent_id = command_id
            .and_then(|id| self.audit_commands.get(id))
            .and_then(oxideterm_audit::AuditOperation::id)
            .map(str::to_string)
            .or_else(|| parent_id.map(str::to_string))
            .or(inherited_parent);
        context
            .operation(
                oxideterm_audit::AuditCategory::Automation,
                "command_dispatch",
                None,
            )
            .finish(
                if sent {
                    oxideterm_audit::AuditOutcome::Sent
                } else {
                    oxideterm_audit::AuditOutcome::Failed
                },
                oxideterm_audit::AuditEvidence::Dispatch,
                None,
                None,
            );
    }

    pub(crate) fn disable_audit(&mut self) {
        self.audit = None;
        self.audit_commands.clear();
    }

    pub(crate) fn interrupt_audit_commands(&mut self) {
        self.audit_commands.clear();
    }

    pub(crate) fn invalidate_open(&mut self, reason: TerminalCommandMarkClosedBy) {
        self.transient_command_highlight = None;
        if let Some((_, fact)) = self
            .latest
            .and_then(|index| self.facts.get_index_mut(index))
            && fact.status == TerminalCommandFactStatus::Open
        {
            fact.status = TerminalCommandFactStatus::Stale;
            fact.closed_by = Some(reason);
            fact.closed_at = Some(now_millis());
        }
    }

    pub(crate) fn facts(&self) -> Vec<TerminalCommandFact> {
        self.facts
            .iter()
            .map(|(id, fact)| TerminalCommandFact {
                fact_id: format!("native-command-fact-{id}"),
                client_mark_id: id.to_string(),
                source: fact.source,
                submitted_by: fact.submitted_by,
                command: fact
                    .command
                    .map(|slot| self.commands[slot.get() - 1].to_string()),
                start_global_line: fact.start_global_line,
                command_global_line: fact.command_global_line,
                output_start_global_line: fact.output_start_global_line,
                end_global_line: fact.end_global_line,
                status: fact.status,
                confidence: fact.confidence,
                closed_by: fact.closed_by,
                exit_code: fact.exit_code,
                created_at: fact.created_at,
                closed_at: fact.closed_at,
            })
            .collect()
    }

    pub(crate) fn fact_storage_bytes(&self) -> usize {
        // Exclude the map's control bytes rather than scanning every historical command.
        self.facts.capacity() * std::mem::size_of::<(Box<str>, StoredCommandFact)>()
            + self.commands.capacity() * std::mem::size_of::<Arc<str>>()
            + self.ai_records.capacity() * std::mem::size_of::<(usize, u64)>()
            + self.fact_text_bytes
    }

    pub(crate) fn ai_records(&self) -> Vec<TerminalAiCommandRecord> {
        self.ai_records
            .iter()
            .filter_map(|&(index, started_at)| {
                let (id, fact) = self.facts.get_index(index)?;
                Some(TerminalAiCommandRecord {
                    command_id: id.to_string(),
                    command: self.commands[fact.command?.get() - 1].trim().to_owned(),
                    source: fact.source,
                    status: fact.status,
                    started_at,
                    finished_at: fact.closed_at,
                    exit_code: fact.exit_code,
                    start_line: fact.start_global_line,
                    end_line: fact.end_global_line,
                })
            })
            .collect()
    }

    pub(crate) fn ai_command_status(&self, id: &str) -> Option<TerminalCommandFactStatus> {
        let (index, _, fact) = self.facts.get_full(id)?;
        self.ai_records
            .iter()
            .rev()
            .any(|&(i, _)| i == index)
            .then_some(fact.status)
    }

    pub(crate) fn autosuggest_records(&self) -> Vec<TerminalAutosuggestCommandRecord> {
        self.autosuggest_records.clone()
    }

    pub(crate) fn transient_command_highlight(&self) -> Option<TransientCommandHighlight> {
        self.transient_command_highlight.clone()
    }

    pub(crate) fn autosuggest_ghost_text(
        &self,
        state: &TerminalAutosuggestInputState,
    ) -> Option<String> {
        let query = state.value.trim_start();
        if query.is_empty() || !state.is_cursor_at_end {
            return None;
        }
        self.autosuggest_records
            .iter()
            .rev()
            .find_map(|record| {
                (record.command.starts_with(query) && record.command != query)
                    .then(|| record.command[query.len()..].to_string())
            })
            .filter(|suffix| !suffix.is_empty())
    }

    pub(crate) fn remove_autosuggest_command(&mut self, command: &str) -> bool {
        let previous_len = self.autosuggest_records.len();
        self.autosuggest_records
            .retain(|record| record.command != command);
        self.autosuggest_records.len() != previous_len
    }

    pub(crate) fn record_runtime_autosuggest_command(&mut self, command: &str) {
        if command.trim().is_empty() {
            return;
        }
        let now = now_millis();
        self.autosuggest_records
            .push(TerminalAutosuggestCommandRecord {
                command_id: format!("runtime-autosuggest-{now}"),
                command: command.to_string(),
                started_at: now,
                finished_at: now,
            });
        trim_autosuggest_records(&mut self.autosuggest_records);
    }

    pub(crate) fn create_from_mark(&mut self, mark: &TerminalCommandMark) {
        if mark.is_bookmark() {
            return;
        }
        if let Some((index, _, fact)) = self.facts.get_full_mut(mark.command_id.as_str()) {
            // A shell boundary refines the existing dispatch; it must not
            // launch a second audit operation or reopen a completed fact.
            if mark.submitted_by.is_some() && fact.status == TerminalCommandFactStatus::Open {
                fact.submitted_by = mark.submitted_by;
                fact.command_global_line = mark.command_line;
                fact.start_global_line = mark.start_line;
                fact.output_start_global_line = mark.output_start_line();
                fact.confidence = mark.confidence;
                if let Some(highlight) = self
                    .transient_command_highlight
                    .as_mut()
                    .filter(|h| h.command_id.as_ref() == mark.command_id)
                {
                    highlight.output_start_global_line = mark.output_start_line();
                }
                Self::record_ai_command_if_eligible(&mut self.ai_records, index, mark, fact);
            }
            return;
        }

        self.close_previous_open(mark.start_line);
        if let Some(context) = &self.audit {
            let mut context = context.clone();
            let request = oxideterm_audit::AuditContext::current_request();
            if let Some(request) = &request {
                context.agent_id = request.agent_id.clone();
                if context.parent_id.is_none() {
                    context.parent_id = request.parent_id.clone();
                }
            }
            let request_source = request.map(|request| request.source);
            context.source = request_source
                .filter(|source| {
                    matches!(
                        source,
                        oxideterm_audit::AuditSource::Ai
                            | oxideterm_audit::AuditSource::Mcp
                            | oxideterm_audit::AuditSource::Plugin
                            | oxideterm_audit::AuditSource::Cli
                    )
                })
                .unwrap_or(match mark.submitted_by.unwrap_or(mark.detection_source) {
                    TerminalCommandMarkDetectionSource::Ai => oxideterm_audit::AuditSource::Ai,
                    TerminalCommandMarkDetectionSource::Broadcast => {
                        oxideterm_audit::AuditSource::Broadcast
                    }
                    TerminalCommandMarkDetectionSource::CommandBar => {
                        oxideterm_audit::AuditSource::CommandBar
                    }
                    TerminalCommandMarkDetectionSource::QuickCommand => {
                        oxideterm_audit::AuditSource::QuickCommand
                    }
                    _ => oxideterm_audit::AuditSource::User,
                });
            self.audit_commands.insert(
                mark.command_id.clone(),
                context.operation(
                    oxideterm_audit::AuditCategory::Command,
                    "command_execute",
                    mark.command.as_deref(),
                ),
            );
        }
        // The pane owns one derived query for only the latest command fact. Replacing
        // it here prevents a prior grep query from leaking into later output.
        self.transient_command_highlight = mark
            .command
            .as_deref()
            .and_then(transient_literal_query)
            .map(|query| TransientCommandHighlight {
                command_id: Arc::from(mark.command_id.as_str()),
                query: Arc::from(query.query),
                case_sensitive: query.case_sensitive,
                output_start_global_line: mark.output_start_line(),
                output_end_global_line: None,
            });
        let fact = StoredCommandFact {
            source: mark.detection_source,
            submitted_by: mark.submitted_by,
            command: mark
                .command
                .as_ref()
                .filter(|text| !text.trim().is_empty())
                .and_then(|text| {
                    let (index, inserted) = self.commands.insert_full(Arc::clone(text));
                    if inserted {
                        self.fact_text_bytes += text.len();
                    }
                    std::num::NonZeroUsize::new(index + 1)
                }),
            start_global_line: mark.start_line,
            command_global_line: mark.command_line,
            output_start_global_line: mark.output_start_line(),
            end_global_line: None,
            status: TerminalCommandFactStatus::Open,
            confidence: mark.confidence,
            closed_by: None,
            exit_code: None,
            created_at: now_millis(),
            closed_at: None,
        };
        Self::record_ai_command_if_eligible(&mut self.ai_records, self.facts.len(), mark, &fact);
        self.fact_text_bytes += mark.command_id.len();
        self.latest = Some(self.facts.len());
        self.facts.insert(Box::from(mark.command_id.as_str()), fact);
    }

    pub(crate) fn trim_history(&mut self, lines: usize) {
        // Closed facts are historical metadata, not live grid annotations. Only
        // the latest open fact needs rebasing before its closing boundary arrives.
        if let Some((_, fact)) = self
            .latest
            .and_then(|index| self.facts.get_index_mut(index))
            && fact.status == TerminalCommandFactStatus::Open
        {
            fact.start_global_line = fact.start_global_line.saturating_sub(lines);
            fact.command_global_line = fact.command_global_line.saturating_sub(lines);
            fact.output_start_global_line = fact.output_start_global_line.saturating_sub(lines);
            fact.end_global_line = fact.end_global_line.map(|end| end.saturating_sub(lines));
        }
        if let Some(highlight) = &mut self.transient_command_highlight {
            if highlight
                .output_end_global_line
                .is_some_and(|end| end < lines)
            {
                self.transient_command_highlight = None;
            } else {
                highlight.output_start_global_line =
                    highlight.output_start_global_line.saturating_sub(lines);
                highlight.output_end_global_line = highlight
                    .output_end_global_line
                    .map(|end| end.saturating_sub(lines));
            }
        }
    }

    pub(crate) fn reflow_visual_ranges(&mut self, marks: &[TerminalCommandMark]) {
        if let Some((id, fact)) = self
            .latest
            .and_then(|index| self.facts.get_index_mut(index))
            && fact.status == TerminalCommandFactStatus::Open
            && let Some(mark) = marks.iter().find(|mark| mark.command_id == id.as_ref())
        {
            fact.start_global_line = mark.start_line;
            fact.command_global_line = mark.command_line;
            fact.output_start_global_line = mark.output_start_line();
            fact.end_global_line = mark.end_line;
        }
        if let Some(highlight) = &mut self.transient_command_highlight {
            if let Some(mark) = marks
                .iter()
                .find(|mark| mark.command_id == highlight.command_id.as_ref() && !mark.stale)
            {
                highlight.output_start_global_line = mark.output_start_line();
                highlight.output_end_global_line = mark.end_line;
            } else {
                self.transient_command_highlight = None;
            }
        }
    }

    pub(crate) fn record_cleared_execution(&mut self, mark: &TerminalCommandMark) {
        // An execution from the discarded grid may predate the live submission.
        // Record it by id without advancing the live pane's open fact or audit.
        let preserve = self
            .latest
            .and_then(|i| self.facts.get_index(i))
            .is_some_and(|(id, fact)| {
                id.as_ref() != mark.command_id.as_str()
                    && fact.status == TerminalCommandFactStatus::Open
            });
        let mut live = PaneFacts::default();
        if preserve {
            self.swap_pane(&mut live);
        }
        self.create_from_mark(mark);
        if preserve {
            self.swap_pane(&mut live);
        } else {
            self.reflow_visual_ranges(&[]);
        }
    }

    pub(crate) fn retire_cleared_submission(&mut self, mut mark: TerminalCommandMark) {
        if self
            .facts
            .get(mark.command_id.as_str())
            .is_some_and(|fact| fact.status == TerminalCommandFactStatus::Open)
        {
            mark.stale = true;
            mark.closed_by = Some(TerminalCommandMarkClosedBy::TerminalReset);
            self.close_from_mark(&mark);
        }
    }

    pub(crate) fn close_from_mark(&mut self, mark: &TerminalCommandMark) {
        if let Some(operation) = self.audit_commands.remove(&mark.command_id) {
            use oxideterm_audit::{AuditEvidence, AuditOutcome};
            let evidence = if mark.closed_by == Some(TerminalCommandMarkClosedBy::ShellIntegration)
            {
                AuditEvidence::ShellIntegration
            } else {
                AuditEvidence::InputInference
            };
            let outcome = if evidence == AuditEvidence::ShellIntegration {
                match mark.exit_code {
                    Some(0) => AuditOutcome::Succeeded,
                    Some(_) => AuditOutcome::Failed,
                    None => AuditOutcome::Unknown,
                }
            } else {
                AuditOutcome::Unknown
            };
            operation.finish(outcome, evidence, mark.exit_code, None);
        }
        let mut end_line = None;
        if let Some((index, _, fact)) = self.facts.get_full_mut(mark.command_id.as_str()) {
            fact.submitted_by = mark.submitted_by.or(fact.submitted_by);
            // The exit status survives a host clear, but the new cursor cannot
            // describe the end of output in the discarded grid.
            let detached = mark.detached_from_grid();
            fact.end_global_line = (!detached).then_some(
                mark.end_line
                    .unwrap_or(mark.start_line)
                    .max(mark.start_line),
            );
            fact.status = if mark.stale
                && !(detached
                    && mark.closed_by == Some(TerminalCommandMarkClosedBy::ShellIntegration))
            {
                TerminalCommandFactStatus::Stale
            } else {
                TerminalCommandFactStatus::Closed
            };
            fact.closed_by = mark.closed_by;
            fact.exit_code = mark.exit_code;
            fact.closed_at = Some(mark.finished_at.unwrap_or_else(now_millis));
            end_line = fact.end_global_line;
            Self::record_ai_command_if_eligible(&mut self.ai_records, index, mark, fact);
        }

        if self
            .transient_command_highlight
            .as_ref()
            .is_some_and(|highlight| highlight.command_id.as_ref() == mark.command_id)
        {
            if mark.stale {
                self.transient_command_highlight = None;
            } else if let Some(highlight) = self.transient_command_highlight.as_mut() {
                highlight.output_end_global_line = end_line;
            }
        }
    }

    fn close_previous_open(&mut self, next_start_line: usize) {
        if let Some((id, _)) = self.latest.and_then(|index| self.facts.get_index(index))
            && let Some(operation) = self.audit_commands.remove(id.as_ref())
        {
            operation.finish(
                oxideterm_audit::AuditOutcome::Unknown,
                oxideterm_audit::AuditEvidence::InputInference,
                None,
                None,
            );
        }
        // Each insertion closes its predecessor before appending the new open fact.
        if let Some((_, fact)) = self
            .latest
            .and_then(|index| self.facts.get_index_mut(index))
            && fact.status == TerminalCommandFactStatus::Open
        {
            fact.status = TerminalCommandFactStatus::Closed;
            fact.end_global_line = Some(
                next_start_line
                    .saturating_sub(1)
                    .max(fact.start_global_line),
            );
            fact.closed_by = Some(TerminalCommandMarkClosedBy::NextCommand);
            fact.closed_at = Some(now_millis());
        }
    }

    fn record_ai_command_if_eligible(
        ai_records: &mut std::collections::VecDeque<(usize, u64)>,
        index: usize,
        mark: &TerminalCommandMark,
        fact: &StoredCommandFact,
    ) {
        if fact.command.is_none() || fact.confidence != TerminalCommandMarkConfidence::High {
            return;
        }
        if !matches!(
            fact.source,
            TerminalCommandMarkDetectionSource::CommandBar
                | TerminalCommandMarkDetectionSource::Ai
                | TerminalCommandMarkDetectionSource::Broadcast
                | TerminalCommandMarkDetectionSource::ShellIntegration
        ) {
            return;
        }
        if ai_records.iter().rev().any(|&(i, _)| i == index) {
            return;
        }
        const MAX_AI_RECORDS: usize = 200;
        if ai_records.len() == MAX_AI_RECORDS {
            ai_records.pop_front();
        }
        ai_records.push_back((index, mark.started_at));
    }
}

fn transient_literal_query(command: &str) -> Option<TransientLiteralQuery> {
    // Keep the first stage intentionally conservative: unsupported shell syntax
    // or grep/rg options produce no transient highlight instead of a wrong one.
    let tokens = command.split_whitespace().collect::<Vec<_>>();
    let mut command_position = true;
    let mut index = 0;
    while index < tokens.len() {
        let token = tokens[index];
        if is_shell_separator(token) {
            command_position = true;
            index += 1;
            continue;
        }
        if command_position {
            command_position = false;
            let executable = token.rsplit(['/', '\\']).next().unwrap_or(token);
            let executable = executable.strip_suffix(".exe").unwrap_or(executable);
            if executable.eq_ignore_ascii_case("grep") || executable.eq_ignore_ascii_case("rg") {
                return literal_query_after_command(&tokens[index + 1..]);
            }
        }
        index += 1;
    }
    None
}

fn ranked_suggestions(
    index: &[SuggestionSource],
    query: &str,
    limit: usize,
    matching: &mut Vec<usize>,
) -> Vec<TerminalAutosuggestCandidate> {
    if query.trim().is_empty() || limit == 0 {
        return Vec::new();
    }
    struct Match<'a> {
        command: &'a str,
        score: f64,
        use_count: usize,
        last_used_at: u64,
    }
    let folded = zeroize::Zeroizing::new(query.to_lowercase());
    let mut candidates = Vec::new();
    matching.retain(|&i| {
        let item = &index[i];
        let command = item.command.as_str();
        let score = if command.starts_with(query) {
            1000. + query.len() as f64 * 8.
        } else {
            folded_autosuggest_score(
                item.folded
                    .get_or_init(|| zeroize::Zeroizing::new(command.to_lowercase())),
                &folded,
                query.len(),
            )
        };
        if score <= 0. {
            return false;
        }
        if command != query {
            candidates.push(Match {
                command,
                score,
                use_count: item.use_count,
                last_used_at: item.last_used_at,
            });
        }
        true
    });
    let compare = |left: &Match<'_>, right: &Match<'_>| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| right.use_count.cmp(&left.use_count))
            .then_with(|| right.last_used_at.cmp(&left.last_used_at))
            .then_with(|| left.command.cmp(right.command))
    };
    if candidates.len() > limit {
        candidates.select_nth_unstable_by(limit - 1, compare);
        candidates.truncate(limit);
    }
    candidates.sort_unstable_by(compare);
    candidates
        .into_iter()
        .map(|candidate| TerminalAutosuggestCandidate {
            command: candidate.command.to_owned(),
            kind: TerminalAutosuggestCandidateKind::History,
            use_count: candidate.use_count,
            last_used_at: candidate.last_used_at,
        })
        .collect()
}

pub(crate) fn ranked_quick_command_suggestions(
    commands: &[TerminalQuickCommandSuggestion],
    query: &str,
    limit: usize,
) -> Vec<TerminalAutosuggestCandidate> {
    let trimmed = query.trim_start();
    if trimmed.is_empty() || limit == 0 || commands.is_empty() {
        return Vec::new();
    }
    struct Match<'a> {
        item: &'a TerminalQuickCommandSuggestion,
        score: f64,
    }
    let folded_query = zeroize::Zeroizing::new(trimmed.to_lowercase());
    let mut matches = Vec::new();
    for item in commands {
        let command = item.command.as_str();
        if command.trim().is_empty() {
            continue;
        }
        if !item.requires_modal && command == query {
            continue;
        }
        let command_score = if command.starts_with(trimmed) {
            1000.0 + trimmed.len() as f64 * 8.0
        } else {
            let folded = zeroize::Zeroizing::new(command.to_lowercase());
            folded_autosuggest_score(&folded, &folded_query, trimmed.len())
        };
        let name_score = if item.name.starts_with(trimmed) {
            1000.0 + trimmed.len() as f64 * 8.0
        } else {
            let folded = zeroize::Zeroizing::new(item.name.to_lowercase());
            folded_autosuggest_score(&folded, &folded_query, trimmed.len())
        };
        let score = command_score.max(name_score);
        if score <= 0.0 {
            continue;
        }
        matches.push(Match { item, score });
    }
    let compare = |left: &Match<'_>, right: &Match<'_>| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| left.item.name.cmp(&right.item.name))
            .then_with(|| left.item.command.cmp(&right.item.command))
    };
    if matches.len() > limit {
        matches.select_nth_unstable_by(limit - 1, compare);
        matches.truncate(limit);
    }
    matches.sort_unstable_by(compare);
    matches
        .into_iter()
        .map(|entry| TerminalAutosuggestCandidate {
            command: entry.item.command.clone(),
            kind: TerminalAutosuggestCandidateKind::QuickCommand {
                id: entry.item.id.clone(),
                name: entry.item.name.clone(),
                requires_modal: entry.item.requires_modal,
            },
            use_count: 0,
            last_used_at: 0,
        })
        .collect()
}

pub(crate) fn merge_autosuggest_candidates(
    quick: Vec<TerminalAutosuggestCandidate>,
    history: Vec<TerminalAutosuggestCandidate>,
) -> Vec<TerminalAutosuggestCandidate> {
    if quick.is_empty() {
        return history;
    }
    let limit = TERMINAL_AUTOSUGGEST_MAX_CANDIDATES;
    // Cap quick commands when history also matched so saved snippets never crowd out recent history.
    let quick_cap = if history.is_empty() {
        limit
    } else {
        (limit / 2).max(1)
    };
    let mut merged = Vec::with_capacity(limit);
    let mut seen = std::collections::HashSet::with_capacity(limit);
    for candidate in quick.into_iter().take(quick_cap) {
        if seen.insert(candidate.command.clone()) {
            merged.push(candidate);
        }
    }
    for candidate in history {
        if merged.len() >= limit {
            break;
        }
        if seen.insert(candidate.command.clone()) {
            merged.push(candidate);
        }
    }
    merged
}

fn trim_autosuggest_records(records: &mut Vec<TerminalAutosuggestCommandRecord>) {
    if records.len() > MAX_AUTOSUGGEST_RECORDS {
        let overflow = records.len() - MAX_AUTOSUGGEST_RECORDS;
        for record in &mut records[..overflow] {
            record.command.zeroize();
        }
        records.drain(0..overflow);
    }
}

fn literal_query_after_command(tokens: &[&str]) -> Option<TransientLiteralQuery> {
    let mut case_sensitive = true;
    let mut fixed_strings = false;
    let mut options_ended = false;
    for token in tokens {
        if is_shell_separator(token) {
            return None;
        }
        if !options_ended && *token == "--" {
            options_ended = true;
            continue;
        }
        if !options_ended && token.starts_with("--") {
            match *token {
                "--ignore-case" => case_sensitive = false,
                "--case-sensitive" => case_sensitive = true,
                "--fixed-strings" => fixed_strings = true,
                "--line-number" | "--with-filename" | "--no-filename" | "--only-matching"
                | "--no-color" | "--text" | "--hidden" => {}
                "--invert-match" | "--regexp" | "--smart-case" => return None,
                option if option.starts_with("--color=") => {}
                _ => return None,
            }
            continue;
        }
        if !options_ended && token.starts_with('-') && token.len() > 1 {
            for flag in token[1..].chars() {
                match flag {
                    'i' => case_sensitive = false,
                    's' => case_sensitive = true,
                    'F' => fixed_strings = true,
                    'n' | 'H' | 'h' | 'o' | 'u' | 'a' => {}
                    'v' | 'e' | 'S' => return None,
                    _ => return None,
                }
            }
            continue;
        }

        let query = simple_query_token(token)?;
        if query.chars().count() > MAX_HIGHLIGHT_PATTERN_LENGTH
            || (!fixed_strings && query.chars().any(is_regex_meta_character))
        {
            return None;
        }
        let query = if case_sensitive {
            query.to_string()
        } else {
            query.to_lowercase()
        };
        return Some(TransientLiteralQuery {
            query,
            case_sensitive,
        });
    }
    None
}

fn simple_query_token(token: &str) -> Option<&str> {
    if token.is_empty()
        || token
            .chars()
            .any(|ch| matches!(ch, '$' | '`' | '<' | '>' | '&' | ';'))
    {
        return None;
    }
    let bytes = token.as_bytes();
    if matches!(bytes.first(), Some(b'\'') | Some(b'"')) {
        let quote = *bytes.first()?;
        if bytes.len() < 2 || bytes.last().copied() != Some(quote) {
            return None;
        }
        let inner = &token[1..token.len() - 1];
        return (!inner.is_empty() && !inner.as_bytes().contains(&quote)).then_some(inner);
    }
    (!token.contains('\'') && !token.contains('"')).then_some(token)
}

fn is_shell_separator(token: &str) -> bool {
    matches!(token, "|" | "||" | "&&" | ";")
}

fn is_regex_meta_character(ch: char) -> bool {
    matches!(
        ch,
        '.' | '^' | '$' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|' | '\\'
    )
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Keys;
    impl oxideterm_audit::AuditKeyProvider for Keys {
        fn load(
            &self,
            _: &str,
        ) -> Result<zeroize::Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
            Ok(zeroize::Zeroizing::new(vec![7; 32]))
        }
        fn create(
            &self,
            id: &str,
        ) -> Result<zeroize::Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
            self.load(id)
        }
    }

    fn mark(command_id: &str, command: Option<&str>, closed: bool) -> TerminalCommandMark {
        TerminalCommandMark {
            command_id: command_id.to_string(),
            command: command.map(Into::into),
            grid: None,
            start_line: 10,
            command_line: 10,
            command_line_clipped: false,
            output_start: None,
            output_end: None,
            end_line: closed.then_some(12),
            is_closed: closed,
            closed_by: closed.then_some(TerminalCommandMarkClosedBy::ShellIntegration),
            exit_code: closed.then_some(0),
            duration_ms: closed.then_some(20),
            detection_source: TerminalCommandMarkDetectionSource::ShellIntegration,
            submitted_by: None,
            confidence: TerminalCommandMarkConfidence::High,
            output_confidence: TerminalCommandMarkConfidence::High,
            stale: false,
            started_at: 100,
            finished_at: closed.then_some(120),
        }
    }

    #[test]
    fn quick_command_dispatch_and_shell_result_share_one_command_identity() {
        use oxideterm_audit::*;

        let directory = tempfile::tempdir().unwrap();
        oxideterm_audit::AuditStore::open(&directory.path().join("audit.db"), &Keys)
            .unwrap()
            .set_policy(oxideterm_audit::AuditPolicy {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let service =
            AuditService::with_key_provider(directory.path().join("audit.db"), Keys).unwrap();
        let mut context = AuditContext::new(service.client(), AuditSource::User)
            .session("ssh", "operator@example.invalid:22")
            .consumer();
        context.parent_id = Some("quick-batch-1".to_string());
        let mut ledger = CommandFactLedger::with_audit(Some(context));
        let mut started = mark("quick-target-1", Some("printf done"), false);
        started.detection_source = TerminalCommandMarkDetectionSource::QuickCommand;
        ledger.create_from_mark(&started);
        ledger.record_dispatch(
            Some(&started.command_id),
            Some("quick-batch-1"),
            AuditSource::QuickCommand,
            true,
        );
        let mut closed = mark("quick-target-1", Some("printf done"), true);
        closed.submitted_by = Some(TerminalCommandMarkDetectionSource::QuickCommand);
        ledger.close_from_mark(&closed);

        let page = futures::executor::block_on(service.client().query(AuditQuery {
            limit: 20,
            ..Default::default()
        }))
        .unwrap();
        let command_records = page
            .records
            .iter()
            .filter(|record| record.category == AuditCategory::Command)
            .map(|record| record.details.operation.as_ref().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(command_records.len(), 2);
        assert_eq!(command_records[0].id, command_records[1].id);
        assert!(
            command_records
                .iter()
                .all(|op| op.parent_id.as_deref() == Some("quick-batch-1")
                    && op.source == AuditSource::QuickCommand)
        );
        assert!(
            command_records
                .iter()
                .any(|op| op.outcome == AuditOutcome::Succeeded
                    && op.evidence == AuditEvidence::ShellIntegration)
        );
        let dispatch = page
            .records
            .iter()
            .filter(|record| record.category == AuditCategory::Automation)
            .find_map(|record| {
                record
                    .details
                    .operation
                    .as_ref()
                    .filter(|op| op.action == "command_dispatch")
            })
            .unwrap();
        assert_eq!(
            dispatch.parent_id.as_deref(),
            Some(command_records[0].id.as_str())
        );
        assert_eq!(dispatch.outcome, AuditOutcome::Sent);
    }

    #[test]
    fn audit_keeps_started_command_owner_when_the_terminal_context_changes() {
        use oxideterm_audit::*;
        let directory = tempfile::tempdir().unwrap();
        oxideterm_audit::AuditStore::open(&directory.path().join("audit.db"), &Keys)
            .unwrap()
            .set_policy(oxideterm_audit::AuditPolicy {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let service =
            AuditService::with_key_provider(directory.path().join("audit.db"), Keys).unwrap();
        let base = AuditContext::new(service.client(), AuditSource::User);
        let old = base.session("ssh", "alice@old.example:22").consumer();
        let new = base.session("ssh", "bob@new.example:2222").consumer();
        let mut ledger = CommandFactLedger::with_audit(Some(old.clone()));
        ledger.create_from_mark(&mark("old", Some("pwd"), false));
        ledger.set_audit_context(Some(new.clone()));
        ledger.close_from_mark(&mark("old", Some("pwd"), true));
        ledger.create_from_mark(&mark("new", Some("date"), false));
        ledger.close_from_mark(&mark("new", Some("date"), true));
        let page = futures::executor::block_on(service.client().query(AuditQuery {
            limit: 20,
            ..Default::default()
        }))
        .unwrap();
        let actual = page
            .records
            .iter()
            .map(|record| {
                let op = record.details.operation.as_ref().unwrap();
                (
                    record.details.target.as_ref().unwrap().as_str(),
                    op.session_id.as_deref(),
                    op.consumer_id.as_deref(),
                    op.outcome,
                    op.exit_code,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            actual,
            [
                (
                    "bob@new.example:2222",
                    new.session_id.as_deref(),
                    new.consumer_id.as_deref(),
                    AuditOutcome::Succeeded,
                    Some(0)
                ),
                (
                    "bob@new.example:2222",
                    new.session_id.as_deref(),
                    new.consumer_id.as_deref(),
                    AuditOutcome::Started,
                    None
                ),
                (
                    "alice@old.example:22",
                    old.session_id.as_deref(),
                    old.consumer_id.as_deref(),
                    AuditOutcome::Succeeded,
                    Some(0)
                ),
                (
                    "alice@old.example:22",
                    old.session_id.as_deref(),
                    old.consumer_id.as_deref(),
                    AuditOutcome::Started,
                    None
                ),
            ]
        );
    }

    #[test]
    fn audit_reuses_command_identity_and_does_not_infer_success_from_next_prompt() {
        use oxideterm_audit::*;
        let directory = tempfile::tempdir().unwrap();
        oxideterm_audit::AuditStore::open(&directory.path().join("audit.db"), &Keys)
            .unwrap()
            .set_policy(oxideterm_audit::AuditPolicy {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let service =
            AuditService::with_key_provider(directory.path().join("audit.db"), Keys).unwrap();
        let mut context = AuditContext::new(service.client(), AuditSource::User);
        context.session_id = Some("terminal-session".into());
        let mut ledger = CommandFactLedger::with_audit(Some(context));
        ledger.create_from_mark(&mark("cmd-unknown", None, false));
        ledger.close_from_mark(&mark("cmd-unknown", None, true));
        let first = mark("cmd-1", Some("pwd"), false);
        ledger.create_from_mark(&first);
        ledger.create_from_mark(&first);
        let mut closed = mark("cmd-1", Some("pwd"), true);
        closed.exit_code = Some(2);
        ledger.close_from_mark(&closed);
        ledger.close_from_mark(&closed);
        ledger.create_from_mark(&mark("cmd-2", Some("ls"), false));
        ledger.create_from_mark(&mark("cmd-3", Some("date"), false));
        drop(ledger);
        let page = futures::executor::block_on(service.client().query(AuditQuery {
            limit: 20,
            ..Default::default()
        }))
        .unwrap();
        let observations = page
            .records
            .iter()
            .map(|record| {
                let operation = record.details.operation.as_ref().unwrap();
                (
                    record.details.detail.as_ref().map(|value| value.as_str()),
                    operation.outcome,
                    operation.exit_code,
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(
            observations,
            [
                (Some("date"), AuditOutcome::Unknown, None),
                (Some("date"), AuditOutcome::Started, None),
                (Some("ls"), AuditOutcome::Unknown, None),
                (Some("ls"), AuditOutcome::Started, None),
                (Some("pwd"), AuditOutcome::Failed, Some(2)),
                (Some("pwd"), AuditOutcome::Started, None),
                (None, AuditOutcome::Succeeded, Some(0)),
                (None, AuditOutcome::Started, None),
            ]
        );
        assert_eq!(
            page.records[4].details.operation.as_ref().unwrap().id,
            page.records[5].details.operation.as_ref().unwrap().id
        );
    }

    #[test]
    fn closed_facts_keep_boundaries_but_only_nonblank_commands_enter_ai_history() {
        for (command, expected) in [("ls", vec!["ls"]), ("  ", vec![])] {
            let mut ledger = CommandFactLedger::default();
            ledger.create_from_mark(&mark("cmd-1", Some(command), false));
            ledger.close_from_mark(&mark("cmd-1", Some(command), true));
            let facts = ledger.facts();
            assert_eq!(facts.len(), 1);
            assert_eq!(facts[0].fact_id, "native-command-fact-cmd-1");
            assert_eq!(facts[0].client_mark_id, "cmd-1");
            assert_eq!(
                facts[0].command.as_deref(),
                (command == "ls").then_some("ls")
            );
            assert_eq!(facts[0].status, TerminalCommandFactStatus::Closed);
            assert_eq!(facts[0].end_global_line, Some(12));
            let records = ledger.ai_records();
            assert_eq!(
                records
                    .iter()
                    .map(|record| record.command.as_str())
                    .collect::<Vec<_>>(),
                expected
            );
            for record in records {
                assert_eq!(record.status, TerminalCommandFactStatus::Closed);
            }
        }

        let mut ledger = CommandFactLedger::default();
        ledger.create_from_mark(&mark("z", Some("pwd"), false));
        ledger.create_from_mark(&mark("a", Some("ls"), false));
        ledger.create_from_mark(&mark("z", Some("pwd"), false));
        ledger.close_from_mark(&mark("z", Some("pwd"), true));
        let export = ledger.facts();
        assert_eq!(export[0].fact_id, "native-command-fact-z");
        assert_eq!(export[0].command.as_deref(), Some("pwd"));
        assert_eq!(
            export
                .iter()
                .map(|fact| (fact.client_mark_id.as_str(), fact.status, fact.exit_code))
                .collect::<Vec<_>>(),
            [
                ("z", TerminalCommandFactStatus::Closed, Some(0)),
                ("a", TerminalCommandFactStatus::Open, None),
            ]
        );

        // The shell mark window is bounded, but an older command remains addressable.
        for i in 0..2_048 {
            ledger.create_from_mark(&mark(&format!("next-{i}"), None, false));
        }
        ledger.trim_history(1_000);
        let mut late = mark("a", Some("ls"), true);
        late.exit_code = Some(7);
        ledger.close_from_mark(&late);
        let export = ledger.facts();
        assert_eq!(export[0].client_mark_id, "z");
        assert_eq!(export[1].fact_id, "native-command-fact-a");
        assert_eq!(export[1].exit_code, Some(7));
        assert_eq!(export[2_049].client_mark_id, "next-2047");
        assert_eq!(export[2_049].status, TerminalCommandFactStatus::Open);
    }

    #[test]
    fn command_fact_ledger_records_and_exposes_runtime_autosuggest() {
        let mut ledger = CommandFactLedger::default();

        ledger.record_runtime_autosuggest_command("  git   status  ");
        ledger.record_runtime_autosuggest_command("  git   status  ");
        ledger.record_runtime_autosuggest_command("git status");
        ledger.record_runtime_autosuggest_command(" ");

        let records = ledger.autosuggest_records();
        assert_eq!(records.len(), 3);
        assert_eq!(records[0].command, "  git   status  ");
        assert_eq!(records[1].command, "  git   status  ");
        assert_eq!(records[2].command, "git status");
        assert!(ledger.remove_autosuggest_command("  git   status  "));
        assert_eq!(
            ledger
                .autosuggest_records()
                .iter()
                .map(|record| record.command.as_str())
                .collect::<Vec<_>>(),
            ["git status"],
        );

        let mut ledger = CommandFactLedger::default();
        ledger.record_runtime_autosuggest_command("git status");
        ledger.record_runtime_autosuggest_command("git stash list");

        assert_eq!(
            ledger.autosuggest_ghost_text(&TerminalAutosuggestInputState {
                value: "git sta".to_string(),
                cursor_index: 7,
                is_cursor_at_end: true,
            }),
            Some("sh list".to_string())
        );
        assert_eq!(
            ledger.autosuggest_ghost_text(&TerminalAutosuggestInputState {
                value: "git status".to_string(),
                cursor_index: 10,
                is_cursor_at_end: true,
            }),
            None
        );
        assert_eq!(
            ledger.autosuggest_ghost_text(&TerminalAutosuggestInputState {
                value: "git sta".to_string(),
                cursor_index: 3,
                is_cursor_at_end: false,
            }),
            None
        );
    }

    #[test]
    fn suggestions_rank_match_quality_before_activity_and_deduplicate_commands() {
        let history = SharedTerminalCommandHistory::from_commands(vec![
            "git status".into(),
            "git status".into(),
            "echo gts".into(),
            "GTS-cache".into(),
            "gts-tool".into(),
            "docker ps".into(),
        ]);
        let state = TerminalAutosuggestInputState {
            value: "gts".into(),
            cursor_index: 3,
            is_cursor_at_end: true,
        };
        let candidates = history.candidates(&state, 8);
        assert_eq!(
            candidates
                .iter()
                .map(|item| item.command.as_str())
                .collect::<Vec<_>>(),
            ["gts-tool", "GTS-cache", "echo gts", "git status"]
        );
        assert_eq!(candidates[3].use_count, 2);
        let mut cache = SuggestionCache::default();
        history.pane_candidates("g", &mut cache);
        cache.draft_changed("gt");
        history.pane_candidates("gt", &mut cache);
        cache.draft_changed("gts");
        assert!(history.pane_candidates("gts", &mut cache) == candidates);
        history.remove("git status");
        assert_eq!(history.pane_candidates("gts", &mut cache).len(), 3);
        assert_eq!(
            history
                .candidates(&state, 2)
                .into_iter()
                .map(|item| item.command)
                .collect::<Vec<_>>(),
            ["gts-tool", "GTS-cache"]
        );
        assert_eq!(
            history
                .candidates(
                    &TerminalAutosuggestInputState {
                        value: "git status".into(),
                        cursor_index: 10,
                        is_cursor_at_end: true,
                    },
                    8
                )
                .iter()
                .map(|item| item.command.as_str())
                .collect::<Vec<_>>(),
            Vec::<&str>::new()
        );
    }

    #[test]
    fn shared_command_history_keeps_commands_without_content_filtering() {
        let history = SharedTerminalCommandHistory::default();
        let command = "curl -H 'Authorization: Bearer example-token' https://example.test";

        assert!(history.record(command));
        assert_eq!(history.records().len(), 1);
        assert_eq!(history.records()[0].command, command);
        assert!(!format!("{:?}", history.records()[0]).contains(command));
    }

    #[test]
    fn shell_history_seed_preserves_recency_order_and_top_match_suffix() {
        let history = SharedTerminalCommandHistory::from_commands(vec![
            "docker ps".to_string(),
            "docker images".to_string(),
        ]);
        let state = TerminalAutosuggestInputState {
            value: "docker ".to_string(),
            cursor_index: 7,
            is_cursor_at_end: true,
        };
        let candidates = history.candidates(&state, 2);

        assert_eq!(
            candidates
                .into_iter()
                .map(|candidate| candidate.command)
                .collect::<Vec<_>>(),
            ["docker images", "docker ps"]
        );
        assert_eq!(history.ghost_text(&state), Some("images".to_string()));

        let other_view = history.clone();
        history.record("docker ps");
        history.set_local_shell_history(false, || panic!("disabled history read the shell file"));
        assert_eq!(
            other_view
                .records()
                .into_iter()
                .map(|r| r.command)
                .collect::<Vec<_>>(),
            ["docker ps"]
        );
        assert_eq!(other_view.ghost_text(&state).as_deref(), Some("ps"));
        history.set_local_shell_history(true, || vec!["docker logs".into()]);
        assert_eq!(
            other_view
                .records()
                .into_iter()
                .map(|r| r.command)
                .collect::<Vec<_>>(),
            ["docker logs", "docker ps"]
        );
    }

    #[test]
    fn history_eviction_keeps_live_query_on_retained_output_only() {
        let mut ledger = CommandFactLedger::default();
        let mut command = mark("grep", Some("ps -ef | grep dbx"), false);
        ledger.create_from_mark(&command);
        ledger.trim_history(11);
        assert!(command.trim_history(11));
        assert_eq!(
            ledger
                .transient_command_highlight()
                .unwrap()
                .output_start_global_line,
            0
        );
        command.is_closed = true;
        command.end_line = Some(1);
        ledger.close_from_mark(&command);
        assert_eq!(
            ledger
                .transient_command_highlight()
                .unwrap()
                .output_end_global_line,
            Some(1)
        );
        ledger.trim_history(2);
        assert!(ledger.transient_command_highlight().is_none());
        assert_eq!(
            ledger.facts()[0].command.as_deref(),
            Some("ps -ef | grep dbx")
        );
    }

    #[test]
    fn command_fact_ledger_limits_literal_query_to_latest_command() {
        let mut ledger = CommandFactLedger::default();
        ledger.create_from_mark(&mark("cmd-1", Some("ps -ef | grep -i dbx"), false));

        let highlight = ledger
            .transient_command_highlight()
            .expect("grep query highlight");
        assert_eq!(highlight.query.as_ref(), "dbx");
        assert!(!highlight.case_sensitive);
        assert_eq!(highlight.output_start_global_line, 11);

        let closed = mark("cmd-1", Some("ps -ef | grep -i dbx"), true);
        ledger.close_from_mark(&closed);
        assert_eq!(
            ledger
                .transient_command_highlight()
                .and_then(|highlight| highlight.output_end_global_line),
            Some(12)
        );

        let mut next = mark("cmd-2", Some("pwd"), false);
        next.start_line = 20;
        next.command_line = 20;
        ledger.create_from_mark(&next);

        assert!(ledger.transient_command_highlight().is_none());
        assert_eq!(
            transient_literal_query("rg needle"),
            Some(TransientLiteralQuery {
                query: "needle".to_string(),
                case_sensitive: true,
            })
        );
        assert!(transient_literal_query("grep 'db.*'").is_none());
    }
}
