// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::engine::{SqliteDatabase, SqliteOpenMode};
use crate::model::*;
use anyhow::{Result, bail};
use std::time::Instant;

const MAX_QUERY_RESULT_ROWS: usize = 5_000;

pub fn quote_sqlite_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Best-effort preflight classifier used only to surface a clear UI message before
/// SQLite's own `SQLITE_OPEN_READ_ONLY` / `PRAGMA query_only = ON` rejects writes.
pub fn is_write_statement(sql: &str) -> bool {
    let trimmed = strip_leading_sql_comments(sql);
    let first_word = trimmed
        .split(|ch: char| ch.is_whitespace() || ch == '(' || ch == ';')
        .next()
        .unwrap_or("")
        .to_ascii_uppercase();
    matches!(
        first_word.as_str(),
        "INSERT"
            | "UPDATE"
            | "DELETE"
            | "REPLACE"
            | "CREATE"
            | "DROP"
            | "ALTER"
            | "VACUUM"
            | "REINDEX"
            | "ATTACH"
            | "DETACH"
    )
}

fn strip_leading_sql_comments(mut sql: &str) -> &str {
    loop {
        sql = sql.trim_start();
        if let Some(rest) = sql.strip_prefix("--") {
            sql = rest.split_once('\n').map_or("", |(_, tail)| tail);
            continue;
        }
        if let Some(rest) = sql.strip_prefix("/*") {
            sql = rest.split_once("*/").map_or("", |(_, tail)| tail);
            continue;
        }
        return sql;
    }
}

impl SqliteDatabase {
    pub fn browse_table(&self, request: &SqliteTableBrowseRequest) -> Result<SqliteResultSet> {
        let start = Instant::now();
        let quoted_table = quote_sqlite_ident(&request.table);
        let has_rowid = self.table_has_rowid(&request.table);
        let where_sql = request
            .where_clause
            .as_deref()
            .map(str::trim)
            .filter(|w| !w.is_empty())
            .map(|w| format!(" WHERE {w}"))
            .unwrap_or_default();

        let count_sql = format!("SELECT COUNT(*) FROM {quoted_table}{where_sql}");
        let total_rows: u64 = self
            .conn()
            .query_row(&count_sql, [], |r| r.get::<_, i64>(0))
            .map(|n| n.max(0) as u64)?;

        let order_sql = request
            .sort_column
            .as_deref()
            .map(str::trim)
            .filter(|col| !col.is_empty())
            .map(|col| {
                let dir = match request.sort_direction {
                    SqliteSortDirection::Asc => "ASC",
                    SqliteSortDirection::Desc => "DESC",
                };
                format!(" ORDER BY {} {dir}", quote_sqlite_ident(col))
            })
            .unwrap_or_default();

        let limit = request.limit.clamp(1, MAX_QUERY_RESULT_ROWS);
        let select_cols = if has_rowid { "_rowid_, *" } else { "*" };
        let data_sql = format!(
            "SELECT {select_cols} FROM {quoted_table}{where_sql}{order_sql} LIMIT ?1 OFFSET ?2"
        );
        let mut stmt = self.conn().prepare(&data_sql)?;
        let col_offset = usize::from(has_rowid);
        let total_cols = stmt.column_count();
        let columns: Vec<String> = (col_offset..total_cols)
            .map(|i| stmt.column_name(i).unwrap_or("").to_string())
            .collect();
        let column_types: Vec<Option<String>> = (col_offset..total_cols)
            .map(|i| {
                stmt.columns()
                    .get(i)
                    .and_then(|c| c.decl_type().map(str::to_string))
            })
            .collect();

        let mut rows = Vec::new();
        let mut rowids = Vec::new();
        let mut raw_rows = stmt.query([limit as i64, request.offset as i64])?;
        while let Some(row) = raw_rows.next()? {
            let rowid = if has_rowid {
                row.get::<_, i64>(0).ok()
            } else {
                None
            };
            let mut cells = Vec::with_capacity(columns.len());
            for idx in col_offset..total_cols {
                cells.push(SqliteValue::from_value_ref(row.get_ref(idx)?));
            }
            rowids.push(rowid);
            rows.push(cells);
        }

        Ok(SqliteResultSet {
            columns,
            column_types,
            rows,
            rowids,
            total_rows: Some(total_rows),
            duration_ms: start.elapsed().as_secs_f64() * 1000.0,
            truncated: false,
        })
    }

