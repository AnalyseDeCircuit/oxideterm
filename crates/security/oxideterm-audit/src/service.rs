mod health;
mod management;
use health::{HealthState, flush_gap};
mod reader;
mod recording;
use management::ManagementOperation;
use reader::{AuditReader, ReadRequest};
pub use recording::RecordingSink;
use recording::{RecordingRequest, RecordingRuntime, RecordingWorker};

use crate::AuditKeyProvider;
use crate::{
    AuditError, AuditPage, AuditQuery, AuditRecord, AuditSessionPage, AuditSessionQuery,
    AuditStore, PlatformAuditKeyProvider,
};
use async_channel::{Receiver, Sender, TrySendError};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

// A bounded backlog absorbs short file-operation bursts; recordings use an independent queue.
const QUEUE_CAPACITY: usize = 1024;
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub struct AuditHealth {
    pub ready: bool,
    pub revision: u64,
    pub category_revision: [u64; crate::AuditCategory::ALL.len()],
    pub maintenance_revision: u64,
    pub session_revision: u64,
    pub recording_revision: u64,
    pub error: Option<AuditError>,
    pub unrecorded: u64,
    pub expired: u64,
}

use crate::model::PendingRecord;

enum Request {
    RecordingSinkOpened,
    Record(PendingRecord),
    Query(Arc<AuditQuery>, Sender<Result<AuditPage, AuditError>>),
    Sessions(
        AuditSessionQuery,
        Sender<Result<AuditSessionPage, AuditError>>,
    ),
    Policy(Sender<Result<crate::AuditPolicy, AuditError>>),
    SetPolicy(
        crate::AuditPolicy,
        ManagementOperation,
        Sender<Result<(), AuditError>>,
    ),
    Clear(i64, ManagementOperation, Sender<Result<usize, AuditError>>),
    Export(
        AuditQuery,
        PathBuf,
        crate::AuditExportFormat,
        bool,
        ManagementOperation,
        Sender<Result<u64, AuditError>>,
    ),
    ExportCompleted(
        ManagementOperation,
        Result<u64, AuditError>,
        Sender<Result<u64, AuditError>>,
    ),
    RecordingList(
        Option<String>,
        Option<(i64, String)>,
        usize,
        Sender<Result<crate::RecordingListPage, AuditError>>,
    ),
    RecordingPage(
        String,
        Option<i64>,
        Option<i64>,
        usize,
        Sender<Result<crate::RecordingPage, AuditError>>,
    ),
}

#[derive(Clone)]
pub struct AuditClient {
    source: crate::AuditSource,
    instance_id: String,
    sender: Sender<Box<Request>>,
    health: Arc<Mutex<HealthState>>,
    recording: Arc<RecordingRuntime>,
}

impl AuditClient {
    pub fn with_source(&self, source: crate::AuditSource) -> Self {
        Self {
            source,
            ..self.clone()
        }
    }

    pub fn instance_id(&self) -> &str {
        &self.instance_id
    }

    pub fn record(&self, record: AuditRecord) -> Result<(), AuditError> {
        self.enqueue(PendingRecord {
            record: Arc::new(record),
            suppressed: None,
            start: false,
        })
    }

    pub(crate) fn record_start(
        &self,
        record: Arc<AuditRecord>,
    ) -> (Arc<AtomicBool>, Result<(), AuditError>) {
        let suppressed = Arc::new(AtomicBool::new(false));
        let result = self.enqueue(PendingRecord {
            record,
            suppressed: Some(suppressed.clone()),
            start: true,
        });
        if result.is_err() {
            // Without the FIFO start, the writer cannot establish whether capture
            // was enabled. A later policy change must not expose this operation.
            suppressed.store(true, Ordering::Release);
        }
        (suppressed, result)
    }

    pub(crate) fn record_result(
        &self,
        record: Arc<AuditRecord>,
        suppressed: Arc<AtomicBool>,
    ) -> Result<(), AuditError> {
        if suppressed.load(Ordering::Acquire) {
            return Ok(());
        }
        self.enqueue(PendingRecord {
            record,
            suppressed: Some(suppressed),
            start: false,
        })
    }

