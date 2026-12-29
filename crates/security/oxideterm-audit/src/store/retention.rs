use super::*;

// Keep counters in the same SQLite transaction as the data, including writes from
// other processes, rolled-back savepoints and explicit clears.
pub(super) fn install(tx: &Connection) -> Result<(), AuditError> {
    let has_parent: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('audit_events') WHERE name='parent_key')", [], |r| r.get(0)).map_err(|_| AuditError::Storage)?;
    if !has_parent {
        // NULL means the encrypted record predates this index. Empty means known root.
        tx.execute_batch("ALTER TABLE audit_events ADD COLUMN parent_key TEXT;")
            .map_err(|_| AuditError::Storage)?;
    }
    tx.execute_batch("
        CREATE TABLE IF NOT EXISTS audit_history_epoch(id INTEGER PRIMARY KEY, revision INTEGER NOT NULL);
        INSERT OR IGNORE INTO audit_history_epoch VALUES(1,0);
        CREATE TRIGGER IF NOT EXISTS audit_history_update AFTER UPDATE ON audit_events BEGIN
            UPDATE audit_history_epoch SET revision=revision+1 WHERE id=1;
        END;
        CREATE TRIGGER IF NOT EXISTS audit_history_delete AFTER DELETE ON audit_events BEGIN
            UPDATE audit_history_epoch SET revision=revision+1 WHERE id=1;
        END;
        CREATE INDEX IF NOT EXISTS audit_session_transport ON audit_events(session_key,transport_id,sequence DESC) WHERE transport_id IS NOT NULL;
        CREATE INDEX IF NOT EXISTS audit_parent ON audit_events(parent_key,sequence DESC);
        CREATE INDEX IF NOT EXISTS audit_category_order ON audit_events(category,sequence DESC);
        CREATE INDEX IF NOT EXISTS audit_severity_order ON audit_events(severity,sequence DESC);
        CREATE INDEX IF NOT EXISTS audit_pending_owners ON audit_operation_heads(instance_id,event_sequence) WHERE pending=1;
        CREATE INDEX IF NOT EXISTS audit_recording_active ON audit_recordings(instance_id) WHERE state=0;
        CREATE INDEX IF NOT EXISTS audit_recording_expired ON audit_recording_chunks(recording_id) WHERE state<>0;
        CREATE INDEX IF NOT EXISTS audit_recording_live ON audit_recording_chunks(recording_id) WHERE state=0;
        CREATE TABLE IF NOT EXISTS audit_totals(id INTEGER PRIMARY KEY, events INTEGER NOT NULL, chunks INTEGER NOT NULL);
        CREATE TABLE IF NOT EXISTS audit_sessions(session_key TEXT PRIMARY KEY,latest INTEGER NOT NULL, revision INTEGER NOT NULL);
        CREATE INDEX IF NOT EXISTS audit_recent_sessions ON audit_sessions(latest DESC,session_key DESC);
        CREATE TRIGGER IF NOT EXISTS audit_added AFTER INSERT ON audit_events BEGIN
            UPDATE audit_totals SET events=events+length(new.payload) WHERE id=1;
            INSERT INTO audit_sessions SELECT new.session_key,new.sequence,1 WHERE new.session_key IS NOT NULL
            ON CONFLICT(session_key) DO UPDATE SET latest=max(latest,excluded.latest),revision=revision+1;
        END;
        CREATE TRIGGER IF NOT EXISTS audit_removed AFTER DELETE ON audit_events BEGIN
            UPDATE audit_totals SET events=events-length(old.payload) WHERE id=1;
            UPDATE audit_sessions SET revision=revision+1,latest=CASE WHEN latest=old.sequence THEN
                coalesce((SELECT max(sequence) FROM audit_events WHERE session_key=old.session_key),0) ELSE latest END
                WHERE session_key=old.session_key;
            DELETE FROM audit_sessions WHERE session_key=old.session_key AND latest=0;
        END;
        CREATE TRIGGER IF NOT EXISTS audit_changed AFTER UPDATE OF payload,category,severity,occurred_at,event_id,operation_id,transport_id,session_key ON audit_events BEGIN
            UPDATE audit_totals SET events=events+length(new.payload)-length(old.payload) WHERE id=1;
            UPDATE audit_sessions SET revision=revision+1 WHERE session_key=old.session_key;
        END;
        CREATE TRIGGER IF NOT EXISTS audit_chunk_added AFTER INSERT ON audit_recording_chunks WHEN new.state=0 BEGIN
            UPDATE audit_totals SET chunks=chunks+new.bytes WHERE id=1;
        END;
        CREATE TRIGGER IF NOT EXISTS audit_chunk_changed AFTER UPDATE OF state,bytes ON audit_recording_chunks BEGIN
            UPDATE audit_totals SET chunks=chunks+(new.state=0)*new.bytes-(old.state=0)*old.bytes WHERE id=1;
        END;
        CREATE TRIGGER IF NOT EXISTS audit_chunk_removed AFTER DELETE ON audit_recording_chunks WHEN old.state=0 BEGIN
            UPDATE audit_totals SET chunks=chunks-old.bytes WHERE id=1;
        END;
        INSERT INTO audit_totals SELECT 1,
            (SELECT coalesce(sum(length(payload)),0) FROM audit_events),
            (SELECT coalesce(sum(bytes),0) FROM audit_recording_chunks WHERE state=0)
            WHERE NOT EXISTS(SELECT 1 FROM audit_totals WHERE id=1);
    ").map_err(|_| AuditError::Storage)?;
    if !has_parent {
        tx.execute_batch("INSERT INTO audit_sessions SELECT session_key,max(sequence),1 FROM audit_events WHERE session_key IS NOT NULL GROUP BY session_key;").map_err(|_| AuditError::Storage)?;
    }
    Ok(())
}

