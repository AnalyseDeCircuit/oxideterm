use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};
use web_time::SystemTime;

pub const DEFAULT_EVENT_LOG_CAPACITY: usize = 500;
pub const DEFAULT_NOTIFICATION_CAPACITY: usize = 200;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Default)]
pub enum ActivityView {
    #[default]
    Notifications,
    EventLog,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EventSeverity {
    Info,
    Warn,
    Error,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EventCategory {
    Connection,
    Reconnect,
    Node,
}

#[derive(Clone, Debug)]
pub struct EventLogEntry {
    pub id: u64,
    pub timestamp: SystemTime,
    pub severity: EventSeverity,
    pub category: EventCategory,
    pub node_id: Option<String>,
    pub connection_id: Option<String>,
    pub title: String,
    pub detail: Option<String>,
    pub source: &'static str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EventSeverityFilter {
    All,
    Error,
    Warn,
    Info,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EventCategoryFilter {
    All,
    Connection,
    Reconnect,
    Node,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EventFilter {
    pub severity: EventSeverityFilter,
    pub category: EventCategoryFilter,
}

impl Default for EventFilter {
    fn default() -> Self {
        Self {
            severity: EventSeverityFilter::All,
            category: EventCategoryFilter::All,
        }
    }
}

#[derive(Clone, Debug)]
pub struct EventLogState {
    pub entries: VecDeque<EventLogEntry>,
    pub revision: u64,
    pub next_id: u64,
    pub unread_count: u32,
    pub unread_errors: u32,
    pub filter: EventFilter,
    pub dnd_enabled: bool,
    capacity: usize,
}

impl Default for EventLogState {
    fn default() -> Self {
        Self::new(DEFAULT_EVENT_LOG_CAPACITY)
    }
}

impl EventLogState {
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            revision: 0,
            next_id: 1,
            unread_count: 0,
            unread_errors: 0,
            filter: EventFilter::default(),
            dnd_enabled: true,
            capacity,
        }
    }

    pub fn push(
        &mut self,
        severity: EventSeverity,
        category: EventCategory,
        node_id: Option<String>,
        connection_id: Option<String>,
        title: impl Into<String>,
        detail: Option<String>,
        source: &'static str,
    ) {
        self.entries.push_back(EventLogEntry {
            id: self.next_id,
            timestamp: SystemTime::now(),
            severity,
            category,
            node_id,
            connection_id,
            title: title.into(),
            detail,
            source,
        });
        self.next_id = self.next_id.saturating_add(1);
        self.revision = self.revision.wrapping_add(1);
        self.unread_count = self.unread_count.saturating_add(1);
        if severity == EventSeverity::Error {
            self.unread_errors = self.unread_errors.saturating_add(1);
        }
        // Unread events are always a suffix of the retained history.
        if self.entries.len() > self.capacity
            && let Some(old) = self.entries.pop_front()
        {
            if self.unread_count as usize > self.entries.len() {
                self.unread_count -= 1;
                if old.severity == EventSeverity::Error {
                    self.unread_errors -= 1;
                }
            }
        }
    }

    pub fn clear(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.entries.clear();
        self.unread_count = 0;
        self.unread_errors = 0;
    }

    pub fn mark_read(&mut self) {
        self.unread_count = 0;
        self.unread_errors = 0;
    }

    pub fn toggle_dnd(&mut self) {
        self.dnd_enabled = !self.dnd_enabled;
    }

    pub fn cycle_severity_filter(&mut self) {
        self.filter.severity = match self.filter.severity {
            EventSeverityFilter::All => EventSeverityFilter::Error,
            EventSeverityFilter::Error => EventSeverityFilter::Warn,
            EventSeverityFilter::Warn => EventSeverityFilter::Info,
            EventSeverityFilter::Info => EventSeverityFilter::All,
        };
    }

    pub fn cycle_category_filter(&mut self) {
        self.filter.category = match self.filter.category {
            EventCategoryFilter::All => EventCategoryFilter::Connection,
            EventCategoryFilter::Connection => EventCategoryFilter::Reconnect,
            EventCategoryFilter::Reconnect => EventCategoryFilter::Node,
            EventCategoryFilter::Node => EventCategoryFilter::All,
        };
    }

    pub fn matches_filter(&self, entry: &EventLogEntry) -> bool {
        let severity_matches = match self.filter.severity {
            EventSeverityFilter::All => true,
            EventSeverityFilter::Error => entry.severity == EventSeverity::Error,
            EventSeverityFilter::Warn => entry.severity == EventSeverity::Warn,
            EventSeverityFilter::Info => entry.severity == EventSeverity::Info,
        };
        let category_matches = match self.filter.category {
            EventCategoryFilter::All => true,
            EventCategoryFilter::Connection => entry.category == EventCategory::Connection,
            EventCategoryFilter::Reconnect => entry.category == EventCategory::Reconnect,
            EventCategoryFilter::Node => entry.category == EventCategory::Node,
        };
        severity_matches && category_matches
    }

    pub fn filtered_counts(&self) -> (usize, usize, usize) {
        let mut info = 0;
        let mut warn = 0;
        let mut error = 0;
        for entry in self
            .entries
            .iter()
            .filter(|entry| self.matches_filter(entry))
        {
            match entry.severity {
                EventSeverity::Info => info += 1,
                EventSeverity::Warn => warn += 1,
                EventSeverity::Error => error += 1,
            }
        }
        (info, warn, error)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NotificationKind {
    Connection,
    Security,
    Transfer,
    Update,
    Health,
    Plugin,
    Agent,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NotificationSeverity {
    Info,
    Warning,
    Error,
    Critical,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NotificationStatus {
    Unread,
    Read,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NotificationScope {
    Global,
    Node(String),
    Connection(String),
}

#[derive(Clone, Debug)]
pub struct NotificationEntry {
    pub id: u64,
    pub created_at: SystemTime,
    pub kind: NotificationKind,
    pub severity: NotificationSeverity,
    pub title: String,
    pub body: Option<String>,
    pub status: NotificationStatus,
    pub scope: NotificationScope,
    pub dedupe_key: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NotificationStatusFilter {
    All,
    Unread,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NotificationSeverityFilter {
    All,
    Critical,
    Error,
    Warning,
    Info,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NotificationKindFilter {
    All,
    Connection,
    Security,
    Transfer,
    Update,
    Health,
    Plugin,
    Agent,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NotificationFilter {
    pub status: NotificationStatusFilter,
    pub severity: NotificationSeverityFilter,
    pub kind: NotificationKindFilter,
}

impl Default for NotificationFilter {
    fn default() -> Self {
        Self {
            status: NotificationStatusFilter::All,
            severity: NotificationSeverityFilter::All,
            kind: NotificationKindFilter::All,
        }
    }
}

#[derive(Clone, Debug)]
pub struct NotificationState {
    pub snapshot: NotificationSnapshot,
    dedupe: HashMap<String, u64>,
    capacity: usize,
}

impl std::ops::Deref for NotificationState {
    type Target = NotificationSnapshot;
    fn deref(&self) -> &NotificationSnapshot {
        &self.snapshot
    }
}
impl std::ops::DerefMut for NotificationState {
    fn deref_mut(&mut self) -> &mut NotificationSnapshot {
        &mut self.snapshot
    }
}

#[derive(Clone, Debug)]
pub struct NotificationSnapshot {
    pub entries: Arc<VecDeque<Arc<NotificationEntry>>>,
    pub revision: u64,
    pub unread_without_agent_prompts: u32,
    pub next_id: u64,
    pub unread_count: u32,
    pub unread_critical_count: u32,
    pub filter: NotificationFilter,
    pub dnd_enabled: bool,
}

impl Default for NotificationState {
    fn default() -> Self {
        Self::new(DEFAULT_NOTIFICATION_CAPACITY)
    }
}

impl NotificationState {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            dedupe: HashMap::new(),
            snapshot: NotificationSnapshot {
                revision: 0,
                unread_without_agent_prompts: 0,
                entries: Arc::default(),
                next_id: 1,
                unread_count: 0,
                unread_critical_count: 0,
                filter: NotificationFilter::default(),
                dnd_enabled: true,
            },
        }
    }

    pub fn push(
        &mut self,
        kind: NotificationKind,
        severity: NotificationSeverity,
        title: impl Into<String>,
        body: Option<String>,
        scope: NotificationScope,
        dedupe_key: Option<String>,
    ) {
        let existing = dedupe_key
            .as_ref()
            .and_then(|k| self.dedupe.get(k))
            .and_then(|id| self.index(*id));
        let id = existing.map_or(self.next_id, |i| self.entries[i].id);
        let entry = Arc::new(NotificationEntry {
            id,
            created_at: SystemTime::now(),
            kind,
            severity,
            title: title.into(),
            body,
            status: NotificationStatus::Unread,
            scope,
            dedupe_key,
        });
        self.changed();
        self.account(&entry, true);
        if let Some(index) = existing {
            let old =
                std::mem::replace(&mut Arc::make_mut(&mut self.snapshot.entries)[index], entry);
            self.account(&old, false);
            return;
        }
        if let Some(key) = &entry.dedupe_key {
            self.dedupe.insert(key.clone(), id);
        }
        self.snapshot.next_id = self.next_id.saturating_add(1);
        Arc::make_mut(&mut self.snapshot.entries).push_back(entry);
        if self.entries.len() > self.capacity {
            self.remove_at(0);
        }
    }

    fn index(&self, id: u64) -> Option<usize> {
        self.entries.binary_search_by_key(&id, |e| e.id).ok()
    }

    fn changed(&mut self) {
        self.snapshot.revision = self.revision.wrapping_add(1);
    }

    fn account(&mut self, entry: &NotificationEntry, add: bool) {
        if entry.status == NotificationStatus::Read {
            return;
        }
        let adjust = |n: &mut u32| {
            if add {
                *n += 1;
            } else {
                *n -= 1;
            }
        };
        adjust(&mut self.snapshot.unread_count);
        if matches!(
            entry.severity,
            NotificationSeverity::Critical | NotificationSeverity::Error
        ) {
            adjust(&mut self.snapshot.unread_critical_count);
        }
        let duplicate = entry.kind == NotificationKind::Agent
            && entry.dedupe_key.as_deref().is_some_and(|key| {
                key.starts_with("agent-attention:")
                    && (key.ends_with(":ai.agents.approval")
                        || key.ends_with(":ai.questions.waiting"))
            });
        if !duplicate {
            adjust(&mut self.snapshot.unread_without_agent_prompts);
        }
    }

    fn forget(&mut self, entry: &NotificationEntry) {
        if entry.status == NotificationStatus::Unread {
            self.account(entry, false);
            if let Some(key) = &entry.dedupe_key {
                self.dedupe.remove(key);
            }
        }
    }

    pub fn resolve_connection_for_node(&mut self, node_id: &str) {
        let matches = |e: &NotificationEntry| {
            matches!(&e.scope,NotificationScope::Node(id) if id==node_id)
                && matches!(
                    e.kind,
                    NotificationKind::Connection | NotificationKind::Security
                )
        };
        if !self.entries.iter().any(|e| matches(e)) {
            return;
        }
        let mut entries = std::mem::take(&mut self.snapshot.entries);
        Arc::make_mut(&mut entries).retain(|e| {
            if matches(e) {
                self.forget(e);
                false
            } else {
                true
            }
        });
        self.snapshot.entries = entries;
        self.changed();
    }

    pub fn clear(&mut self) {
        self.snapshot.entries = Arc::default();
        self.reset_counts();
        self.changed();
    }

    fn reset_counts(&mut self) {
        self.dedupe.clear();
        self.snapshot.unread_count = 0;
        self.snapshot.unread_critical_count = 0;
        self.snapshot.unread_without_agent_prompts = 0;
    }

    pub fn mark_all_read(&mut self) {
        if self.unread_count == 0 {
            return;
        }
        for entry in Arc::make_mut(&mut self.snapshot.entries) {
            if entry.status == NotificationStatus::Unread {
                Arc::make_mut(entry).status = NotificationStatus::Read;
            }
        }
        self.reset_counts();
        self.changed();
    }

    pub fn mark_read(&mut self, id: u64) {
        if let Some(i) = self.index(id)
            && self.entries[i].status == NotificationStatus::Unread
        {
            let entry = self.entries[i].clone();
            self.forget(&entry);
            drop(entry);
            Arc::make_mut(&mut Arc::make_mut(&mut self.snapshot.entries)[i]).status =
                NotificationStatus::Read;
            self.changed();
        }
    }

    fn remove_at(&mut self, i: usize) {
        if let Some(entry) = Arc::make_mut(&mut self.snapshot.entries).remove(i) {
            self.forget(&entry);
            self.changed();
        }
    }

    pub fn remove(&mut self, id: u64) {
        if let Some(i) = self.index(id) {
            self.remove_at(i);
        }
    }

    pub fn toggle_dnd(&mut self) {
        self.dnd_enabled = !self.dnd_enabled;
    }

    pub fn cycle_status_filter(&mut self) {
        self.filter.status = match self.filter.status {
            NotificationStatusFilter::All => NotificationStatusFilter::Unread,
            NotificationStatusFilter::Unread => NotificationStatusFilter::All,
        };
    }

    pub fn set_severity_filter(&mut self, severity: NotificationSeverityFilter) {
        self.filter.severity = severity;
    }

    pub fn set_kind_filter(&mut self, kind: NotificationKindFilter) {
        self.filter.kind = kind;
    }

    pub fn cycle_severity_filter(&mut self) {
        self.filter.severity = match self.filter.severity {
            NotificationSeverityFilter::All => NotificationSeverityFilter::Critical,
            NotificationSeverityFilter::Critical => NotificationSeverityFilter::Error,
            NotificationSeverityFilter::Error => NotificationSeverityFilter::Warning,
            NotificationSeverityFilter::Warning => NotificationSeverityFilter::Info,
            NotificationSeverityFilter::Info => NotificationSeverityFilter::All,
        };
    }

    pub fn cycle_kind_filter(&mut self) {
        self.filter.kind = match self.filter.kind {
            NotificationKindFilter::All => NotificationKindFilter::Connection,
            NotificationKindFilter::Connection => NotificationKindFilter::Security,
            NotificationKindFilter::Security => NotificationKindFilter::Transfer,
            NotificationKindFilter::Transfer => NotificationKindFilter::Update,
            NotificationKindFilter::Update => NotificationKindFilter::Health,
            NotificationKindFilter::Health => NotificationKindFilter::Plugin,
            NotificationKindFilter::Plugin => NotificationKindFilter::Agent,
            NotificationKindFilter::Agent => NotificationKindFilter::All,
        };
    }

    pub fn recount(&mut self) {
        self.reset_counts();
        let entries = self.entries.clone();
        for e in entries
            .iter()
            .filter(|e| e.status == NotificationStatus::Unread)
        {
            self.account(e, true);
            if let Some(key) = &e.dedupe_key {
                self.dedupe.insert(key.clone(), e.id);
            }
        }
        self.changed();
    }
}

impl NotificationSnapshot {
    pub fn matches_filter(&self, entry: &NotificationEntry) -> bool {
        let status_matches = match self.filter.status {
            NotificationStatusFilter::All => true,
            NotificationStatusFilter::Unread => entry.status == NotificationStatus::Unread,
        };
        let severity_matches = match self.filter.severity {
            NotificationSeverityFilter::All => true,
            NotificationSeverityFilter::Critical => {
                entry.severity == NotificationSeverity::Critical
            }
            NotificationSeverityFilter::Error => entry.severity == NotificationSeverity::Error,
            NotificationSeverityFilter::Warning => entry.severity == NotificationSeverity::Warning,
            NotificationSeverityFilter::Info => entry.severity == NotificationSeverity::Info,
        };
        let kind_matches = match self.filter.kind {
            NotificationKindFilter::All => true,
            NotificationKindFilter::Connection => entry.kind == NotificationKind::Connection,
            NotificationKindFilter::Security => entry.kind == NotificationKind::Security,
            NotificationKindFilter::Transfer => entry.kind == NotificationKind::Transfer,
            NotificationKindFilter::Update => entry.kind == NotificationKind::Update,
            NotificationKindFilter::Health => entry.kind == NotificationKind::Health,
            NotificationKindFilter::Plugin => entry.kind == NotificationKind::Plugin,
            NotificationKindFilter::Agent => entry.kind == NotificationKind::Agent,
        };
        status_matches && severity_matches && kind_matches
    }
}

#[derive(Clone, Debug, Default)]
pub struct NotificationCenterState {
    pub active_view: ActivityView,
    pub event_log: EventLogState,
    pub notifications: NotificationState,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_dedupe_refreshes_unread_entry() {
        let mut state = NotificationState::default();

        state.push(
            NotificationKind::Connection,
            NotificationSeverity::Error,
            "Connection lost",
            Some("first".to_string()),
            NotificationScope::Node("node-a".to_string()),
            Some("connection-lost:node-a".to_string()),
        );
        state.push(
            NotificationKind::Connection,
            NotificationSeverity::Critical,
            "Connection lost again",
            Some("second".to_string()),
            NotificationScope::Node("node-a".to_string()),
            Some("connection-lost:node-a".to_string()),
        );

        assert_eq!(state.entries.len(), 1);
        assert_eq!(state.unread_count, 1);
        assert_eq!(state.unread_critical_count, 1);
        assert_eq!(state.entries[0].body.as_deref(), Some("second"));
        let snapshot = state.snapshot.clone();
        state.mark_read(1);
        state.mark_read(1);
        assert_eq!(snapshot.entries[0].status, NotificationStatus::Unread);
        assert_eq!((state.unread_count, state.unread_critical_count), (0, 0));
        state.push(
            NotificationKind::Connection,
            NotificationSeverity::Info,
            "retry",
            None,
            NotificationScope::Global,
            Some("connection-lost:node-a".into()),
        );
        assert_eq!(state.entries[1].title, "retry");
        state.remove(1);
        assert_eq!((state.unread_count, state.unread_critical_count), (1, 0));
    }

    #[test]
    fn event_log_counts_respect_filters() {
        let mut state = EventLogState::default();
        state.push(
            EventSeverity::Info,
            EventCategory::Connection,
            None,
            None,
            "connected",
            None,
            "test",
        );
        state.push(
            EventSeverity::Error,
            EventCategory::Node,
            Some("node-a".to_string()),
            None,
            "node error",
            None,
            "test",
        );

        assert_eq!(state.filtered_counts(), (1, 0, 1));
        state.filter.category = EventCategoryFilter::Node;
        assert_eq!(state.filtered_counts(), (0, 0, 1));
        state.capacity = 2;
        for title in ["third", "fourth"] {
            state.push(
                EventSeverity::Info,
                EventCategory::Node,
                None,
                None,
                title,
                None,
                "test",
            );
        }
        assert_eq!((state.unread_count, state.unread_errors), (2, 0));
        state.mark_read();
        state.push(
            EventSeverity::Error,
            EventCategory::Node,
            None,
            None,
            "new",
            None,
            "test",
        );
        assert_eq!((state.unread_count, state.unread_errors), (1, 1));
    }

    #[test]
    fn resolving_node_connection_notifications_removes_security_and_connection_only() {
        let mut state = NotificationState::default();
        state.push(
            NotificationKind::Connection,
            NotificationSeverity::Error,
            "Connection lost",
            None,
            NotificationScope::Node("node-a".to_string()),
            None,
        );
        state.push(
            NotificationKind::Transfer,
            NotificationSeverity::Warning,
            "Transfer paused",
            None,
            NotificationScope::Node("node-a".to_string()),
            None,
        );

        state.resolve_connection_for_node("node-a");

        assert_eq!(state.entries.len(), 1);
        assert_eq!(state.entries[0].kind, NotificationKind::Transfer);
    }
}