    fn enqueue(&self, record: PendingRecord) -> Result<(), AuditError> {
        if record.record.queued_bytes() > crate::store::MAX_RECORD_BYTES {
            self.health
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .missed(AuditError::TooLarge, 1);
            return Err(AuditError::TooLarge);
        }
        self.sender
            .try_send(Box::new(Request::Record(record)))
            .map_err(|error| {
                let error = match error {
                    TrySendError::Full(_) => AuditError::QueueFull,
                    TrySendError::Closed(_) => AuditError::Closed,
                };
                let mut health = self.health.lock().unwrap_or_else(|e| e.into_inner());
                health.missed(error, 1);
                error
            })
    }

    pub fn health(&self) -> AuditHealth {
        self.health.lock().unwrap_or_else(|e| e.into_inner()).status
    }

    pub fn health_changes(&self, revisions: bool) -> async_channel::Receiver<()> {
        self.health
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .subscribe(revisions)
    }

    pub async fn list_recordings(
        &self,
        before: Option<(i64, String)>,
        limit: usize,
    ) -> Result<crate::RecordingListPage, AuditError> {
        let (tx, rx) = async_channel::bounded(1);
        self.sender
            .send(Box::new(Request::RecordingList(None, before, limit, tx)))
            .await
            .map_err(|_| AuditError::Closed)?;
        rx.recv().await.map_err(|_| AuditError::Closed)?
    }

    pub async fn list_recordings_for_session(
        &self,
        session_id: String,
        before: Option<(i64, String)>,
        limit: usize,
    ) -> Result<crate::RecordingListPage, AuditError> {
        let (tx, rx) = async_channel::bounded(1);
        self.sender
            .send(Box::new(Request::RecordingList(
                Some(session_id),
                before,
                limit,
                tx,
            )))
            .await
            .map_err(|_| AuditError::Closed)?;
        rx.recv().await.map_err(|_| AuditError::Closed)?
    }

    pub async fn read_recording_page(
        &self,
        id: String,
        after_sequence: Option<i64>,
        after_ms: Option<i64>,
        limit: usize,
    ) -> Result<crate::RecordingPage, AuditError> {
        let (tx, rx) = async_channel::bounded(1);
        self.sender
            .send(Box::new(Request::RecordingPage(
                id,
                after_sequence,
                after_ms,
                limit,
                tx,
            )))
            .await
            .map_err(|_| AuditError::Closed)?;
        rx.recv().await.map_err(|_| AuditError::Closed)?
    }

    pub async fn query(&self, query: AuditQuery) -> Result<AuditPage, AuditError> {
        self.query_shared(Arc::new(query)).await
    }

    pub async fn query_shared(&self, query: Arc<AuditQuery>) -> Result<AuditPage, AuditError> {
        let (sender, receiver) = async_channel::bounded(1);
        self.sender
            .send(Box::new(Request::Query(query, sender)))
            .await
            .map_err(|_| AuditError::Closed)?;
        receiver.recv().await.map_err(|_| AuditError::Closed)?
    }
    pub async fn list_sessions(
        &self,
        query: AuditSessionQuery,
    ) -> Result<AuditSessionPage, AuditError> {
        let (sender, receiver) = async_channel::bounded(1);
        self.sender
            .send(Box::new(Request::Sessions(query, sender)))
            .await
            .map_err(|_| AuditError::Closed)?;
        receiver.recv().await.map_err(|_| AuditError::Closed)?
    }
    pub async fn policy(&self) -> Result<crate::AuditPolicy, AuditError> {
        let (tx, rx) = async_channel::bounded(1);
        self.sender
            .send(Box::new(Request::Policy(tx)))
            .await
            .map_err(|_| AuditError::Closed)?;
        rx.recv().await.map_err(|_| AuditError::Closed)?
    }

    pub async fn set_policy(&self, policy: crate::AuditPolicy) -> Result<(), AuditError> {
        let (tx, rx) = async_channel::bounded(1);
        self.sender
            .send(Box::new(Request::SetPolicy(
                policy,
                ManagementOperation::new(self, "audit_policy", None, None),
                tx,
            )))
            .await
            .map_err(|_| AuditError::Closed)?;
        rx.recv().await.map_err(|_| AuditError::Closed)?
    }

