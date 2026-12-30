// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{SqliteDatabase, SqliteOpenMode, SqlitePragmaInfo, SqliteSchemaOverview};
use anyhow::{Result, ensure};
use futures::channel::oneshot;
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, SyncSender},
    },
};

/// Owns a private, single-use SFTP download directory, including during handoff.
pub struct SnapshotDir(PathBuf);
impl SnapshotDir {
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }
    pub fn path(&self) -> &std::path::Path {
        &self.0
    }
}
impl Drop for SnapshotDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

type Job = Box<dyn FnOnce(&mut SqliteDatabase, &Cancellation) + Send>;
#[derive(Default)]
struct Cancellation {
    cancelled: Arc<AtomicBool>,
    handle: Mutex<Option<rusqlite::InterruptHandle>>,
}
impl Cancellation {
    fn install(&self, db: &mut SqliteDatabase) {
        db.cancel = self.cancelled.clone();
        *self.handle.lock().unwrap() = Some(db.conn().get_interrupt_handle());
        let stop = self.cancelled.clone();
        db.conn()
            .progress_handler(2000, Some(move || stop.load(Ordering::Acquire)));
    }
}
pub enum GridRead {
    Inspector,
    Clipboard,
}

type ReadSlot = Arc<Mutex<Option<Job>>>;

pub struct DatabaseWorker {
    inspector: ReadSlot,
    clipboard: ReadSlot,
    sender: SyncSender<Job>,
    cancel: Arc<Cancellation>,
}

pub struct OpenedDatabase {
    pub worker: DatabaseWorker,
    pub schema: SqliteSchemaOverview,
    pub pragma: SqlitePragmaInfo,
}

impl DatabaseWorker {
    pub async fn open(
        path: PathBuf,
        mode: SqliteOpenMode,
        snapshot: Option<SnapshotDir>,
    ) -> Result<OpenedDatabase> {
        ensure!(
            snapshot.is_none() || mode == SqliteOpenMode::ReadOnly,
            "sqlite.work.readonly"
        );
        // One foreground job plus at most one queued marker for each grid reader.
        let (sender, jobs) = mpsc::sync_channel::<Job>(3);
        let (ready, opening) = oneshot::channel();
        let cancel = Arc::new(Cancellation::default());
        let worker = Self {
            inspector: Default::default(),
            clipboard: Default::default(),
            sender,
            cancel: cancel.clone(),
        };
        std::thread::Builder::new()
            .name("sqlite-workbench".into())
            .spawn(move || {
                // Dropped in reverse order: the connection must release Windows locks first.
                let _snapshot = snapshot;
                let mut db = match SqliteDatabase::open(path, mode) {
                    Ok(db) => db,
                    Err(e) => {
                        let _ = ready.send(Err(e));
                        return;
                    }
                };
                db.snapshot = _snapshot.is_some();
                cancel.install(&mut db);
                let meta = db
                    .load_catalog()
                    .and_then(|schema| Ok((schema, db.pragma_info()?)));
                if ready.send(meta).is_err() {
                    return;
                }
                while let Ok(job) = jobs.recv() {
                    job(&mut db, &cancel);
                }
            })?;
        let (schema, pragma) = opening.await??;
        Ok(OpenedDatabase {
            worker,
            schema,
            pragma,
        })
    }

    pub fn submit<
        T: Send + 'static,
        F: FnOnce(&mut SqliteDatabase) -> Result<T> + Send + 'static,
    >(
        &self,
        work: F,
    ) -> impl Future<Output = Result<(Result<T>, bool, SqliteOpenMode)>> + Send + use<T, F> {
        let (tx, rx) = oneshot::channel();
        self.cancel.cancelled.store(false, Ordering::Release);
        let accepted = self
            .sender
            .try_send(Box::new(move |db, cancel| {
                let mode = db.mode();
                let outcome = if cancel.cancelled.load(Ordering::Acquire) {
                    Err(anyhow::anyhow!("sqlite.work.stopped"))
                } else {
                    work(db)
                };
                if mode != db.mode() {
                    cancel.install(db);
                }
                // An interrupt belongs to this foreground operation. Future
                // inspector reads must not inherit it after the job completes.
                cancel.cancelled.store(false, Ordering::Release);
                let _ = tx.send((outcome, db.in_transaction(), db.mode()));
            }))
            .is_ok();
        async move {
            ensure!(accepted, "sqlite.work.busy");
            Ok(rx.await?)
        }
    }

    /// Replace unstarted reads in place. A newer selection must not fill the
    /// foreground queue, reset a pending interrupt, or acquire a second connection.
    pub fn grid_read<
        T: Send + 'static,
        F: FnOnce(&SqliteDatabase) -> Result<T> + Send + 'static,
    >(
        &self,
        kind: GridRead,
        read: F,
    ) -> impl Future<Output = Result<T>> + Send + use<T, F> {
        let slot = match kind {
            GridRead::Inspector => &self.inspector,
            GridRead::Clipboard => &self.clipboard,
        };
        let (tx, rx) = oneshot::channel();
        let mut pending = slot.lock().unwrap();
        if pending.is_none() {
            let slot = slot.clone();
            let marker: Job = Box::new(move |db, cancel| {
                let job = slot.lock().unwrap().take();
                if let Some(job) = job {
                    job(db, cancel);
                }
            });
            if self.sender.try_send(marker).is_err() {
                drop(tx);
                return Self::read_reply(rx);
            }
        }
        *pending = Some(Box::new(move |db, cancel| {
            let result = if cancel.cancelled.load(Ordering::Acquire) {
                Err(anyhow::anyhow!("sqlite.work.stopped"))
            } else {
                read(db)
            };
            let _ = tx.send(result);
        }));
        Self::read_reply(rx)
    }

    async fn read_reply<T>(rx: oneshot::Receiver<Result<T>>) -> Result<T> {
        rx.await.map_err(|_| anyhow::anyhow!("sqlite.work.busy"))?
    }

    pub fn interrupt(&self) {
        self.cancel.cancelled.store(true, Ordering::Release);
        if let Some(handle) = self.cancel.handle.lock().unwrap().as_ref() {
            handle.interrupt();
        }
    }
}
impl Drop for DatabaseWorker {
    fn drop(&mut self) {
        self.interrupt();
    }
}
