use super::{SharedTerminalCommandHistory, TerminalAutosuggestCommandRecord, now_millis};
use parking_lot::Mutex;
use rusqlite::{Connection, params};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
    time::Duration,
};
use zeroize::{Zeroize, Zeroizing};

const MAX_SAVED_RECORDS: usize = 10_000;

#[derive(Clone)]
pub(super) struct HistoryBinding {
    scope: String,
    store: Weak<StoreState>,
}

impl HistoryBinding {
    pub(super) fn enabled(&self) -> bool {
        self.store
            .upgrade()
            .is_some_and(|store| store.enabled.load(Ordering::Relaxed))
    }

    pub(super) fn changed(&self) {
        if let Some(store) = self.store.upgrade() {
            let needs_worker = store.enabled.load(Ordering::Relaxed) || store.path.is_file();
            if needs_worker || store.has_worker() {
                store.dirty.lock().insert(self.scope.clone());
                store.wake_worker(needs_worker);
            }
        }
    }
}

struct ScopedHistory {
    label: String,
    history: SharedTerminalCommandHistory,
}

/// Scope creation and retirement share this lock so restore cannot recreate a retired entry.
#[derive(Default)]
struct HistoryRegistry {
    histories: HashMap<String, ScopedHistory>,
    pending: HashSet<String>,
    request_all: bool,
    removed_during_search: Vec<Zeroizing<String>>,
    removed_scope_prefixes: HashSet<String>,
}

#[derive(Default)]
struct WorkerState {
    wake: Option<mpsc::SyncSender<()>>,
    handle: Option<JoinHandle<()>>,
}

struct StoreState {
    path: PathBuf,
    registry: Mutex<HistoryRegistry>,
    dirty: Mutex<HashSet<String>>,
    #[cfg(test)]
    restore_row_hook: Mutex<Option<Box<dyn FnOnce(&StoreState, &str) + Send>>>,
    clear_all: AtomicBool,
    loaded: AtomicBool,
    enabled: AtomicBool,
    retention_days: Mutex<u32>,
    stopping: AtomicBool,
    failed: AtomicBool,
    worker: Mutex<WorkerState>,
    updates: async_channel::Sender<()>,
}

impl StoreState {
    fn has_worker(&self) -> bool {
        self.worker.lock().wake.is_some()
    }

    fn try_wake_existing(&self) {
        if let Some(wake) = self.worker.lock().wake.as_ref() {
            let _ = wake.try_send(());
        }
    }

    fn wake_worker(self: &Arc<Self>, spawn_if_needed: bool) {
        let mut worker = self.worker.lock();
        if let Some(wake) = worker.wake.as_ref() {
            let _ = wake.try_send(());
            return;
        }
        if !spawn_if_needed || self.stopping.load(Ordering::Relaxed) {
            return;
        }
        let (wake, rx) = mpsc::sync_channel(1);
        let worker_state = Arc::clone(self);
        let path = self.path.clone();
        match std::thread::Builder::new()
            .name("oxideterm-command-history".into())
            .spawn(move || run_worker(path, worker_state, rx))
        {
            Ok(handle) => {
                let _ = wake.try_send(());
                worker.wake = Some(wake);
                worker.handle = Some(handle);
            }
            Err(_) => {
                self.failed.store(true, Ordering::Relaxed);
                let _ = self.updates.try_send(());
            }
        }
    }
}

/// The workspace owns the worker. History handles retain only weak persistence bindings.
pub struct TerminalHistoryStore {
    state: Arc<StoreState>,
}

impl TerminalHistoryStore {
    pub fn new(path: PathBuf) -> std::io::Result<(Self, async_channel::Receiver<()>)> {
        let (updates, update_rx) = async_channel::bounded(1);
        // Defer spawning the SQLite worker thread until persistence is enabled or
        // an existing history database needs to be restored or mutated.
        let state = Arc::new(StoreState {
            path,
            registry: Mutex::new(HistoryRegistry::default()),
            dirty: Mutex::new(HashSet::new()),
            #[cfg(test)]
            restore_row_hook: Mutex::new(None),
            clear_all: AtomicBool::new(false),
            loaded: AtomicBool::new(false),
            enabled: AtomicBool::new(false),
            retention_days: Mutex::new(90),
            stopping: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            worker: Mutex::new(WorkerState::default()),
            updates,
        });
        Ok((Self { state }, update_rx))
    }