    pub async fn clear_before(&self, before: i64) -> Result<usize, AuditError> {
        let (tx, rx) = async_channel::bounded(1);
        self.sender
            .send(Box::new(Request::Clear(
                before,
                ManagementOperation::new(
                    self,
                    "audit_clear",
                    None,
                    Some(&format!("before_ms={before}")),
                ),
                tx,
            )))
            .await
            .map_err(|_| AuditError::Closed)?;
        rx.recv().await.map_err(|_| AuditError::Closed)?
    }

    pub async fn export(
        &self,
        query: AuditQuery,
        path: PathBuf,
        format: crate::AuditExportFormat,
        details: bool,
    ) -> Result<u64, AuditError> {
        let (tx, rx) = async_channel::bounded(1);
        let operation = ManagementOperation::new(
            self,
            "audit_export",
            Some(&path.to_string_lossy()),
            Some(&management::export_scope(&query, format, details)),
        );
        self.sender
            .send(Box::new(Request::Export(
                query, path, format, details, operation, tx,
            )))
            .await
            .map_err(|_| AuditError::Closed)?;
        rx.recv().await.map_err(|_| AuditError::Closed)?
    }
}

pub struct AuditService {
    client: AuditClient,
    stop_at: Arc<Mutex<Option<Instant>>>,
    done: std::sync::mpsc::Receiver<()>,
    worker: Option<JoinHandle<()>>,
}

impl AuditService {
    pub fn start(path: PathBuf) -> Result<Self, AuditError> {
        Self::with_key_provider(path, PlatformAuditKeyProvider)
    }

    pub fn with_key_provider(
        path: PathBuf,
        keys: impl AuditKeyProvider + Send + 'static,
    ) -> Result<Self, AuditError> {
        Self::with_recording_files(path, keys, Arc::new(crate::store::DurableRecordingFiles))
    }

    /// Supplies the encrypted-file writer while retaining SQLite publication,
    /// policy boundaries and worker ownership inside the audit service.
    pub fn with_recording_files(
        path: PathBuf,
        keys: impl AuditKeyProvider + Send + 'static,
        files: Arc<dyn crate::store::RecordingFiles>,
    ) -> Result<Self, AuditError> {
        let (sender, receiver) = async_channel::bounded(QUEUE_CAPACITY);
        let health = Arc::new(Mutex::new(HealthState::default()));
        let (recording, recording_receiver) = RecordingRuntime::new();
        let recording = Arc::new(recording);
        let client = AuditClient {
            source: crate::AuditSource::Application,
            instance_id: uuid::Uuid::new_v4().to_string(),
            sender,
            health: health.clone(),
            recording: recording.clone(),
        };
        let stop_at = Arc::new(Mutex::new(None));
        let stopping = stop_at.clone();
        let (done_tx, done) = std::sync::mpsc::channel();
        let instance_id = client.instance_id.clone();
        let context = crate::AuditContext::new(client.clone(), crate::AuditSource::System);
        let writer_recording = recording;
        let worker = std::thread::Builder::new()
            .name("audit-writer".into())
            .spawn(move || {
                run(
                    path,
                    receiver,
                    health,
                    stopping,
                    keys,
                    instance_id,
                    context,
                    writer_recording,
                    recording_receiver,
                    files,
                );
                let _ = done_tx.send(());
            })
            .map_err(|_| AuditError::Storage)?;
        Ok(Self {
            client,
            stop_at,
            done,
            worker: Some(worker),
        })
    }

    pub fn client(&self) -> AuditClient {
        self.client.clone()
    }
}

impl Drop for AuditService {
    fn drop(&mut self) {
        // Closing the sender also wakes an idle writer; clones cannot extend its owner lifetime.
        *self.stop_at.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(Instant::now() + SHUTDOWN_GRACE);
        self.client.sender.close();
        self.client.recording.sender.close();
        self.client.recording.stop_ticker();
        self.client.recording.wake_waiters();
        if self
            .done
            .recv_timeout(SHUTDOWN_GRACE + Duration::from_millis(600))
            .is_ok()
        {
            if let Some(worker) = self.worker.take() {
                let _ = worker.join();
            }
        }
        // An OS credential prompt may outlive the grace period. The worker observes
        // the deadline immediately after that call and never retains an app/window owner.
    }
}

