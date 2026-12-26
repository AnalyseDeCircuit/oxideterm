use super::*;
use crate::{AuditCategory, AuditSessionPage, AuditSessionQuery, AuditSessionSummary};

use std::collections::HashMap;

// Hold at most one page; keys alone never authorize reusing decrypted content.
pub(super) type SessionCache = HashMap<String, (i64, i64, AuditSessionSummary)>;

impl AuditStore {
    pub fn list_sessions(&self, query: &AuditSessionQuery) -> Result<AuditSessionPage, AuditError> {
        self.list_sessions_until_cancelled(query, &|| false)
    }

    pub(crate) fn list_sessions_until_cancelled(
        &self,
        query: &AuditSessionQuery,
        cancelled: &impl Fn() -> bool,
    ) -> Result<AuditSessionPage, AuditError> {
        if cancelled() {
            return Err(AuditError::Closed);
        }
        let _snapshot = self.read_snapshot()?;
        let limit = query.limit.clamp(1, 100);
        let (before, key) = query
            .before
            .as_ref()
            .map_or((i64::MAX, ""), |(n, k)| (*n, k.as_str()));
        // Time bounds select sessions, but summaries still describe their whole lifetime.
        let mut sql = if query.after_ms.is_some() || query.until_ms.is_some() {
            String::from("WITH page AS (SELECT session_key,max(sequence) AS seq FROM audit_events
                WHERE session_key IS NOT NULL AND occurred_at BETWEEN ?4 AND ?5 GROUP BY session_key)
                SELECT session_key,seq,latest,revision FROM page JOIN audit_sessions USING(session_key)
                WHERE (seq,session_key)<(?1,?2) ORDER BY seq DESC,session_key DESC")
        } else {
            String::from(
                "SELECT session_key,latest,latest,revision FROM audit_sessions
                WHERE (latest,session_key)<(?1,?2) ORDER BY latest DESC,session_key DESC",
            )
        };
        sql.push_str(" LIMIT ?3");
        let mut statement = self
            .db
            .prepare_cached(&sql)
            .map_err(|_| AuditError::Storage)?;
        let rows = if query.after_ms.is_some() || query.until_ms.is_some() {
            statement.query(params![
                before,
                key,
                limit + 1,
                query.after_ms.unwrap_or(i64::MIN),
                query.until_ms.unwrap_or(i64::MAX)
            ])
        } else {
            statement.query(params![before, key, limit + 1])
        };
        let mut rows = rows.map_err(|_| AuditError::Storage)?;
        let mut keys = Vec::new();
        let mut pending = Vec::new();
        let mut summaries = HashMap::new();
        let mut cache = self.session_cache.borrow_mut();
        let mut more = false;
        while let Some(row) = rows.next().map_err(|_| AuditError::Storage)? {
            if cancelled() {
                return Err(AuditError::Closed);
            }
            if keys.len() == limit {
                more = true;
                break;
            }
            let key: String = row.get(0).map_err(|_| AuditError::Storage)?;
            let cursor: i64 = row.get(1).map_err(|_| AuditError::Storage)?;
            let latest: i64 = row.get(2).map_err(|_| AuditError::Storage)?;
            let version: i64 = row.get(3).map_err(|_| AuditError::Storage)?;
            if let Some((_, _, summary)) = cache
                .remove(&key)
                .filter(|(seq, rev, _)| (*seq, *rev) == (latest, version))
            {
                summaries.insert(key.clone(), summary);
            } else {
                pending.push(key.clone());
            }
            keys.push((key, cursor, latest, version));
        }
        if !pending.is_empty() {
            self.summarize_sessions(&pending, &mut summaries, cancelled)?;
        }
        let next_cursor = if more {
            keys.last().map(|(k, seq, _, _)| (*seq, k.clone()))
        } else {
            None
        };
        let mut sessions = Vec::with_capacity(keys.len());
        cache.clear();
        for (key, _, seq, version) in keys {
            let summary = summaries.remove(&key).ok_or(AuditError::Integrity)?;
            cache.insert(key, (seq, version, summary.clone()));
            sessions.push(summary);
        }
        Ok(AuditSessionPage {
            sessions,
            next_cursor,
        })
    }