    pub fn configure(&self, enabled: bool, retention_days: u32) {
        self.state.enabled.store(enabled, Ordering::Relaxed);
        *self.state.retention_days.lock() = retention_days;
        let needs_worker = enabled || self.state.path.is_file();
        self.state.wake_worker(needs_worker);
    }

    pub fn history(&self, scope: String, label: String) -> SharedTerminalCommandHistory {
        scoped_history(&self.state, scope, label)
    }

    pub fn histories(&self) -> Vec<(String, String, SharedTerminalCommandHistory)> {
        let mut registry = self.state.registry.lock();
        if !self.state.loaded.load(Ordering::Relaxed) && !registry.request_all {
            registry.request_all = true;
            self.state.try_wake_existing();
        }
        let mut histories = registry
            .histories
            .iter()
            .map(|(scope, entry)| (scope.clone(), entry.label.clone(), entry.history.clone()))
            .collect::<Vec<_>>();
        drop(registry);
        histories.sort_by(|left, right| left.0.cmp(&right.0));
        histories
    }

    pub fn remove_from_all(&self, command: &str) {
        let mut registry = self.state.registry.lock();
        // Cross-scope search may still be reading other hosts when a duplicate is removed.
        if registry.request_all && self.state.has_worker() {
            registry
                .removed_during_search
                .push(Zeroizing::new(command.to_owned()));
        }
        for entry in registry.histories.values() {
            entry.history.remove(command);
        }
    }

    pub fn clear(&self) {
        {
            let mut registry = self.state.registry.lock();
            for entry in registry.histories.values() {
                clear_scope_history(&entry.history);
            }
            registry.removed_during_search.clear();
            self.state.clear_all.store(true, Ordering::Relaxed);
        }
        let needs_worker = self.state.path.is_file();
        if needs_worker || self.state.has_worker() {
            self.state.wake_worker(needs_worker);
        }
    }

    /// Retires every history scope beginning with `prefix`.
    ///
    /// Prefix matching is literal, and callers must end the prefix at an identity
    /// field boundary. An empty prefix is ignored; use `clear` to remove all history.
    pub fn remove_scopes_with_prefix(&self, prefix: &str) {
        retire_scopes_with_prefix(&self.state, prefix);
        if !prefix.is_empty() {
            let needs_worker = self.state.path.is_file();
            if needs_worker || self.state.has_worker() {
                self.state.wake_worker(needs_worker);
            }
        }
    }

    pub fn failed(&self) -> bool {
        self.state.failed.load(Ordering::Relaxed)
    }
}

impl Drop for TerminalHistoryStore {
    fn drop(&mut self) {
        self.state.stopping.store(true, Ordering::Relaxed);
        let handle = {
            let mut worker = self.state.worker.lock();
            if let Some(wake) = worker.wake.as_ref() {
                let _ = wake.try_send(());
            }
            worker.handle.take()
        };
        if let Some(handle) = handle {
            let _ = handle.join();
        }
    }
}

fn scoped_history(
    store: &Arc<StoreState>,
    scope: String,
    label: String,
) -> SharedTerminalCommandHistory {
    let mut registry = store.registry.lock();
    if !store.loaded.load(Ordering::Relaxed) && !registry.histories.contains_key(&scope) {
        registry.pending.insert(scope.clone());
        store.try_wake_existing();
    }
    scoped_history_locked(&mut registry, store, scope, label)
}

fn scoped_history_locked(
    registry: &mut HistoryRegistry,
    store: &Arc<StoreState>,
    scope: String,
    label: String,
) -> SharedTerminalCommandHistory {
    let entry = registry.histories.entry(scope.clone()).or_insert_with(|| {
        let history = SharedTerminalCommandHistory::default();
        {
            let mut state = history.state.lock();
            state.persistence = Some(HistoryBinding {
                scope,
                store: Arc::downgrade(store),
            });
            state.restored = store.loaded.load(Ordering::Relaxed);
        }
        ScopedHistory {
            label: label.clone(),
            history,
        }
    });
    if !label.is_empty() {
        entry.label = label;
    }
    entry.history.clone()
}