// Keep recovery and retention independent of whether this instance ever records.
fn prepare_recordings(
    store: &mut AuditStore,
    path: &std::path::Path,
    health: &Mutex<HealthState>,
    start: impl FnOnce(&AuditStore) -> Result<RecordingWorker, AuditError>,
) -> Option<RecordingWorker> {
    let result = store
        .recover_abandoned_recordings(path)
        .and_then(|_| store.recover_orphan_recording_files(path))
        .and_then(|_| store.prune_recordings(crate::model::now_ms()));
    let policy = store.policy();
    let release = store.release_idle_pages();
    {
        let mut status = health.lock().unwrap_or_else(|e| e.into_inner());
        match result {
            Ok(count) => status.change().expired += count as u64,
            Err(error) => status.change().error = Some(error),
        }
        if let Err(error) = release {
            status.change().error.get_or_insert(error);
        }
    }
    match policy.and_then(|policy| {
        if policy.enabled && policy.record_output {
            start(store).map(Some)
        } else {
            Ok(None)
        }
    }) {
        Ok(worker) => worker,
        Err(error) => {
            health
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .change()
                .error = Some(error);
            None
        }
    }
}

fn run(
    path: PathBuf,
    receiver: Receiver<Box<Request>>,
    health: Arc<Mutex<HealthState>>,
    stop_at: Arc<Mutex<Option<Instant>>>,
    keys: impl AuditKeyProvider,
    instance_id: String,
    context: crate::AuditContext,
    recording: Arc<RecordingRuntime>,
    recording_receiver: Receiver<RecordingRequest>,
    files: Arc<dyn crate::store::RecordingFiles>,
) {
    let mut store = AuditStore::open_owned(&path, &keys, &instance_id);
    if let Ok(store) = &mut store {
        store.recording_files = files.clone();
    }
    {
        let mut health = health.lock().unwrap_or_else(|e| e.into_inner());
        health.change().ready = store.is_ok();
        health.change().error = store.as_ref().err().copied();
    }
    if let Ok(store) = &mut store {
        let result = store.prune(crate::model::now_ms());
        let mut status = health.lock().unwrap_or_else(|e| e.into_inner());
        match result {
            Ok(count) => status.change().expired = count as u64,
            Err(error) => status.change().error = Some(error),
        }
    }
    let mut reader = None;
    // Exports own an independent read connection and cannot stall playback or the event list.
    let mut exporter = None;
    let mut last_recovery = None;
    let mut last_recording_recovery = None;
    let mut pending_receiver = Some(recording_receiver);
    let mut start_recorder = |store: &AuditStore| {
        let writer = store.recording_writer(&path)?;
        let receiver = pending_receiver.as_ref().ok_or(AuditError::Closed)?;
        let worker = RecordingWorker::start(
            recording.clone(),
            receiver.clone(),
            health.clone(),
            stop_at.clone(),
            writer,
        )?;
        pending_receiver = None;
        Ok(worker)
    };
    let mut recorder = store
        .as_mut()
        .ok()
        .and_then(|store| prepare_recordings(store, &path, &health, &mut start_recorder));
    let mut writes = 0u32;
    let mut retry_after = Instant::now() + Duration::from_secs(1);
    let mut retry_delay = Duration::from_secs(1);
    let mut next_request = None;
    let mut indexing = store.is_ok();
    loop {
        let request =
            if let Some(request) = next_request.take().or_else(|| receiver.try_recv().ok()) {
                request
            } else if indexing
                && !receiver.is_closed()
                && let Ok(store) = &mut store
            {
                match store.index_parent_batch() {
                    Ok(more) => indexing = more,
                    Err(error) => {
                        health
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .change()
                            .error = Some(error);
                        indexing = false;
                    }
                }
                continue;
            } else if let Ok(request) = receiver.recv_blocking() {
                request
            } else {
                break;
            };
        if stop_at
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            let mut lost = discard_at_shutdown(*request);
            while let Ok(pending) = receiver.try_recv() {
                lost += discard_at_shutdown(*pending);
            }
            let mut status = health.lock().unwrap_or_else(|e| e.into_inner());
            status.change().error = Some(AuditError::Closed);
            status.missed(AuditError::Closed, lost);
            break;
        }
        if store.is_err()
            && (matches!(&*request, Request::Query(..) | Request::Sessions(..))
                || Instant::now() >= retry_after)
        {
            store = AuditStore::open_owned(&path, &keys, &instance_id);
            indexing = store.is_ok();
            last_recovery = None;
            last_recording_recovery = None;
            if let Ok(store) = &mut store {
                store.recording_files = files.clone();
            }
            {
                let mut status = health.lock().unwrap_or_else(|e| e.into_inner());
                status.change().ready = store.is_ok();
                status.change().error = store.as_ref().err().copied();
            }
            retry_delay = (retry_delay * 2).min(Duration::from_secs(30));
            retry_after = Instant::now() + retry_delay;
            if let Ok(store) = &mut store {
                recorder = prepare_recordings(store, &path, &health, &mut start_recorder);
            }
        }
        // A full control queue already wakes this loop. Check for the first sink
        // here too so a missed wake cannot strand cross-instance policy polling.
        if recorder.is_none()
            && recording.should_tick()
            && let Ok(store) = &store
        {
            match start_recorder(store) {
                Ok(worker) => recorder = Some(worker),
                Err(error) => {
                    health
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .change()
                        .error = Some(error)
                }
            }
        }
        flush_gap(&mut store, &health, &context);
        match *request {
            Request::RecordingSinkOpened => {}
            Request::RecordingList(session_id, before, limit, sender) => {
                let recovery = store.as_mut().map_err(|error| *error).and_then(|store| {
                    recover_if_due(&mut last_recording_recovery, || {
                        store.recover_abandoned_recordings(&path)
                    })
                });
                match recovery {
                    Ok(_) => dispatch_read(
                        &mut store,
                        &mut reader,
                        &path,
                        &health,
                        ReadRequest::RecordingList(session_id, before, limit, sender),
                    ),
                    Err(error) => {
                        let _ = sender.try_send(Err(error));
                    }
                }
            }
            Request::RecordingPage(id, after_sequence, after_ms, limit, sender) => dispatch_read(
                &mut store,
                &mut reader,
                &path,
                &health,
                ReadRequest::RecordingPage(id, after_sequence, after_ms, limit, sender),
            ),
            Request::Record(pending) => {
                let mut batch = vec![pending];
                while batch.len() < 256 {
                    match receiver.try_recv() {
                        Ok(boxed) => match *boxed {
                            Request::Record(pending) => batch.push(pending),
                            other => {
                                next_request = Some(Box::new(other));
                                break;
                            }
                        },
                        Err(_) => break,
                    }
                }
                // A control request is a FIFO barrier: no batch crosses a policy,
                // read fence, clear or export request.
                let results = match &mut store {
                    Ok(store) => store.append_pending_batch(&batch),
                    Err(error) => vec![Err(*error); batch.len()],
                };
                let written = results.iter().filter(|r| matches!(r, Ok(true))).count();
                {
                    let mut status = health.lock().unwrap_or_else(|e| e.into_inner());
                    for (pending, result) in batch.iter().zip(results) {
                        match result {
                            Err(error) => status.missed(error, 1),
                            Ok(true) => {
                                status.captured(pending.record.category);
                                if pending
                                    .record
                                    .details
                                    .operation
                                    .as_ref()
                                    .is_some_and(|op| op.session_id.is_some())
                                {
                                    status.status.session_revision += 1;
                                }
                            }
                            Ok(false) => {}
                        }
                    }
                }
                let previous = writes / 128;
                writes = writes.wrapping_add(written as u32);
                if writes / 128 != previous {
                    if let Ok(store) = &mut store {
                        let result = store.prune_batch(crate::model::now_ms());
                        let mut status = health.lock().unwrap_or_else(|e| e.into_inner());
                        match result {
                            Ok(0) => {}
                            Ok(count) => status.notify(false).expired += count as u64,
                            Err(error) => status.change().error = Some(error),
                        }
                    }
                }
            }
            Request::Policy(sender) => {
                let result = store
                    .as_ref()
                    .map_err(|e| *e)
                    .and_then(|store| store.policy());
                let _ = sender.try_send(result);
            }
            Request::SetPolicy(policy, mut operation, sender) => {
                if !policy.record_output || !policy.enabled {
                    if let Some(recorder) = &recorder {
                        if let Err(error) = recorder.flush() {
                            operation.start(&mut store, &health);
                            operation.finish(
                                &mut store,
                                &health,
                                crate::AuditOutcome::Failed,
                                Some(error),
                                None,
                            );
                            let _ = sender.try_send(Err(error));
                            continue;
                        }
                    }
                }
                let previous = store.as_ref().ok().and_then(|store| store.policy().ok());
                operation.summary(
                    &serde_json::json!({"before": previous, "requested": policy}).to_string(),
                );
                operation.start(&mut store, &health);
                let mut saved = false;
                let mut result = store.as_mut().map_err(|e| *e).and_then(|store| {
                    store.set_policy(policy)?;
                    saved = true;
                    health
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .change()
                        .maintenance_revision += 1;
                    let removed = store.prune(crate::model::now_ms())?;
                    health
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .change()
                        .expired += removed as u64;
                    Ok(())
                });
                if saved || !policy.enabled || !policy.record_output {
                    let refresh = if let Some(worker) = &recorder {
                        worker.refresh_policy()
                    } else if saved && policy.enabled && policy.record_output {
                        store
                            .as_ref()
                            .map_err(|error| *error)
                            .and_then(&mut start_recorder)
                            .map(|worker| recorder = Some(worker))
                    } else {
                        Ok(())
                    };
                    if let Err(error) = refresh {
                        health
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .change()
                            .error = Some(error);
                        result = result.and(Err(error));
                    }
                }
                let outcome = match &result {
                    Ok(()) if previous == Some(policy) => crate::AuditOutcome::Unchanged,
                    Ok(()) => crate::AuditOutcome::Succeeded,
                    Err(_) if saved => crate::AuditOutcome::Partial,
                    Err(_) => crate::AuditOutcome::Failed,
                };
                operation.finish(
                    &mut store,
                    &health,
                    outcome,
                    result.as_ref().err().copied(),
                    None,
                );
                let _ = sender.try_send(result);
            }
            Request::Clear(before, mut operation, sender) => {
                operation.start(&mut store, &health);
                let result = store
                    .as_mut()
                    .map_err(|e| *e)
                    .and_then(|store| store.clear_before_except(before, &operation.record.id));
                if let Ok(count) = result {
                    health
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .change()
                        .maintenance_revision += 1;
                    operation.summary(&format!("before_ms={before}, removed={count}"));
                }
                operation.finish(
                    &mut store,
                    &health,
                    if result.is_ok() {
                        crate::AuditOutcome::Succeeded
                    } else {
                        crate::AuditOutcome::Failed
                    },
                    result.as_ref().err().copied(),
                    None,
                );
                let _ = sender.try_send(result);
            }
            Request::Export(mut query, destination, format, details, mut operation, sender) => {
                let boundary = store
                    .as_ref()
                    .map_err(|e| *e)
                    .and_then(|store| store.next_sequence());
                operation.start(&mut store, &health);
                match boundary {
                    Ok(boundary) => {
                        query.before_sequence = Some(
                            query
                                .before_sequence
                                .map_or(boundary, |cursor| cursor.min(boundary)),
                        );
                        dispatch_read(
                            &mut store,
                            &mut exporter,
                            &path,
                            &health,
                            ReadRequest::Export(
                                query,
                                destination,
                                format,
                                details,
                                operation,
                                sender,
                            ),
                        );
                    }
                    Err(error) => finish_export(&mut store, &health, operation, Err(error), sender),
                }
            }
            Request::ExportCompleted(operation, result, sender) => {
                finish_export(&mut store, &health, operation, result, sender);
            }
            Request::Query(query, sender) => {
                let result = match &mut store {
                    Ok(store) => {
                        recover_if_due(&mut last_recovery, || store.recover_abandoned(&path)).map(
                            |count| {
                                if count > 0 {
                                    let mut state =
                                        health.lock().unwrap_or_else(|e| e.into_inner());
                                    state.change().revision += count as u64;
                                    state.change().maintenance_revision += 1;
                                }
                            },
                        )
                    }
                    Err(error) => Err(*error),
                };
                match result {
                    Ok(()) => dispatch_read(
                        &mut store,
                        &mut reader,
                        &path,
                        &health,
                        ReadRequest::Query(query, sender),
                    ),
                    Err(error) => {
                        let _ = sender.try_send(Err(error));
                    }
                }
            }
            Request::Sessions(query, sender) => {
                let result = match &mut store {
                    Ok(store) => {
                        recover_if_due(&mut last_recovery, || store.recover_abandoned(&path)).map(
                            |count| {
                                if count > 0 {
                                    let mut state =
                                        health.lock().unwrap_or_else(|e| e.into_inner());
                                    state.change().revision += count as u64;
                                    state.change().maintenance_revision += 1;
                                }
                            },
                        )
                    }
                    Err(error) => Err(*error),
                };
                match result {
                    Ok(()) => dispatch_read(
                        &mut store,
                        &mut reader,
                        &path,
                        &health,
                        ReadRequest::Sessions(query, sender),
                    ),
                    Err(error) => {
                        let _ = sender.try_send(Err(error));
                    }
                }
            }
        }
    }
    drop(exporter);
    drop(reader);
    drop(recorder);
    flush_gap(&mut store, &health, &context);
    if let Ok(store) = &mut store {
        match store.finish_owned_operations() {
            Ok(count) => {
                health
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .change()
                    .revision += count as u64
            }
            Err(error) => {
                health
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .change()
                    .error = Some(error)
            }
        }
    }
}