    fn summarize_sessions(
        &self,
        keys: &[String],
        summaries: &mut HashMap<String, AuditSessionSummary>,
        cancelled: &impl Fn() -> bool,
    ) -> Result<(), AuditError> {
        let placeholders = std::iter::repeat_n("(?)", keys.len())
            .collect::<Vec<_>>()
            .join(",");
        // One row per distinct authenticated event, even when the latest event
        // also represents the latest state of an operation and a transport.
        let sql=format!("WITH wanted(k) AS (VALUES {placeholders}),
            bounds AS (SELECT session_key,min(occurred_at) AS first,max(occurred_at) AS last,max(sequence) AS head
                FROM wanted CROSS JOIN audit_events ON session_key=k GROUP BY session_key),
            chosen AS (
                SELECT head AS seq,1 AS latest,0 AS op,0 AS transport FROM bounds
                UNION ALL SELECT max(sequence),0,1,0 FROM wanted CROSS JOIN audit_events ON session_key=k
                   WHERE operation_id IS NOT NULL GROUP BY session_key,operation_id
                UNION ALL SELECT max(sequence),0,0,1 FROM wanted CROSS JOIN audit_events ON session_key=k
                   WHERE transport_id IS NOT NULL GROUP BY session_key,transport_id),
            flags AS (SELECT seq,max(latest) AS latest,max(op) AS op,max(transport) AS transport FROM chosen GROUP BY seq)
            SELECT e.sequence,e.event_id,e.occurred_at,e.category,e.severity,e.payload,e.session_key,
                e.operation_id,e.transport_id,first,last,latest,op,transport
            FROM flags JOIN audit_events e ON e.sequence=seq JOIN bounds b ON b.session_key=e.session_key
            ORDER BY latest DESC");
        let mut statement = self.db.prepare(&sql).map_err(|_| AuditError::Storage)?;
        let mut rows = statement
            .query(rusqlite::params_from_iter(keys))
            .map_err(|_| AuditError::Storage)?;
        while let Some(row) = rows.next().map_err(|_| AuditError::Storage)? {
            if cancelled() {
                return Err(AuditError::Closed);
            }
            let record = self.decode_event(row)?;
            let op = record
                .details
                .operation
                .as_ref()
                .ok_or(AuditError::Integrity)?;
            let key: String = row.get(6).map_err(|_| AuditError::Storage)?;
            let session = op.session_id.as_ref().ok_or(AuditError::Integrity)?;
            if row.get::<_, bool>(11).map_err(|_| AuditError::Storage)? {
                if self.session_key(session) != key {
                    return Err(AuditError::Integrity);
                }
                summaries.insert(
                    key.clone(),
                    AuditSessionSummary {
                        session_id: session.clone(),
                        started_at_ms: row.get(9).map_err(|_| AuditError::Storage)?,
                        last_event_at_ms: row.get(10).map_err(|_| AuditError::Storage)?,
                        protocol: op.protocol.clone(),
                        target: record.details.target,
                        local_account: record.details.actor,
                        remote_account: record.details.remote_account,
                        transport_count: 0,
                        command_count: 0,
                        file_count: 0,
                        operation_count: 0,
                        capture: AuditCapture::Complete,
                    },
                );
            }
            let summary = summaries.get_mut(&key).ok_or(AuditError::Integrity)?;
            if session != &summary.session_id {
                return Err(AuditError::Integrity);
            }
            if row.get::<_, bool>(12).map_err(|_| AuditError::Storage)? {
                if row.get::<_, String>(7).map_err(|_| AuditError::Integrity)? != op.id {
                    return Err(AuditError::Integrity);
                }
                summary.operation_count += 1;
                match record.category {
                    AuditCategory::Command => summary.command_count += 1,
                    AuditCategory::File => summary.file_count += 1,
                    _ => {}
                }
                summary.capture = weaker_capture(summary.capture, op.capture);
            }
            if row.get::<_, bool>(13).map_err(|_| AuditError::Storage)? {
                if row
                    .get::<_, Option<String>>(8)
                    .map_err(|_| AuditError::Integrity)?
                    != op.transport_id
                {
                    return Err(AuditError::Integrity);
                }
                summary.transport_count += 1;
            }
        }
        Ok(())
    }
}

fn weaker_capture(
    current: crate::AuditCapture,
    observed: Option<crate::AuditCapture>,
) -> crate::AuditCapture {
    use crate::AuditCapture;
    let observed = observed.unwrap_or(AuditCapture::Partial);
    let rank = |capture| match capture {
        AuditCapture::Complete => 0,
        AuditCapture::Disabled => 1,
        AuditCapture::Partial => 2,
        AuditCapture::Interrupted => 3,
    };
    if rank(observed) > rank(current) {
        observed
    } else {
        current
    }
}
