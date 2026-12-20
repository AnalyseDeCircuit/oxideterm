use gpui_scheduler::Instant;
use parking_lot::Mutex;
use std::{
    any::Any,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

/// Completion of an actual renderer submission, including retained upload resources.
#[derive(Clone)]
pub struct GpuSubmission(Arc<SubmissionState>);

struct SubmissionState {
    retained: Mutex<Vec<Box<dyn Any + Send>>>,
    started: Instant,
    elapsed_nanos: AtomicU64,
}

// Publish the outcome and timing together so a reader never mistakes a
// rejected submission for a successful zero-duration upload.
const PENDING: u64 = u64::MAX;
const FAILED: u64 = PENDING - 1;

impl Default for GpuSubmission {
    fn default() -> Self {
        Self(Arc::new(SubmissionState {
            retained: Mutex::new(Vec::new()),
            started: Instant::now(),
            elapsed_nanos: AtomicU64::new(PENDING),
        }))
    }
}

impl GpuSubmission {
    /// Whether waiting can stop, including after rejection or device loss.
    pub fn is_complete(&self) -> bool {
        self.0.elapsed_nanos.load(Ordering::Acquire) != PENDING
    }

    /// Whether the submission ended without a usable result.
    pub fn is_failed(&self) -> bool {
        self.0.elapsed_nanos.load(Ordering::Acquire) == FAILED
    }

    /// Time until completion was observed, including queueing; not a hardware GPU timestamp.
    pub fn elapsed(&self) -> Option<Duration> {
        let nanos = self.0.elapsed_nanos.load(Ordering::Acquire);
        (nanos < FAILED).then(|| Duration::from_nanos(nanos))
    }

    /// Keep admission leases or upload storage alive through device completion.
    pub fn retain(&self, resource: impl Any + Send) {
        let mut retained = self.0.retained.lock();
        if !self.is_complete() {
            retained.push(Box::new(resource));
        }
    }

    /// Called by platform renderers after the submitted work completes.
    pub fn complete(&self) {
        self.finish(
            self.0
                .started
                .elapsed()
                .as_nanos()
                .min((FAILED - 1) as u128) as u64,
        );
    }

    /// Release the same leases as completion without publishing a timing sample.
    pub fn fail(&self) {
        self.finish(FAILED);
    }

    fn finish(&self, outcome: u64) {
        let mut retained = self.0.retained.lock();
        if self.is_complete() {
            return;
        }
        self.0.elapsed_nanos.store(outcome, Ordering::Release);
        retained.clear();
    }
}