fn recover_if_due(
    last: &mut Option<Instant>,
    recover: impl FnOnce() -> Result<usize, AuditError>,
) -> Result<usize, AuditError> {
    if last.is_some_and(|at| at.elapsed() < Duration::from_secs(5)) {
        return Ok(0);
    }
    let count = recover()?;
    *last = Some(Instant::now());
    Ok(count)
}

fn discard_at_shutdown(request: Request) -> u64 {
    u64::from(matches!(request, Request::Record(_)))
}

fn finish_export(
    store: &mut Result<AuditStore, AuditError>,
    health: &Arc<Mutex<HealthState>>,
    mut operation: ManagementOperation,
    result: Result<u64, AuditError>,
    sender: Sender<Result<u64, AuditError>>,
) {
    if let Ok(count) = result {
        operation.add_summary(&format!("exported_records={count}"));
    }
    let outcome = match result {
        Ok(_) => crate::AuditOutcome::Succeeded,
        Err(AuditError::Closed) => crate::AuditOutcome::Cancelled,
        Err(_) => crate::AuditOutcome::Failed,
    };
    operation.finish(store, health, outcome, result.as_ref().err().copied(), None);
    let _ = sender.try_send(result);
}

fn fail_read(
    store: &mut Result<AuditStore, AuditError>,
    health: &Arc<Mutex<HealthState>>,
    request: ReadRequest,
    error: AuditError,
) {
    match request {
        ReadRequest::RecordingList(_, _, _, sender) => {
            let _ = sender.try_send(Err(error));
        }
        ReadRequest::RecordingPage(_, _, _, _, sender) => {
            let _ = sender.try_send(Err(error));
        }
        ReadRequest::Query(_, sender) => {
            let _ = sender.try_send(Err(error));
        }
        ReadRequest::Sessions(_, sender) => {
            let _ = sender.try_send(Err(error));
        }
        ReadRequest::Export(_, _, _, _, operation, sender) => {
            finish_export(store, health, operation, Err(error), sender)
        }
    }
}

fn dispatch_read(
    store: &mut Result<AuditStore, AuditError>,
    reader: &mut Option<AuditReader>,
    path: &std::path::Path,
    health: &Arc<Mutex<HealthState>>,
    request: ReadRequest,
) {
    if reader.is_none() {
        match store
            .as_ref()
            .map_err(|error| *error)
            .and_then(|store| store.reader(path))
            .and_then(|store| {
                AuditReader::start(store, matches!(&request, ReadRequest::Export(..)))
            }) {
            Ok(worker) => *reader = Some(worker),
            Err(error) => {
                fail_read(store, health, request, error);
                return;
            }
        }
    }
    if let Some(reader) = reader {
        if let Err(failure) = reader.send(request) {
            let (request, error) = *failure;
            fail_read(store, health, request, error);
        }
    }
}

#[cfg(test)]
mod tests;
