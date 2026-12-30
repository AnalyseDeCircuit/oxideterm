// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::engine::{SqliteDatabase, SqliteOpenMode};
use crate::model::*;
use anyhow::{Context, Result, ensure};
use rusqlite::{Batch, Statement, fallible_iterator::FallibleIterator, types::ValueRef};
use std::{sync::Arc, time::Instant};

const MAX_QUERY_RESULT_ROWS: usize = 5_000;
const MAX_RESULT_BYTES: usize = 16 * 1024 * 1024;
const MAX_PREVIEW: usize = 256 * 1024;
pub(crate) const MAX_VALUE_BYTES: usize = 64 * 1024 * 1024;

pub fn quote_sqlite_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

pub(crate) fn qualified(name: &str) -> String {
    format!("main.{}", quote_sqlite_ident(name))
}

impl SqliteTableBrowseRequest {
    pub(crate) fn select(&self, alias: Option<&str>, filtered: bool) -> (String, String) {
        let table = qualified(&self.table);
        let filter = self
            .where_clause
            .as_deref()
            .map(str::trim)
            .filter(|s| filtered && !s.is_empty())
            .map(|s| format!(" WHERE ({s}\n)"))
            .unwrap_or_default();
        let order = self
            .sort_column
            .as_deref()
            .map(|column| {
                format!(
                    " ORDER BY {} {}",
                    quote_sqlite_ident(column),
                    if self.sort_direction == SqliteSortDirection::Asc {
                        "ASC"
                    } else {
                        "DESC"
                    }
                )
            })
            .unwrap_or_default();
        let hidden = alias.map(|s| format!("{s}, ")).unwrap_or_default();
        (
            format!("SELECT {hidden}* FROM {table}{filter}{order}"),
            format!("SELECT COUNT(*) FROM {table}{filter}"),
        )
    }
}

fn identity(
    table: &Arc<SqliteTableStructure>,
    version: (i64, u64),
    original: Arc<[SqliteValue]>,
    key_indices: Option<&[usize]>,
    id: Option<i64>,
) -> Option<Arc<RowIdentity>> {
    if table.is_view {
        return None;
    }
    let mut keys = Vec::new();
    for (name, &index) in table.key_columns.iter().zip(key_indices?) {
        let value = &original[index];
        if matches!(value, SqliteValue::Null | SqliteValue::Deferred { .. }) {
            keys.clear();
            break;
        }
        keys.push((name.clone(), value.clone()));
    }
    if keys.is_empty() {
        keys.push((table.rowid_alias.clone()?, SqliteValue::Integer(id?)));
    }
    Some(Arc::new(RowIdentity {
        table: table.clone(),
        keys,
        original,
        version,
    }))
}

fn read_result(
    stmt: &mut Statement<'_>,
    table: Option<(&Arc<SqliteTableStructure>, (i64, u64))>,
    total_rows: Option<u64>,
    reserved_rows: usize,
    budget: &mut usize,
    started: Instant,
) -> Result<SqliteResultSet> {
    let offset = usize::from(table.is_some_and(|(t, _)| t.rowid_alias.is_some()));
    let metadata = stmt.columns();
    let columns: Vec<_> = metadata
        .iter()
        .skip(offset)
        .map(|col| col.name().to_owned())
        .collect();
    let key_indices = table.and_then(|(info, _)| {
        info.key_columns
            .iter()
            .map(|name| columns.iter().position(|column| column == name))
            .collect::<Option<Vec<_>>>()
    });
    let column_types = metadata
        .iter()
        .skip(offset)
        .map(|col| col.decl_type().map(str::to_owned))
        .collect();
    let mut rows = Vec::new();
    let mut identities = Vec::new();
    let mut truncated = false;
    let writes = !stmt.readonly();
    let rerun_sql = if table.is_none() && !writes {
        stmt.expanded_sql()
    } else {
        None
    };
    let mut cursor = stmt.query([])?;
    while let Some(row) = cursor.next()? {
        let overhead = columns
            .len()
            .saturating_mul(std::mem::size_of::<SqliteValue>())
            + 96;
        if rows.len() >= MAX_QUERY_RESULT_ROWS || *budget < overhead {
            truncated = true;
            // Final stepping reports deferred constraint errors for RETURNING.
            if writes {
                while cursor.next()?.is_some() {}
            }
            break;
        }
        *budget -= overhead;
        let id = if offset == 1 {
            Some(row.get::<_, i64>(0)?)
        } else {
            None
        };
        let mut cells = Vec::with_capacity(columns.len());
        for i in offset..columns.len() + offset {
            let val = row.get_ref(i)?;
            let bytes = match val {
                ValueRef::Text(b) | ValueRef::Blob(b) => b.len(),
                _ => 0,
            };
            // Keep room for page identities and placeholders even if the first rows are large.
            let reserve = reserved_rows
                .saturating_sub(rows.len() + 1)
                .saturating_mul(overhead);
            if bytes > budget.saturating_sub(reserve) || bytes > MAX_PREVIEW {
                cells.push(SqliteValue::Deferred {
                    bytes,
                    blob: matches!(val, ValueRef::Blob(_)),
                });
            } else {
                *budget -= bytes;
                cells.push(SqliteValue::read(val)?);
            }
        }
        let cells: Arc<[SqliteValue]> = cells.into();
        identities.push(
            table.and_then(|(t, v)| identity(t, v, cells.clone(), key_indices.as_deref(), id)),
        );
        rows.push(cells);
    }
    Ok(SqliteResultSet {
        rerun_sql,
        columns,
        column_types,
        rows,
        identities,
        total_rows,
        truncated,
        duration_ms: started.elapsed().as_secs_f64() * 1000.,
    })
}

