use super::AuditHealth;
use crate::{
    AuditCapture, AuditCategory, AuditContext, AuditError, AuditEvidence, AuditOutcome, AuditPhase,
    AuditSeverity, AuditStore,
};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub(super) struct HealthState {
    pub(super) status: AuditHealth,
    listeners: Vec<(bool, async_channel::Sender<()>)>,
    pending: Option<CaptureGap>,
}

struct CaptureGap {
    first_ms: i64,
    last_ms: i64,
    count: u64,
    first_error: AuditError,
    last_error: AuditError,
}

impl HealthState {
    pub(super) fn subscribe(&mut self, revisions: bool) -> async_channel::Receiver<()> {
        let (tx, rx) = async_channel::bounded(1);
        let _ = tx.try_send(());
        self.listeners.retain(|(_, tx)| !tx.is_closed());
        self.listeners.push((revisions, tx));
        rx
    }

    // The reader takes this same lock, so even a wake before the mutation sees
    // the completed batch. A full channel already carries the invalidation.
    pub(super) fn change(&mut self) -> &mut AuditHealth {
        self.notify(true)
    }

    pub(super) fn notify(&mut self, health: bool) -> &mut AuditHealth {
        self.listeners.retain(|(visible, tx)| {
            if !health && !visible {
                return !tx.is_closed();
            }
            !matches!(tx.try_send(()), Err(async_channel::TrySendError::Closed(_)))
        });
        &mut self.status
    }

    pub(super) fn missed(&mut self, error: AuditError, count: u64) {
        let status = self.change();
        status.error = Some(error);
        status.unrecorded = status.unrecorded.saturating_add(count);
        if count == 0 {
            return;
        }
        let now = crate::model::now_ms();
        let gap = CaptureGap {
            first_ms: now,
            last_ms: now,
            count,
            first_error: error,
            last_error: error,
        };
        self.merge(gap);
    }

    pub(super) fn captured(&mut self, category: AuditCategory) {
        let recovered = self.pending.is_none() && self.status.error.is_some();
        let status = self.notify(recovered);
        status.category_revision[category as usize] += 1;
        status.revision += 1;
        if recovered {
            status.error = None;
        }
    }

    fn merge(&mut self, gap: CaptureGap) {
        match &mut self.pending {
            None => self.pending = Some(gap),
            Some(pending) => {
                if gap.first_ms < pending.first_ms {
                    pending.first_ms = gap.first_ms;
                    pending.first_error = gap.first_error;
                }
                if gap.last_ms >= pending.last_ms {
                    pending.last_ms = gap.last_ms;
                    pending.last_error = gap.last_error;
                }
                pending.count = pending.count.saturating_add(gap.count);
            }
        }
    }
}

pub(super) fn flush_gap(
    store: &mut Result<AuditStore, AuditError>,
    health: &Arc<Mutex<HealthState>>,
    context: &AuditContext,
) {
    let Ok(store) = store else {
        return;
    };
    let Some(gap) = health
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .pending
        .take()
    else {
        return;
    };
    let detail = serde_json::json!({
        "first_failure_ms": gap.first_ms, "last_failure_ms": gap.last_ms,
        "recovered_at_ms": crate::model::now_ms(), "unrecorded_records": gap.count,
        "first_error": gap.first_error.to_string(), "last_error": gap.last_error.to_string(),
    })
    .to_string();
    let mut record = context.event_record(AuditCategory::Audit, "audit_capture_gap", Some(&detail));
    record.severity = AuditSeverity::Warning;
    if let Some(operation) = &mut record.details.operation {
        operation.phase = Some(AuditPhase::Observation);
        operation.outcome = AuditOutcome::Partial;
        operation.evidence = AuditEvidence::Lifecycle;
        operation.capture = Some(AuditCapture::Partial);
    }
    let result = store.append(&record);
    let mut health = health.lock().unwrap_or_else(|e| e.into_inner());
    match result {
        Ok(true) => health.captured(AuditCategory::Audit),
        Ok(false) => health.merge(gap),
        Err(error) => {
            // Retrying the summary must not recursively count itself as another lost event.
            health.change().error = Some(error);
            health.merge(gap);
        }
    }
}
