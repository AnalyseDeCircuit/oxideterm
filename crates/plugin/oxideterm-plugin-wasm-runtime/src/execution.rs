// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_plugin_protocol::PluginError;
use std::{
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};
use tokio::sync::Semaphore;
use wasmtime::Engine;

// Leave the async workers free for timers, cancellation and transport. Keep the
// permit in the blocking job: dropping a JoinHandle does not stop native code.
static WORKERS: LazyLock<Semaphore> = LazyLock::new(|| {
    Semaphore::new(
        std::thread::available_parallelism()
            .map_or(2, usize::from)
            .clamp(2, 8),
    )
});

#[derive(Default)]
struct State {
    cancelled: bool,
    engine: Option<Engine>,
}

#[derive(Default)]
pub(super) struct Execution(Arc<Mutex<State>>);

fn interrupt(state: &Mutex<State>) {
    let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
    state.cancelled = true;
    if let Some(engine) = state.engine.take() {
        engine.increment_epoch();
    }
}

struct Cancel(Arc<Mutex<State>>);
impl Drop for Cancel {
    fn drop(&mut self) {
        interrupt(&self.0);
    }
}

pub(super) struct Deadline {
    state: Arc<Mutex<State>>,
    timer: tokio::task::JoinHandle<()>,
}

impl Drop for Deadline {
    fn drop(&mut self) {
        // Synchronize with an already-running timer before releasing the store.
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .engine
            .take();
        self.timer.abort();
    }
}

impl Execution {
    pub(super) fn arm(
        &self,
        store: &mut wasmtime::Store<impl Send + 'static>,
        timeout: Duration,
    ) -> Result<Deadline, PluginError> {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if state.cancelled {
            return Err(cancelled());
        }
        store.set_epoch_deadline(1);
        state.engine = Some(store.engine().clone());
        let shared = self.0.clone();
        let sleep = tokio::time::sleep(timeout);
        let timer = tokio::spawn(async move {
            sleep.await;
            interrupt(&shared);
        });
        Ok(Deadline {
            state: self.0.clone(),
            timer,
        })
    }
}

fn cancelled() -> PluginError {
    PluginError::runtime("wasm_execution_cancelled", "Wasm execution cancelled")
}

pub(super) async fn run<T: Send + 'static>(
    work: impl FnOnce(&Execution) -> Result<T, PluginError> + Send + 'static,
) -> Result<T, PluginError> {
    let permit = WORKERS.acquire().await.map_err(|_| cancelled())?;
    let execution = Execution::default();
    let _cancel = Cancel(execution.0.clone());
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        if execution
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .cancelled
        {
            return Err(cancelled());
        }
        work(&execution)
    })
    .await
    .map_err(|_| PluginError::runtime("wasm_worker_failed", "Wasm worker failed"))?
}