fn open_database(path: &Path) -> rusqlite::Result<Connection> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|_| rusqlite::Error::InvalidPath(path.to_owned()))?;
    }
    // SQLite also uses this mode for its journal files. Existing files are restricted as well.
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)
            .and_then(|file| file.set_permissions(std::fs::Permissions::from_mode(0o600)))
            .map_err(|_| rusqlite::Error::InvalidPath(path.to_owned()))?;
    }
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_secs(1))?;
    db.pragma_update(None, "journal_mode", "WAL")?;
    db.pragma_update(None, "secure_delete", true)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS commands(
        scope TEXT NOT NULL, id TEXT NOT NULL, label TEXT NOT NULL, command TEXT NOT NULL,
        started_at INTEGER NOT NULL, finished_at INTEGER NOT NULL, PRIMARY KEY(scope, id));
        CREATE INDEX IF NOT EXISTS commands_recency ON commands(finished_at DESC);",
    )?;
    Ok(db)
}

fn prune(db: &Connection, retention_days: u32) -> rusqlite::Result<Vec<(String, String)>> {
    let cutoff = now_millis().saturating_sub(u64::from(retention_days) * 86_400_000);
    db.prepare(
        "DELETE FROM commands WHERE (?1 != 0 AND finished_at < ?2) OR rowid IN (
        SELECT rowid FROM commands ORDER BY finished_at DESC, id DESC LIMIT -1 OFFSET ?3)
        RETURNING scope, id",
    )?
    .query_map(params![retention_days, cutoff, MAX_SAVED_RECORDS], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })?
    .collect()
}

fn forget_pruned(store: &StoreState, removed: Vec<(String, String)>) {
    let mut by_scope: HashMap<String, HashSet<String>> = HashMap::new();
    for (scope, id) in removed {
        by_scope.entry(scope).or_default().insert(id);
    }
    for (scope, ids) in by_scope {
        let history = store
            .registry
            .lock()
            .histories
            .get(&scope)
            .map(|entry| entry.history.clone());
        if let Some(history) = history {
            let mut state = history.state.lock();
            state.records.retain_mut(|record| {
                if ids.contains(&record.command_id) {
                    record.command.zeroize();
                    false
                } else {
                    true
                }
            });
            state.persistent_ids.retain(|id| !ids.contains(id));
            state.invalidate();
        }
    }
}

fn clear_scope_history(history: &SharedTerminalCommandHistory) {
    let mut state = history.state.lock();
    for record in &mut state.records {
        record.command.zeroize();
    }
    state.records.clear();
    state.pending_tail = None;
    state.evicted.clear();
    state.invalidate();
    state.persistent_ids.clear();
    for mut command in state.removed_before_restore.drain() {
        command.zeroize();
    }
    state.restore_cleared = true;
}

fn retire_scopes_with_prefix(store: &StoreState, prefix: &str) {
    if prefix.is_empty() {
        return;
    }
    let histories = {
        let mut registry = store.registry.lock();
        if store.enabled.load(Ordering::Relaxed) || store.path.is_file() || store.has_worker() {
            registry.removed_scope_prefixes.insert(prefix.to_string());
        }
        let mut histories = Vec::new();
        registry.pending.retain(|scope| !scope.starts_with(prefix));
        registry.histories.retain(|scope, entry| {
            if scope.starts_with(prefix) {
                histories.push(entry.history.clone());
                false
            } else {
                true
            }
        });
        histories
    };
    for history in histories {
        clear_scope_history(&history);
    }
    store
        .dirty
        .lock()
        .retain(|scope| !scope.starts_with(prefix));
    store.try_wake_existing();
}

fn restore(db: &Connection, store: &Arc<StoreState>) -> rusqlite::Result<()> {
    let (all, pending) = {
        let registry = store.registry.lock();
        (
            registry.request_all,
            registry.pending.iter().cloned().collect::<Vec<_>>(),
        )
    };
    if all {
        restore_scope(db, store, None)?;
    } else {
        for scope in &pending {
            restore_scope(db, store, Some(scope))?;
        }
    }
    Ok(())
}