impl AuditStore {
    pub fn prune(&mut self, now_ms: i64) -> Result<usize, AuditError> {
        let mut total = 0;
        loop {
            let count = self.prune_batch(now_ms)?;
            total += count;
            if count < PRUNE_EVENTS {
                return Ok(total);
            }
        }
    }

    pub(crate) fn prune_batch(&mut self, now_ms: i64) -> Result<usize, AuditError> {
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|_| AuditError::Storage)?;
        let policy = read_policy(&tx)?;
        let cutoff = now_ms.saturating_sub(i64::from(policy.retention_days) * 86_400_000);
        let mut removed = tx
            .execute(
                "DELETE FROM audit_events WHERE sequence IN (
            SELECT sequence FROM audit_events WHERE occurred_at<? AND NOT EXISTS (
                SELECT 1 FROM audit_operation_heads WHERE event_sequence=sequence AND pending=1)
            ORDER BY occurred_at LIMIT ?)",
                params![cutoff, PRUNE_EVENTS],
            )
            .map_err(|_| AuditError::Storage)?;
        let total: i64 = tx
            .query_row("SELECT events FROM audit_totals WHERE id=1", [], |r| {
                r.get(0)
            })
            .map_err(|_| AuditError::Storage)?;
        if removed < PRUNE_EVENTS && total > policy.max_bytes as i64 {
            // Count pending bytes towards the same newest-first cutoff, but never delete a pending head.
            let mut excess = total - policy.max_bytes as i64;
            let mut last = 0i64;
            {
                let mut stmt = tx
                    .prepare("SELECT sequence,length(payload) FROM audit_events ORDER BY sequence")
                    .map_err(|_| AuditError::Storage)?;
                let mut rows = stmt.query([]).map_err(|_| AuditError::Storage)?;
                while excess > 0
                    && let Some(row) = rows.next().map_err(|_| AuditError::Storage)?
                {
                    last = row.get(0).map_err(|_| AuditError::Storage)?;
                    excess -= row.get::<_, i64>(1).map_err(|_| AuditError::Storage)?;
                }
            }
            removed+=tx.execute("DELETE FROM audit_events WHERE sequence IN (SELECT sequence FROM audit_events WHERE sequence<=? AND NOT EXISTS (SELECT 1 FROM audit_operation_heads WHERE event_sequence=sequence AND pending=1) ORDER BY sequence LIMIT ?)",params![last,PRUNE_EVENTS-removed]).map_err(|_| AuditError::Storage)?;
        }
        tx.commit().map_err(|_| AuditError::Storage)?;
        Ok(removed)
    }
}
const PRUNE_EVENTS: usize = 512;