impl SqliteDatabase {
    pub fn browse_table(&self, req: &SqliteTableBrowseRequest) -> Result<SqliteResultSet> {
        let start = Instant::now();
        let read = if self.in_transaction() {
            None
        } else {
            Some(self.conn().unchecked_transaction()?)
        };
        let structure = self.table_structure(&req.table)?;
        let version = self.data_version()?;
        let (sql, count) = req.select(structure.rowid_alias.as_deref(), true);
        let total = self.count(count, version)?;
        let limit = req.limit.clamp(1, MAX_QUERY_RESULT_ROWS);
        let data_sql = format!("{sql} LIMIT {limit} OFFSET {}", req.offset);
        let mut stmt = self.conn().prepare(&data_sql)?;
        let mut budget = MAX_RESULT_BYTES;
        let page = read_result(
            &mut stmt,
            Some((&structure, version)),
            Some(total),
            limit,
            &mut budget,
            start,
        )?;
        drop(stmt);
        if let Some(tx) = read {
            tx.commit()?;
        }
        Ok(page)
    }

    /// A user-requested re-run reads one value, not another entire result set.
    pub fn rerun_cell(&self, sql: &str, row: usize, column: usize) -> Result<SqliteValue> {
        let mut stmt = self.conn().prepare(sql)?;
        ensure!(
            stmt.readonly() && column < stmt.column_count(),
            "sqlite.work.readonly"
        );
        let mut rows = stmt.query([])?;
        for _ in 0..row {
            ensure!(rows.next()?.is_some(), "sqlite.work.conflict");
        }
        let value = rows
            .next()?
            .ok_or_else(|| anyhow::anyhow!("sqlite.work.conflict"))?
            .get_ref(column)?;
        Ok(SqliteValue::read(value)?)
    }

    pub fn execute_sql(&self, sql: &str) -> Result<SqliteQueryOutcome> {
        self.execute_script(sql, false)
    }

    pub fn execute_script(&self, sql: &str, pending: bool) -> Result<SqliteQueryOutcome> {
        let was_in_tx = self.in_transaction();
        if was_in_tx {
            self.invalidate();
        }
        let start = Instant::now();
        let mut batch = Batch::new(self.conn(), sql);
        let mut results = Vec::new();
        let mut count = 0;
        let mut budget = MAX_RESULT_BYTES;
        let before = self.conn().total_changes();
        let mut changed = false;
        loop {
            let number = count + 1;
            let mut stmt = match batch.next().with_context(|| format!("#{number}"))? {
                Some(stmt) => stmt,
                None => break,
            };
            count = number;
            let write = !stmt.readonly();
            if write {
                ensure!(
                    self.mode() != SqliteOpenMode::ReadOnly,
                    "sqlite.work.readonly"
                );
                ensure!(!pending, "sqlite.work.pending");
                self.invalidate();
                changed = true;
            }
            let result = if stmt.column_count() > 0 {
                ensure!(results.len() < 64, "sqlite.work.limit");
                read_result(&mut stmt, None, None, 0, &mut budget, start)
                    .map(|set| results.push(set))
            } else {
                stmt.execute([]).map(|_| ()).map_err(Into::into)
            };
            result.with_context(|| format!("#{number}"))?;
        }
        ensure!(count > 0, "sqlite.work.empty");
        changed |= was_in_tx != self.in_transaction();
        let rows_affected = self.conn().total_changes().saturating_sub(before) as usize;
        let duration_ms = start.elapsed().as_secs_f64() * 1000.;
        Ok(SqliteQueryOutcome {
            results,
            rows_affected,
            statements_executed: count,
            duration_ms,
            changed,
            message: format!("#{count} · Δ {rows_affected} · {duration_ms:.2} ms"),
        })
    }

    pub fn explain_query_plan(&self, sql: &str) -> Result<Vec<SqliteExplainRow>> {
        let mut stmt = self.conn().prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
        let plan = stmt.query_map([], |r| {
            Ok(SqliteExplainRow {
                id: r.get(0)?,
                parent: r.get(1)?,
                detail: r.get(3)?,
            })
        })?;
        Ok(plan.collect::<rusqlite::Result<_>>()?)
    }
}

/// SQLite understands trigger bodies, escaped delimiters and all identifier quotes.
/// Only the editor needs statement boundaries. Execution uses SQLite's prepare tail.
pub fn current_statement(sql: &str, caret: usize) -> &str {
    let mut start = 0;
    let mut last = "";
    for (at, _) in sql.match_indices(';') {
        let part = &sql[start..=at];
        let Ok(c) = std::ffi::CString::new(part) else {
            return "";
        };
        // SAFETY: c is NUL-terminated and alive throughout this synchronous call.
        if unsafe { rusqlite::ffi::sqlite3_complete(c.as_ptr()) } == 0 {
            continue;
        }
        if !part
            .trim_matches(|c: char| c.is_whitespace() || c == ';')
            .is_empty()
        {
            if caret <= at {
                return part;
            }
            last = part;
        }
        start = at + 1;
    }
    let tail = &sql[start..];
    if tail.trim().is_empty() { last } else { tail }
}
