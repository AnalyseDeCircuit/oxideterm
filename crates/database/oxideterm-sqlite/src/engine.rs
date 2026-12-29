// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::model::*;
use crate::query::quote_sqlite_ident;
use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

const DEFAULT_BUSY_TIMEOUT_MS: u64 = 5_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqliteOpenMode {
    ReadOnly,
    ReadWrite,
}

pub struct SqliteDatabase {
    path: PathBuf,
    mode: SqliteOpenMode,
    conn: Connection,
}

impl SqliteDatabase {
    pub fn open(path: impl AsRef<Path>, mode: SqliteOpenMode) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let flags = match mode {
            SqliteOpenMode::ReadOnly => {
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX
            }
            SqliteOpenMode::ReadWrite => {
                OpenFlags::SQLITE_OPEN_READ_WRITE
                    | OpenFlags::SQLITE_OPEN_CREATE
                    | OpenFlags::SQLITE_OPEN_NO_MUTEX
            }
        };
        let conn = Connection::open_with_flags(&path, flags)
            .with_context(|| format!("Failed to open SQLite database {}", path.display()))?;
        conn.busy_timeout(Duration::from_millis(DEFAULT_BUSY_TIMEOUT_MS))?;
        if mode == SqliteOpenMode::ReadOnly {
            let _ = conn.pragma_update(None, "query_only", true);
        }
        Ok(Self { path, mode, conn })
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.busy_timeout(Duration::from_millis(DEFAULT_BUSY_TIMEOUT_MS))?;
        Ok(Self {
            path: PathBuf::from(":memory:"),
            mode: SqliteOpenMode::ReadWrite,
            conn,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn mode(&self) -> SqliteOpenMode {
        self.mode
    }

    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    pub(crate) fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    pub fn reopen_mode(&mut self, mode: SqliteOpenMode) -> Result<()> {
        if self.path.as_os_str() == ":memory:" {
            self.mode = mode;
            let _ = self
                .conn
                .pragma_update(None, "query_only", mode == SqliteOpenMode::ReadOnly);
            return Ok(());
        }
        let reopened = Self::open(&self.path, mode)?;
        *self = reopened;
        Ok(())
    }

    pub fn pragma_info(&self) -> Result<SqlitePragmaInfo> {
        let file_size_bytes = std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        let sqlite_version: String = self
            .conn
            .query_row("SELECT sqlite_version()", [], |r| r.get(0))
            .unwrap_or_else(|_| "unknown".into());
        let journal_mode: String = self
            .conn
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .unwrap_or_else(|_| "delete".into());
        let foreign_keys: i64 = self
            .conn
            .pragma_query_value(None, "foreign_keys", |r| r.get(0))
            .unwrap_or(0);
        let page_size: i64 = self
            .conn
            .pragma_query_value(None, "page_size", |r| r.get(0))
            .unwrap_or(4096);
        let page_count: i64 = self
            .conn
            .pragma_query_value(None, "page_count", |r| r.get(0))
            .unwrap_or(0);
        let encoding: String = self
            .conn
            .pragma_query_value(None, "encoding", |r| r.get(0))
            .unwrap_or_else(|_| "UTF-8".into());
        let schema_version: i64 = self
            .conn
            .pragma_query_value(None, "schema_version", |r| r.get(0))
            .unwrap_or(0);
        let busy_timeout_ms: i64 = self
            .conn
            .pragma_query_value(None, "busy_timeout", |r| r.get(0))
            .unwrap_or(DEFAULT_BUSY_TIMEOUT_MS as i64);
        Ok(SqlitePragmaInfo {
            path: self.path.clone(),
            file_size_bytes,
            sqlite_version,
            journal_mode,
            foreign_keys: foreign_keys != 0,
            page_size,
            page_count,
            encoding,
            schema_version,
            busy_timeout_ms,
        })
    }

    pub fn integrity_check(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare("PRAGMA integrity_check")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn vacuum(&mut self) -> Result<()> {
        if self.mode == SqliteOpenMode::ReadOnly {
            anyhow::bail!("Database is open in read-only mode");
        }
        self.conn.execute_batch("VACUUM")?;
        Ok(())
    }

    pub fn analyze(&mut self) -> Result<()> {
        if self.mode == SqliteOpenMode::ReadOnly {
            anyhow::bail!("Database is open in read-only mode");
        }
        self.conn.execute_batch("ANALYZE")?;
        Ok(())
    }

    pub fn load_schema(&self) -> Result<SqliteSchemaOverview> {
        let mut overview = SqliteSchemaOverview::default();
        let mut stmt = self.conn.prepare(
            "SELECT type, name, tbl_name, sql FROM sqlite_master \
             WHERE name NOT LIKE 'sqlite_%' \
             ORDER BY LOWER(name) ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })?;
        for item in rows {
            let (kind_str, name, table_name, ddl) = item?;
            match kind_str.as_str() {
                "table" => {
                    let columns = self.load_columns(&name).unwrap_or_default();
                    let row_count = self.quick_row_count(&name).ok();
                    overview.tables.push(SqliteObjectEntry {
                        kind: SqliteObjectKind::Table,
                        name,
                        table_name,
                        row_count,
                        columns,
                        ddl,
                    });
                }
                "view" => {
                    let columns = self.load_columns(&name).unwrap_or_default();
                    overview.views.push(SqliteObjectEntry {
                        kind: SqliteObjectKind::View,
                        name,
                        table_name,
                        row_count: None,
                        columns,
                        ddl,
                    });
                }
                "index" => overview.indexes.push(SqliteObjectEntry {
                    kind: SqliteObjectKind::Index,
                    name,
                    table_name,
                    row_count: None,
                    columns: Vec::new(),
                    ddl,
                }),
                "trigger" => overview.triggers.push(SqliteObjectEntry {
                    kind: SqliteObjectKind::Trigger,
                    name,
                    table_name,
                    row_count: None,
                    columns: Vec::new(),
                    ddl,
                }),
                _ => {}
            }
        }
        Ok(overview)
    }

    pub fn table_structure(&self, name: &str) -> Result<SqliteTableStructure> {
        let (kind_str, ddl): (String, String) = self
            .conn
            .query_row(
                "SELECT type, COALESCE(sql, '') FROM sqlite_master WHERE name = ?1 AND type IN ('table', 'view')",
                [name],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .with_context(|| format!("Table or view \"{name}\" not found"))?;
        let is_view = kind_str == "view";
        let columns = self.load_columns(name)?;
        let foreign_keys = if is_view {
            Vec::new()
        } else {
            self.load_foreign_keys(name).unwrap_or_default()
        };
        let indexes = if is_view {
            Vec::new()
        } else {
            self.load_indexes(name).unwrap_or_default()
        };
        let has_rowid = !is_view && self.table_has_rowid(name);
        let row_count = self.quick_row_count(name).unwrap_or(0);
        Ok(SqliteTableStructure {
            name: name.to_string(),
            is_view,
            has_rowid,
            row_count,
            columns,
            indexes,
            foreign_keys,
            ddl,
        })
    }

    pub(crate) fn table_has_rowid(&self, table: &str) -> bool {
        let quoted = quote_sqlite_ident(table);
        let sql = format!("SELECT _rowid_ FROM {quoted} LIMIT 0");
        self.conn.prepare(&sql).is_ok()
    }

    fn quick_row_count(&self, table: &str) -> Result<u64> {
        let quoted = quote_sqlite_ident(table);
        let sql = format!("SELECT COUNT(*) FROM {quoted}");
        let count: i64 = self.conn.query_row(&sql, [], |r| r.get(0))?;
        Ok(count.max(0) as u64)
    }

    fn load_columns(&self, table: &str) -> Result<Vec<SqliteColumnInfo>> {
        let fk_map: HashMap<String, String> = self
            .load_foreign_keys(table)
            .unwrap_or_default()
            .into_iter()
            .map(|fk| (fk.from_column, format!("{}.{}", fk.to_table, fk.to_column)))
            .collect();
        let quoted = quote_sqlite_ident(table);
        let sql = format!("PRAGMA table_info({quoted})");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], |row| {
            let name: String = row.get(1)?;
            Ok(SqliteColumnInfo {
                cid: row.get(0)?,
                foreign_key: fk_map.get(&name).cloned(),
                name,
                data_type: row.get::<_, String>(2).unwrap_or_default(),
                not_null: row.get::<_, i64>(3).unwrap_or(0) != 0,
                default_value: row.get(4)?,
                primary_key: row.get::<_, i64>(5).unwrap_or(0),
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    fn load_foreign_keys(&self, table: &str) -> Result<Vec<SqliteForeignKeyInfo>> {
        let quoted = quote_sqlite_ident(table);
        let sql = format!("PRAGMA foreign_key_list({quoted})");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], |row| {
            Ok(SqliteForeignKeyInfo {
                id: row.get(0)?,
                to_table: row.get(2)?,
                from_column: row.get(3)?,
                to_column: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                on_update: row.get(5)?,
                on_delete: row.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    fn load_indexes(&self, table: &str) -> Result<Vec<SqliteIndexInfo>> {
        let quoted = quote_sqlite_ident(table);
        let sql = format!("PRAGMA index_list({quoted})");
        let mut stmt = self.conn.prepare(&sql)?;
        let raw_indexes: Vec<(String, bool, String, bool)> = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2).unwrap_or(0) != 0,
                    row.get::<_, String>(3).unwrap_or_default(),
                    row.get::<_, i64>(4).unwrap_or(0) != 0,
                ))
            })?
            .collect::<std::result::Result<_, _>>()?;

        let mut out = Vec::with_capacity(raw_indexes.len());
        for (index_name, unique, origin, partial) in raw_indexes {
            let quoted_idx = quote_sqlite_ident(&index_name);
            let col_sql = format!("PRAGMA index_info({quoted_idx})");
            let columns = self
                .conn
                .prepare(&col_sql)
                .and_then(|mut col_stmt| {
                    col_stmt
                        .query_map([], |r| r.get::<_, Option<String>>(2))?
                        .map(|r| r.map(|opt| opt.unwrap_or_else(|| "<expr>".into())))
                        .collect::<std::result::Result<Vec<_>, _>>()
                })
                .unwrap_or_default();
            let ddl: Option<String> = self
                .conn
                .query_row(
                    "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = ?1",
                    [&index_name],
                    |r| r.get(0),
                )
                .ok()
                .flatten();
            out.push(SqliteIndexInfo {
                name: index_name,
                unique,
                origin,
                columns,
                partial,
                ddl,
            });
        }
        Ok(out)
    }
}