fn restore_scope(
    db: &Connection,
    store: &Arc<StoreState>,
    requested: Option<&str>,
) -> rusqlite::Result<()> {
    // Use the (scope, id) index until cross-connection search is actually requested.
    let mut statement = db.prepare_cached(if requested.is_some() {
        "SELECT scope, id, label, command, started_at, finished_at
         FROM commands WHERE scope = ?1 ORDER BY finished_at, id"
    } else {
        "SELECT scope, id, label, command, started_at, finished_at
         FROM commands ORDER BY finished_at, id"
    })?;
    let rows = statement.query_map(rusqlite::params_from_iter(requested), |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(2)?,
            TerminalAutosuggestCommandRecord {
                command_id: row.get(1)?,
                command: row.get(3)?,
                started_at: row.get(4)?,
                finished_at: row.get(5)?,
            },
        ))
    })?;
    for row in rows {
        let (scope, label, mut record) = row?;
        #[cfg(test)]
        if let Some(hook) = store.restore_row_hook.lock().take() {
            hook(store, &scope);
        }
        let history = {
            let mut registry = store.registry.lock();
            if registry
                .removed_scope_prefixes
                .iter()
                .any(|prefix| scope.starts_with(prefix))
            {
                None
            } else {
                if registry
                    .removed_during_search
                    .iter()
                    .any(|command| command.as_str() == record.command)
                {
                    store.dirty.lock().insert(scope.clone());
                    record.command.zeroize();
                    scoped_history_locked(&mut registry, store, scope, label);
                    continue;
                }
                Some(match registry.histories.get(&scope) {
                    Some(entry) => entry.history.clone(),
                    None => scoped_history_locked(&mut registry, store, scope, label),
                })
            }
        };
        let Some(history) = history else {
            record.command.zeroize();
            continue;
        };
        let mut state = history.state.lock();
        if !state.restored
            && !store.clear_all.load(Ordering::Relaxed)
            && !state.restore_cleared
            && !state.removed_before_restore.contains(&record.command)
            && !state.persistent_ids.contains(&record.command_id)
        {
            state.persistent_ids.insert(record.command_id.clone());
            state.records.push_back(record);
            state.invalidate();
        } else {
            record.command.zeroize();
        }
    }
    let mut registry = store.registry.lock();
    let finish = |entry: &ScopedHistory| {
        let history = &entry.history;
        let mut state = history.state.lock();
        if state.restored {
            return;
        }
        state
            .records
            .make_contiguous()
            .sort_by_key(|record| record.finished_at);
        state.trim();
        state.invalidate();
        state.restored = true;
        for mut command in state.removed_before_restore.drain() {
            command.zeroize();
        }
    };
    if let Some(scope) = requested {
        registry.pending.remove(scope);
        if let Some(entry) = registry.histories.get(scope) {
            finish(entry);
        }
    } else {
        registry.histories.values().for_each(finish);
        registry.pending.clear();
        registry.removed_during_search.clear();
        registry.request_all = false;
        store.loaded.store(true, Ordering::Relaxed);
    }
    Ok(())
}