    pub fn execute_sql(&self, sql: &str) -> Result<SqliteQueryOutcome> {
        let trimmed = sql.trim();
        if trimmed.is_empty() {
            bail!("SQL query is empty");
        }
        if self.mode() == SqliteOpenMode::ReadOnly && is_write_statement(trimmed) {
            bail!("Database is open in read-only mode; switch to read-write to execute mutations");
        }

        let start = Instant::now();
        let statements = split_sql_statements(trimmed);
        if statements.is_empty() {
            bail!("SQL query is empty");
        }

        let mut last_result_set = None;
        let mut total_changes = 0usize;
        for statement in &statements {
            if self.mode() == SqliteOpenMode::ReadOnly && is_write_statement(statement) {
                bail!(
                    "Database is open in read-only mode; switch to read-write to execute mutations"
                );
            }
            let mut stmt = self.conn().prepare(statement)?;
            let col_count = stmt.column_count();
            if col_count > 0 {
                let columns: Vec<String> = (0..col_count)
                    .map(|i| stmt.column_name(i).unwrap_or("").to_string())
                    .collect();
                let column_types: Vec<Option<String>> = (0..col_count)
                    .map(|i| {
                        stmt.columns()
                            .get(i)
                            .and_then(|c| c.decl_type().map(str::to_string))
                    })
                    .collect();
                let mut rows = Vec::new();
                let mut truncated = false;
                let mut raw_rows = stmt.query([])?;
                while let Some(row) = raw_rows.next()? {
                    if rows.len() >= MAX_QUERY_RESULT_ROWS {
                        truncated = true;
                        break;
                    }
                    let mut cells = Vec::with_capacity(col_count);
                    for i in 0..col_count {
                        cells.push(SqliteValue::from_value_ref(row.get_ref(i)?));
                    }
                    rows.push(cells);
                }
                let rowids = vec![None; rows.len()];
                last_result_set = Some(SqliteResultSet {
                    columns,
                    column_types,
                    rows,
                    rowids,
                    total_rows: None,
                    duration_ms: start.elapsed().as_secs_f64() * 1000.0,
                    truncated,
                });
            } else {
                total_changes += stmt.execute([])?;
            }
        }

        let duration_ms = start.elapsed().as_secs_f64() * 1000.0;
        let message = if let Some(ref set) = last_result_set {
            if set.truncated {
                format!(
                    "{} rows returned (truncated at {MAX_QUERY_RESULT_ROWS}) in {duration_ms:.2} ms",
                    set.rows.len()
                )
            } else {
                format!("{} rows returned in {duration_ms:.2} ms", set.rows.len())
            }
        } else {
            format!(
                "{} statement(s) executed, {total_changes} row(s) affected in {duration_ms:.2} ms",
                statements.len()
            )
        };

        Ok(SqliteQueryOutcome {
            result_set: last_result_set,
            rows_affected: total_changes,
            statements_executed: statements.len(),
            duration_ms,
            message,
        })
    }

    pub fn explain_query_plan(&self, sql: &str) -> Result<Vec<SqliteExplainRow>> {
        let trimmed = sql.trim();
        if trimmed.is_empty() {
            bail!("SQL query is empty");
        }
        let first = split_sql_statements(trimmed)
            .into_iter()
            .next()
            .unwrap_or_else(|| trimmed.to_string());
        let explain_sql = format!("EXPLAIN QUERY PLAN {first}");
        let mut stmt = self.conn().prepare(&explain_sql)?;
        let rows = stmt.query_map([], |row| {
            Ok(SqliteExplainRow {
                id: row.get(0)?,
                parent: row.get(1)?,
                detail: row.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }
}

/// Splits a SQL script into individual statements while respecting quoted literals,
/// double-quoted identifiers, line comments (`--`), and block comments (`/* ... */`).
pub(crate) fn split_sql_statements(sql: &str) -> Vec<String> {
    let mut statements = Vec::new();
    let mut current = String::new();
    let mut chars = sql.chars().peekable();
    let mut in_single = false;
    let mut in_double = false;
    let mut in_line_comment = false;
    let mut in_block_comment = false;

    while let Some(ch) = chars.next() {
        if in_line_comment {
            current.push(ch);
            if ch == '\n' {
                in_line_comment = false;
            }
            continue;
        }
        if in_block_comment {
            current.push(ch);
            if ch == '*' && chars.peek() == Some(&'/') {
                current.push(chars.next().unwrap());
                in_block_comment = false;
            }
            continue;
        }
        if in_single {
            current.push(ch);
            if ch == '\'' {
                if chars.peek() == Some(&'\'') {
                    current.push(chars.next().unwrap());
                } else {
                    in_single = false;
                }
            }
            continue;
        }
        if in_double {
            current.push(ch);
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    current.push(chars.next().unwrap());
                } else {
                    in_double = false;
                }
            }
            continue;
        }
        if ch == '-' && chars.peek() == Some(&'-') {
            current.push(ch);
            current.push(chars.next().unwrap());
            in_line_comment = true;
            continue;
        }
        if ch == '/' && chars.peek() == Some(&'*') {
            current.push(ch);
            current.push(chars.next().unwrap());
            in_block_comment = true;
            continue;
        }
        if ch == '\'' {
            in_single = true;
            current.push(ch);
            continue;
        }
        if ch == '"' {
            in_double = true;
            current.push(ch);
            continue;
        }
        if ch == ';' {
            let trimmed = strip_leading_sql_comments(&current).trim();
            if !trimmed.is_empty() {
                statements.push(current.trim().to_string());
            }
            current.clear();
            continue;
        }
        current.push(ch);
    }

    let trimmed = strip_leading_sql_comments(&current).trim();
    if !trimmed.is_empty() {
        statements.push(current.trim().to_string());
    }
    statements
}
