use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

// Pause further PTY reads at a segment boundary. One already-admitted
// segment can exceed the watermark: it must be published intact, and the
// poll thread must remain available for writes, shutdown and resize.
const WATERMARK: usize = crate::backpressure::TRANSPORT_OUTPUT_BACKLOG_BYTES;
pub(crate) struct OutputSender<T> {
    tx: crossbeam_channel::Sender<(T, usize)>,
    pending: Arc<AtomicUsize>,
    charge: fn(&T) -> usize,
    activity: crate::activity::TerminalActivitySender,
}
pub(crate) struct OutputReceiver<T> {
    rx: crossbeam_channel::Receiver<(T, usize)>,
    pending: Arc<AtomicUsize>,
}
pub(crate) fn output_channel<T>(
    charge: fn(&T) -> usize,
    activity: crate::activity::TerminalActivitySender,
) -> (OutputSender<T>, OutputReceiver<T>) {
    let (tx, rx) = crossbeam_channel::unbounded();
    let pending = Arc::<AtomicUsize>::default();
    (
        OutputSender {
            tx,
            pending: pending.clone(),
            charge,
            activity,
        },
        OutputReceiver { rx, pending },
    )
}
impl<T> OutputSender<T> {
    pub(super) fn send(&self, value: T) -> Result<(), ()> {
        let bytes = (self.charge)(&value).max(256);
        let before = self.pending.fetch_add(bytes, Ordering::AcqRel);
        self.tx.send((value, bytes)).map_err(|_| {
            self.pending.fetch_sub(bytes, Ordering::AcqRel);
        })?;
        // Nonvisual output can pause the PTY without producing a redraw.
        // Publish before waking so the consumer can release the watermark.
        if before < WATERMARK && before + bytes >= WATERMARK {
            self.activity.notify();
        }
        Ok(())
    }
    pub(super) fn ready(&self) -> bool {
        self.pending.load(Ordering::Acquire) < WATERMARK
    }
}
impl<T> OutputReceiver<T> {
    pub(crate) fn try_recv(
        &self,
        sender: &LocalGraphicsEventLoopSender,
    ) -> Result<T, crossbeam_channel::TryRecvError> {
        let (value, bytes) = self.rx.try_recv()?;
        let before = self.pending.fetch_sub(bytes, Ordering::AcqRel);
        if before >= WATERMARK && before - bytes < WATERMARK {
            let _ = sender.poller.notify();
        }
        Ok(value)
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.rx.is_empty()
    }
}

pub(crate) fn graphics_bytes(event: &TerminalGraphicsEvent) -> usize {
    std::mem::size_of::<TerminalGraphicsEvent>()
        + match event {
            TerminalGraphicsEvent::Batch(events) => events.iter().map(graphics_bytes).sum(),
            TerminalGraphicsEvent::ImageReady(image)
            | TerminalGraphicsEvent::ImageUpdated(image) => {
                image.rgba.len().saturating_mul(image.frames.len().max(1))
            }
            _ => 0,
        }
}

#[derive(Default)]
pub(crate) struct ReadReports {
    pending: std::sync::Mutex<Option<LocalPtyReadReport>>,
}
impl ReadReports {
    pub(super) fn publish(&self, report: LocalPtyReadReport) {
        let mut slot = self.pending.lock().unwrap();
        let total = slot.get_or_insert_with(Default::default);
        total.raw_bytes = total.raw_bytes.saturating_add(report.raw_bytes);
        total.parsed_bytes = total.parsed_bytes.saturating_add(report.parsed_bytes);
        total.max_data_chunk_bytes = total.max_data_chunk_bytes.max(report.max_data_chunk_bytes);
        total.output_processing_duration += report.output_processing_duration;
        total.terminal_lock_wait_duration += report.terminal_lock_wait_duration;
        total.budget_exhausted |= report.budget_exhausted;
        total.recording_backpressured |= report.recording_backpressured;
    }
    pub(crate) fn take(&self) -> Option<LocalPtyReadReport> {
        self.pending.lock().unwrap().take()
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.pending.lock().unwrap().is_none()
    }
}