fn save_dirty(db: &mut Connection, store: &StoreState) -> rusqlite::Result<bool> {
    let scopes = std::mem::take(&mut *store.dirty.lock());
    let removed_scope_prefixes = {
        let mut registry = store.registry.lock();
        std::mem::take(&mut registry.removed_scope_prefixes)
    };
    if scopes.is_empty() && removed_scope_prefixes.is_empty() {
        return Ok(false);
    }
    let mut attempted = Vec::new();
    let result = (|| {
        let tx = db.transaction()?;
        for prefix in &removed_scope_prefixes {
            // Match literal prefixes, including scopes not loaded into memory yet.
            tx.execute(
                "DELETE FROM commands WHERE substr(scope, 1, length(?1)) = ?1",
                [prefix],
            )?;
        }
        for scope in &scopes {
            let (label, history) = {
                let registry = store.registry.lock();
                let Some(entry) = registry.histories.get(scope) else {
                    continue;
                };
                (entry.label.clone(), entry.history.clone())
            };
            let (records, incremental, evicted) = {
                let mut state = history.state.lock();
                if !state.restored {
                    // A pane opened after the worker took its restore snapshot. Never
                    // reconcile an incomplete set of IDs against persisted commands.
                    store.dirty.lock().insert(scope.clone());
                    store.try_wake_existing();
                    continue;
                }
                let tail = state.pending_tail.replace(0);
                let evicted = std::mem::take(&mut state.evicted);
                let start = state
                    .records
                    .len()
                    .saturating_sub(tail.unwrap_or(usize::MAX));
                let records = state
                    .records
                    .range(start..)
                    .filter(|record| state.persistent_ids.contains(&record.command_id))
                    .map(|record| {
                        (
                            record.command_id.clone(),
                            Zeroizing::new(record.command.clone()),
                            record.started_at,
                            record.finished_at,
                        )
                    })
                    .collect::<Vec<_>>();
                (records, tail.is_some(), evicted)
            };
            attempted.push(history);
            if incremental {
                for id in evicted {
                    tx.execute(
                        "DELETE FROM commands WHERE scope = ?1 AND id = ?2",
                        params![scope, id],
                    )?;
                }
                let mut insert =
                    tx.prepare_cached("INSERT INTO commands VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
                for (id, command, started_at, finished_at) in &records {
                    insert.execute(params![
                        scope,
                        id,
                        label,
                        command.as_str(),
                        started_at,
                        finished_at
                    ])?;
                }
                continue;
            }
            // Compare IDs in the worker so unchanged history is not rewritten for each command.
            let existing = tx
                .prepare("SELECT id FROM commands WHERE scope = ?1")?
                .query_map([scope], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<HashSet<_>>>()?;
            let retained = records
                .iter()
                .map(|record| record.0.as_str())
                .collect::<HashSet<_>>();
            for id in existing.iter().filter(|id| !retained.contains(id.as_str())) {
                tx.execute(
                    "DELETE FROM commands WHERE scope = ?1 AND id = ?2",
                    params![scope, id],
                )?;
            }
            for (id, command, started_at, finished_at) in &records {
                if !existing.contains(id) {
                    tx.execute(
                        "INSERT INTO commands VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        params![scope, id, label, command.as_str(), started_at, finished_at],
                    )?;
                }
            }
        }
        let removed = prune(&tx, *store.retention_days.lock())?;
        tx.commit()?;
        forget_pruned(store, removed);
        Ok(true)
    })();
    if result.is_err() {
        // Failed transactions must reconcile even if new commands arrived during the write.
        for history in attempted {
            history.state.lock().pending_tail = None;
        }
        store.dirty.lock().extend(scopes);
        store
            .registry
            .lock()
            .removed_scope_prefixes
            .extend(removed_scope_prefixes);
    }
    result
}

fn run_worker(path: PathBuf, store: Arc<StoreState>, wake: mpsc::Receiver<()>) {
    let mut database = None;
    while wake.recv().is_ok() {
        // A single wake token coalesces changes without queuing copies of command text.
        if !store.stopping.load(Ordering::Relaxed) {
            let _ = wake.recv_timeout(Duration::from_millis(50));
        }
        let should_open = store.enabled.load(Ordering::Relaxed)
            || path.is_file()
            || !store.dirty.lock().is_empty()
            || !store.registry.lock().removed_scope_prefixes.is_empty()
            || store.clear_all.load(Ordering::Relaxed);
        if database.is_none() && !should_open {
            if store.stopping.load(Ordering::Relaxed) {
                break;
            }
            continue;
        }
        let result = (|| -> rusqlite::Result<()> {
            if database.is_none() && should_open {
                let db = open_database(&path)?;
                let removed = prune(&db, *store.retention_days.lock())?;
                forget_pruned(&store, removed);
                database = Some(db);
            }
            if let Some(db) = database.as_mut() {
                if store.clear_all.swap(false, Ordering::Relaxed) {
                    if let Err(error) = db.execute("DELETE FROM commands", []) {
                        store.clear_all.store(true, Ordering::Relaxed);
                        return Err(error);
                    }
                }
                restore(db, &store)?;
                if !save_dirty(db, &store)? {
                    let removed = prune(db, *store.retention_days.lock())?;
                    forget_pruned(&store, removed);
                }
            }
            Ok(())
        })();
        // Database errors can contain SQL values; only an operation status crosses into the UI.
        store.failed.store(result.is_err(), Ordering::Relaxed);
        let _ = store.updates.try_send(());
        if store.stopping.load(Ordering::Relaxed) {
            // A final mutation may arrive while the current transaction is in flight.
            let clean = store.dirty.lock().is_empty();
            if result.is_err()
                || (clean
                    && store.registry.lock().removed_scope_prefixes.is_empty()
                    && !store.clear_all.load(Ordering::Relaxed))
            {
                break;
            }
            store.try_wake_existing();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detached_store() -> TerminalHistoryStore {
        let (updates, _) = async_channel::bounded(1);
        TerminalHistoryStore {
            state: Arc::new(StoreState {
                path: PathBuf::new(),
                registry: Mutex::new(HistoryRegistry::default()),
                dirty: Mutex::new(HashSet::new()),
                restore_row_hook: Mutex::new(None),
                clear_all: AtomicBool::new(false),
                loaded: AtomicBool::new(false),
                enabled: AtomicBool::new(true),
                retention_days: Mutex::new(90),
                stopping: AtomicBool::new(false),
                failed: AtomicBool::new(false),
                worker: Mutex::new(WorkerState::default()),
                updates,
            }),
        }
    }

    async fn updated(rx: &async_channel::Receiver<()>) {
        tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();
    }

    #[test]
    fn restore_does_not_resurrect_scopes_retired_while_rows_are_loading() {
        let directory = tempfile::tempdir().unwrap();
        let mut db = open_database(&directory.path().join("history.sqlite")).unwrap();
        let timestamp = now_millis();
        for scope in ["retired/old", "retired/new", "retired-other"] {
            db.execute(
                "INSERT INTO commands VALUES (?, ?, ?, ?, ?, ?)",
                params![
                    scope,
                    "command-id",
                    "Endpoint",
                    "saved command",
                    timestamp,
                    timestamp
                ],
            )
            .unwrap();
        }
        let store = Arc::new(detached_store());
        *store.state.restore_row_hook.lock() = Some(Box::new(|store, _| {
            retire_scopes_with_prefix(store, "retired/");
        }));

        store.histories();
        restore(&db, &store.state).unwrap();
        save_dirty(&mut db, &store.state).unwrap();

        assert_eq!(
            store
                .histories()
                .into_iter()
                .flat_map(|(scope, _, history)| {
                    history
                        .records()
                        .into_iter()
                        .map(move |record| (scope.clone(), record.command))
                })
                .collect::<Vec<_>>(),
            [("retired-other".into(), "saved command".into())]
        );
        assert_eq!(
            db.prepare("SELECT scope, command FROM commands ORDER BY scope")
                .unwrap()
                .query_map([], |row| Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?
                )))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap(),
            [("retired-other".into(), "saved command".into())]
        );
    }

    #[tokio::test]
    async fn history_survives_restart_verbatim_and_removal_persists() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("history.sqlite");
        let (store, updates) = TerminalHistoryStore::new(path.clone()).unwrap();
        let first = store.history("saved-a".into(), "Production".into());
        first.record("before enabling");
        store.configure(false, 90);
        assert!(!path.exists());
        assert!(!store.state.has_worker());
        store.configure(true, 90);
        assert!(store.state.has_worker());
        updated(&updates).await;
        let command = "curl  -H 'Authorization: Bearer test-secret' 'https://example.com/a b'";
        first.record(command);
        first.set_paused(true);
        first.record("paused command");
        first.set_paused(false);
        let second = store.history("saved-b".into(), "Staging".into());
        second.record("printf 'two  spaces'\nprintf next");
        drop(store);

        let db = Connection::open(&path).unwrap();
        let rows = db
            .prepare("SELECT scope, command FROM commands ORDER BY scope")
            .unwrap()
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(
            rows,
            vec![
                ("saved-a".into(), command.into()),
                ("saved-b".into(), "printf 'two  spaces'\nprintf next".into())
            ]
        );
        drop(db);

        let (store, updates) = TerminalHistoryStore::new(path.clone()).unwrap();
        let first = store.history("saved-a".into(), "Renamed".into());
        store.configure(false, 90);
        updated(&updates).await;
        assert_eq!(
            first
                .records()
                .iter()
                .map(|record| record.command.as_str())
                .collect::<Vec<_>>(),
            [command]
        );
        assert!(
            !store
                .state
                .registry
                .lock()
                .histories
                .contains_key("saved-b")
        );
        first.record("memory only while disabled");
        assert!(first.remove(command));
        drop(store);

        let (store, updates) = TerminalHistoryStore::new(path).unwrap();
        store.histories();
        store.configure(true, 90);
        updated(&updates).await;
        assert_eq!(
            store.history("saved-a".into(), "Renamed".into()).records(),
            vec![]
        );
        assert_eq!(
            store
                .history("saved-b".into(), "Staging".into())
                .records()
                .iter()
                .map(|record| record.command.as_str())
                .collect::<Vec<_>>(),
            ["printf 'two  spaces'\nprintf next"]
        );
    }

    #[tokio::test]
    async fn clear_while_disabled_removes_history_not_yet_loaded() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("history.sqlite");
        let (store, updates) = TerminalHistoryStore::new(path.clone()).unwrap();
        store.configure(true, 90);
        updated(&updates).await;
        store
            .history("saved-a".into(), "Host".into())
            .record("old command");
        drop(store);
        let (store, _) = TerminalHistoryStore::new(path.clone()).unwrap();
        store.clear();
        drop(store);
        let (store, updates) = TerminalHistoryStore::new(path).unwrap();
        store.histories();
        store.configure(true, 90);
        updated(&updates).await;
        assert_eq!(
            store
                .histories()
                .into_iter()
                .flat_map(|(_, _, history)| history.records())
                .collect::<Vec<_>>(),
            vec![]
        );
    }

    #[tokio::test]
    async fn scope_removal_scrubs_memory_and_persists_without_affecting_other_scopes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("history.sqlite");
        let (store, updates) = TerminalHistoryStore::new(path.clone()).unwrap();
        store.configure(true, 90);
        updated(&updates).await;
        let replaced = store.history("saved_%/old".into(), "Old endpoint".into());
        replaced.record("replaced command");
        let current = store.history("saved_%/new".into(), "Current endpoint".into());
        current.record("current command");
        let retained = store.history("saved-xx/old".into(), "Retained endpoint".into());
        retained.record("retained command");
        updated(&updates).await;

        store.remove_scopes_with_prefix("saved_%/");

        assert!(replaced.records().is_empty());
        assert!(current.records().is_empty());
        drop(store);

        let (store, updates) = TerminalHistoryStore::new(path).unwrap();
        store.histories();
        store.configure(true, 90);
        updated(&updates).await;
        assert_eq!(
            store
                .histories()
                .into_iter()
                .flat_map(|(scope, _, history)| {
                    history
                        .records()
                        .into_iter()
                        .map(move |record| (scope.clone(), record.command))
                })
                .collect::<Vec<_>>(),
            [("saved-xx/old".into(), "retained command".into())]
        );
    }

    #[tokio::test]
    async fn empty_prefix_preserves_memory_and_persisted_history() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("history.sqlite");
        let (store, updates) = TerminalHistoryStore::new(path.clone()).unwrap();
        store.configure(true, 90);
        let first = store.history("saved-a".into(), "First host".into());
        first.record("first command");
        let second = store.history("saved-b".into(), "Second host".into());
        second.record("second command");
        updated(&updates).await;

        store.remove_scopes_with_prefix("");

        let in_memory_commands = |history: &SharedTerminalCommandHistory| {
            history
                .records()
                .into_iter()
                .map(|record| record.command)
                .collect::<Vec<_>>()
        };
        assert_eq!(in_memory_commands(&first), ["first command"]);
        assert_eq!(in_memory_commands(&second), ["second command"]);
        drop(store);

        let (store, updates) = TerminalHistoryStore::new(path).unwrap();
        store.histories();
        store.configure(true, 90);
        updated(&updates).await;
        assert_eq!(
            in_memory_commands(&store.history("saved-a".into(), "First host".into())),
            ["first command"]
        );
        assert_eq!(
            in_memory_commands(&store.history("saved-b".into(), "Second host".into())),
            ["second command"]
        );
    }

    #[tokio::test]
    async fn retention_prunes_saved_commands_and_database_errors_are_observable() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("history.sqlite");
        let db = open_database(&path).unwrap();
        db.execute(
            "INSERT INTO commands VALUES ('host', 'old', 'Host', 'expired command', 1, 1)",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO commands VALUES ('host', 'new', 'Host', 'recent command', ?1, ?1)",
            [now_millis()],
        )
        .unwrap();
        drop(db);
        let (store, updates) = TerminalHistoryStore::new(path).unwrap();
        store.histories();
        store.configure(true, 30);
        updated(&updates).await;
        assert_eq!(
            store
                .history("host".into(), "Host".into())
                .records()
                .iter()
                .map(|record| record.command.as_str())
                .collect::<Vec<_>>(),
            ["recent command"]
        );
        drop(store);

        let invalid_path = directory.path().join("not-a-database");
        std::fs::write(&invalid_path, b"invalid SQLite content").unwrap();
        let (store, updates) = TerminalHistoryStore::new(invalid_path).unwrap();
        let history = store.history("host".into(), "Host".into());
        store.configure(true, 90);
        updated(&updates).await;
        assert!(store.failed());
        history.record("available in memory");
        assert_eq!(
            history
                .records()
                .iter()
                .map(|record| record.command.as_str())
                .collect::<Vec<_>>(),
            ["available in memory"]
        );
    }
}
