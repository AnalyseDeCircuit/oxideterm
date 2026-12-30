// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::model::*;
use crate::query::quote_sqlite_ident;
use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{cell::RefCell, sync::Arc};

#[derive(Default)]
struct MetadataCache {
    version: i64,
    schema: Option<Arc<SqliteSchemaOverview>>,
    stats: Option<((i64, u64), Vec<crate::TableStorageStat>)>,
    catalog: Option<SchemaIndex>,
    structures: HashMap<String, Arc<SqliteTableStructure>>,
    count: Option<(String, (i64, u64), u64)>,
}

#[derive(Default)]
struct SchemaIndex {
    tables: HashMap<String, (bool, bool, String)>,
    index_ddl: HashMap<String, String>,
}

const DEFAULT_BUSY_TIMEOUT_MS: u64 = 5_000;
pub const SQLITE_HEADER_MAGIC: &[u8; 16] = b"SQLite format 3\0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqlitePathValidationError {
    IsDirectory,
    NotFound,
    NotSqliteFile,
}

impl std::fmt::Display for SqlitePathValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::IsDirectory => write!(
                f,
                "Selected path is a directory, not a SQLite database file"
            ),
            Self::NotFound => write!(f, "SQLite database file does not exist"),
            Self::NotSqliteFile => write!(f, "File is not a valid SQLite 3 database"),
        }
    }
}

impl std::error::Error for SqlitePathValidationError {}

/// Validates a local SQLite database path by filesystem type and 16-byte header
/// magic instead of filename extension so extensionless SQLite databases (e.g.
/// browser `History` or `Cookies`) work while directories and non-SQLite files
/// are rejected upfront.
pub fn validate_sqlite_file_path(
    path: &Path,
    mode: SqliteOpenMode,
) -> std::result::Result<(), SqlitePathValidationError> {
    let meta = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return match mode {
                SqliteOpenMode::ReadOnly => Err(SqlitePathValidationError::NotFound),
                SqliteOpenMode::ReadWrite => Ok(()),
            };
        }
        Err(_) => return Err(SqlitePathValidationError::NotFound),
    };
    if meta.is_dir() {
        return Err(SqlitePathValidationError::IsDirectory);
    }
    if meta.len() == 0 {
        return Ok(());
    }
    if meta.len() < SQLITE_HEADER_MAGIC.len() as u64 {
        return Err(SqlitePathValidationError::NotSqliteFile);
    }
    let mut header = [0u8; 16];
    let mut file = std::fs::File::open(path).map_err(|_| SqlitePathValidationError::NotFound)?;
    file.read_exact(&mut header)
        .map_err(|_| SqlitePathValidationError::NotSqliteFile)?;
    if &header != SQLITE_HEADER_MAGIC {
        return Err(SqlitePathValidationError::NotSqliteFile);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqliteOpenMode {
    ReadOnly,
    ReadWrite,
}

pub struct SqliteDatabase {
    path: PathBuf,
    mode: SqliteOpenMode,
    conn: Connection,
    cache: RefCell<MetadataCache>,
    pub(crate) snapshot: bool,
    pub(crate) cancel: Arc<std::sync::atomic::AtomicBool>,
}

impl SqliteDatabase {
    /// Only an explicit creation request may materialize a missing file.
    pub fn create(path: &Path) -> Result<Self> {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        drop(file);
        let db = Self::open(path, SqliteOpenMode::ReadWrite)?;
        db.conn
            .execute_batch("BEGIN IMMEDIATE; PRAGMA user_version=0; COMMIT;")?;
        Ok(db)
    }

    fn restrict_read_only(conn: &Connection) {
        use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
        conn.authorizer(Some(|ctx: AuthContext<'_>| match ctx.action {
            AuthAction::Attach { .. } => Authorization::Deny,
            AuthAction::Pragma {
                pragma_name,
                pragma_value: Some(_),
            } if pragma_name.eq_ignore_ascii_case("query_only") => Authorization::Deny,
            _ => Authorization::Allow,
        }));
    }

    pub fn open(path: impl AsRef<Path>, mode: SqliteOpenMode) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        if path.as_os_str() != ":memory:" {
            validate_sqlite_file_path(&path, SqliteOpenMode::ReadOnly)
                .with_context(|| format!("Invalid SQLite database {}", path.display()))?;
        }
        let flags = match mode {
            SqliteOpenMode::ReadOnly => {
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX
            }
            SqliteOpenMode::ReadWrite => {
                OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX
            }
        };
        let conn = Connection::open_with_flags(&path, flags)
            .with_context(|| format!("Failed to open SQLite database {}", path.display()))?;
        conn.busy_timeout(Duration::from_millis(DEFAULT_BUSY_TIMEOUT_MS))?;
        if mode == SqliteOpenMode::ReadOnly {
            conn.pragma_update(None, "query_only", true)?;
            Self::restrict_read_only(&conn);
        }
        conn.set_limit(
            rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH,
            crate::query::MAX_VALUE_BYTES as i32,
        )?;
        Ok(Self {
            path,
            mode,
            conn,
            snapshot: false,
            cancel: Default::default(),
            cache: Default::default(),
        })
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.set_limit(
            rusqlite::limits::Limit::SQLITE_LIMIT_LENGTH,
            crate::query::MAX_VALUE_BYTES as i32,
        )?;
        conn.busy_timeout(Duration::from_millis(DEFAULT_BUSY_TIMEOUT_MS))?;
        Ok(Self {
            path: PathBuf::from(":memory:"),
            mode: SqliteOpenMode::ReadWrite,
            conn,
            snapshot: false,
            cancel: Default::default(),
            cache: Default::default(),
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
        anyhow::ensure!(!self.snapshot, "sqlite.work.readonly");
        anyhow::ensure!(self.conn.is_autocommit(), "sqlite.work.finish_tx");
        if self.path.as_os_str() == ":memory:" {
            self.conn.authorizer(
                None::<fn(rusqlite::hooks::AuthContext<'_>) -> rusqlite::hooks::Authorization>,
            );
            self.conn
                .pragma_update(None, "query_only", mode == SqliteOpenMode::ReadOnly)?;
            if mode == SqliteOpenMode::ReadOnly {
                Self::restrict_read_only(&self.conn);
            }
            self.mode = mode;
            return Ok(());
        }
        let reopened = Self::open(&self.path, mode)?;
        *self = reopened;
        Ok(())
    }

    pub fn pragma_info(&self) -> Result<SqlitePragmaInfo> {
        let file_size_bytes = if self.path.as_os_str() == ":memory:" {
            0
        } else {
            std::fs::metadata(&self.path)?.len()
        };
        let sqlite_version: String = self
            .conn
            .query_row("SELECT sqlite_version()", [], |r| r.get(0))?;
        let journal_mode: String = self
            .conn
            .pragma_query_value(None, "journal_mode", |r| r.get(0))?;
        let foreign_keys: i64 = self
            .conn
            .pragma_query_value(None, "foreign_keys", |r| r.get(0))?;
        let page_size: i64 = self
            .conn
            .pragma_query_value(None, "page_size", |r| r.get(0))?;
        let page_count: i64 = self
            .conn
            .pragma_query_value(None, "page_count", |r| r.get(0))?;
        let encoding: String = self
            .conn
            .pragma_query_value(None, "encoding", |r| r.get(0))?;
        let schema_version: i64 = self
            .conn
            .pragma_query_value(None, "schema_version", |r| r.get(0))?;
        let busy_timeout_ms: i64 = self
            .conn
            .pragma_query_value(None, "busy_timeout", |r| r.get(0))?;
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
            anyhow::bail!("sqlite.work.readonly");
        }
        anyhow::ensure!(!self.in_transaction(), "sqlite.work.finish_tx");
        self.conn.execute_batch("VACUUM")?;
        self.invalidate();
        Ok(())
    }

    pub fn analyze(&mut self) -> Result<()> {
        if self.mode == SqliteOpenMode::ReadOnly {
            anyhow::bail!("sqlite.work.readonly");
        }
        anyhow::ensure!(!self.in_transaction(), "sqlite.work.finish_tx");
        self.conn.execute_batch("ANALYZE")?;
        self.invalidate();
        Ok(())
    }

    pub fn load_schema(&self) -> Result<SqliteSchemaOverview> {
        let mut catalog = self.load_catalog()?;
        for entry in catalog.tables.iter_mut().chain(&mut catalog.views) {
            entry.columns = self.load_columns(&entry.name, &[])?;
        }
        Ok(catalog)
    }

    pub fn load_catalog(&self) -> Result<SqliteSchemaOverview> {
        let mut overview = SqliteSchemaOverview::default();
        let mut stmt = self.conn.prepare(
            "SELECT type, name, tbl_name, sql FROM main.sqlite_master \
             WHERE name NOT GLOB 'sqlite_*' \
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
                    let columns = Vec::new();
                    let row_count = None;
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
                    let columns = Vec::new();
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

    pub fn in_transaction(&self) -> bool {
        !self.conn.is_autocommit()
    }

    pub(crate) fn data_version(&self) -> Result<(i64, u64)> {
        Ok((
            self.conn
                .query_row("PRAGMA main.data_version", [], |r| r.get(0))?,
            self.conn.total_changes(),
        ))
    }

    pub fn invalidate(&self) {
        *self.cache.borrow_mut() = MetadataCache::default();
    }

    pub(crate) fn count(&self, sql: String, version: (i64, u64)) -> Result<u64> {
        if let Some((previous, stamp, count)) = &self.cache.borrow().count
            && previous == &sql
            && version == *stamp
        {
            return Ok(*count);
        }
        let count = self.conn.query_row(&sql, [], |row| row.get(0))?;
        self.cache.borrow_mut().count = Some((sql, version, count));
        Ok(count)
    }

    // Compute the exact totals in a single snapshot. A diagnostics refresh
    // doesn't need column defaults, FK details or every index's DDL.
    pub(crate) fn diagnostic_stats(
        &self,
        tables: &[SqliteObjectEntry],
        cacheable: bool,
    ) -> Result<Vec<crate::TableStorageStat>> {
        self.sync_schema_version()?;
        let version = self.data_version()?;
        if cacheable
            && let Some((stamp, stats)) = &self.cache.borrow().stats
            && *stamp == version
        {
            return Ok(stats.clone());
        }
        let mut metadata = HashMap::new();
        let mut stmt = self.conn.prepare(
            "SELECT p.name, p.ncol, CASE WHEN p.type = 'table' THEN \
             (SELECT count(*) FROM pragma_index_list(p.name, 'main')) ELSE 0 END, p.type \
             FROM pragma_table_list AS p WHERE p.schema = 'main'",
        )?;
        let mut has_virtual = false;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            has_virtual |= row.get_ref(3)?.as_str()? == "virtual";
            metadata.insert(
                row.get::<_, String>(0)?,
                (row.get::<_, usize>(1)?, row.get::<_, usize>(2)?),
            );
        }
        let mut stats = Vec::with_capacity(tables.len());
        for chunk in tables.chunks(32) {
            anyhow::ensure!(
                !self.cancel.load(std::sync::atomic::Ordering::Acquire),
                "sqlite.work.stopped"
            );
            let sql = chunk
                .iter()
                .map(|t| {
                    format!(
                        "(SELECT count(*) FROM {})",
                        crate::query::qualified(&t.name)
                    )
                })
                .collect::<Vec<_>>()
                .join(",");
            let mut counts = self.conn.prepare(&format!("SELECT {sql}"))?;
            let mut rows = counts.query([])?;
            let row = rows.next()?.context("sqlite.work.conflict")?;
            for (i, entry) in chunk.iter().enumerate() {
                let &(column_count, index_count) =
                    metadata.get(&entry.name).context("sqlite.work.conflict")?;
                stats.push(crate::TableStorageStat {
                    name: entry.name.clone(),
                    row_count: row.get(i)?,
                    column_count,
                    index_count,
                });
            }
        }
        // A virtual table may reflect data outside this database's version counter.
        if cacheable && !has_virtual {
            self.cache.borrow_mut().stats = Some((version, stats.clone()));
        }
        Ok(stats)
    }

    pub fn schema_snapshot(&self) -> Result<Arc<SqliteSchemaOverview>> {
        let tx = self
            .conn
            .is_autocommit()
            .then(|| self.conn.unchecked_transaction())
            .transpose()?;
        self.sync_schema_version()?;
        if tx.is_some()
            && let Some(schema) = &self.cache.borrow().schema
        {
            return Ok(schema.clone());
        }
        let mut catalog = self.load_catalog()?;
        for entry in catalog.tables.iter_mut().chain(&mut catalog.views) {
            let info = self.cache.borrow().structures.get(&entry.name).cloned();
            entry.columns = if let Some(info) = info {
                let mut columns = info.columns.clone();
                for col in &mut columns {
                    col.foreign_key = None;
                }
                columns
            } else {
                self.load_columns(&entry.name, &[])?
            };
        }
        let schema = Arc::new(catalog);
        if let Some(tx) = tx {
            tx.commit()?;
            self.cache.borrow_mut().schema = Some(schema.clone());
        }
        Ok(schema)
    }
    fn sync_schema_version(&self) -> Result<i64> {
        let schema_version = self
            .conn
            .query_row("PRAGMA main.schema_version", [], |r| r.get::<_, i64>(0))?;
        {
            let mut cache = self.cache.borrow_mut();
            if cache.version != schema_version {
                *cache = MetadataCache {
                    version: schema_version,
                    ..Default::default()
                };
            }
        }
        Ok(schema_version)
    }
    pub fn table_structure(&self, name: &str) -> Result<Arc<SqliteTableStructure>> {
        let schema_version = self.sync_schema_version()?;
        {
            let cache = self.cache.borrow();
            if let Some(found) = cache.structures.get(name) {
                return Ok(found.clone());
            }
        }
        if self.cache.borrow().catalog.is_none() {
            // Joining the table-valued pragma once per name enumerates the whole
            // schema each time. Build both indexes in a single read snapshot.
            let snapshot = self
                .conn
                .is_autocommit()
                .then(|| self.conn.unchecked_transaction())
                .transpose()?;
            let mut catalog = SchemaIndex::default();
            let mut objects = self.conn.prepare("SELECT type,name,sql FROM main.sqlite_schema WHERE type IN ('table','view','index')")?;
            let mut rows = objects.query([])?;
            while let Some(row) = rows.next()? {
                let kind: String = row.get(0)?;
                let name: String = row.get(1)?;
                let sql: Option<String> = row.get(2)?;
                if kind == "index" {
                    if let Some(sql) = sql {
                        catalog.index_ddl.insert(name, sql);
                    }
                } else {
                    catalog
                        .tables
                        .insert(name, (kind == "view", false, sql.unwrap_or_default()));
                }
            }
            let mut tables = self
                .conn
                .prepare("SELECT name,type,wr FROM pragma_table_list WHERE schema='main'")?;
            let mut rows = tables.query([])?;
            while let Some(row) = rows.next()? {
                if let Some(entry) = catalog.tables.get_mut(&row.get::<_, String>(0)?) {
                    entry.0 = row.get::<_, String>(1)? != "table";
                    entry.1 = row.get(2)?;
                }
            }
            self.cache.borrow_mut().catalog = Some(catalog);
            drop(snapshot);
        }
        let (is_view, without_rowid, ddl) = self
            .cache
            .borrow()
            .catalog
            .as_ref()
            .and_then(|c| c.tables.get(name))
            .cloned()
            .ok_or(rusqlite::Error::QueryReturnedNoRows)?;
        let foreign_keys = if is_view {
            Vec::new()
        } else {
            self.load_foreign_keys(name)?
        };
        let indexes = if is_view {
            Vec::new()
        } else {
            self.load_indexes(name)?
        };
        let columns = self.load_columns(name, &foreign_keys)?;
        let mut primary: Vec<_> = columns
            .iter()
            .filter(|c| c.primary_key > 0 && !is_view)
            .collect();
        primary.sort_by_key(|c| c.primary_key);
        let key_columns = primary.into_iter().map(|c| c.name.clone()).collect();
        // SQLite resolves a declared column before the corresponding hidden alias.
        let rowid_alias = (!is_view && !without_rowid)
            .then(|| {
                ["_rowid_", "rowid", "oid"]
                    .into_iter()
                    .find(|alias| !columns.iter().any(|c| c.name.eq_ignore_ascii_case(alias)))
                    .map(str::to_owned)
            })
            .flatten();
        let info = Arc::new(SqliteTableStructure {
            name: name.to_owned(),
            is_view,
            columns,
            indexes,
            foreign_keys,
            ddl,
            rowid_alias,
            key_columns,
            schema_version,
        });
        self.cache
            .borrow_mut()
            .structures
            .insert(name.to_owned(), info.clone());
        Ok(info)
    }

    fn load_columns(
        &self,
        table: &str,
        foreign_keys: &[SqliteForeignKeyInfo],
    ) -> Result<Vec<SqliteColumnInfo>> {
        let fk_map: HashMap<_, _> = foreign_keys
            .iter()
            .map(|fk| (&fk.from_column, format!("{}.{}", fk.to_table, fk.to_column)))
            .collect();
        let quoted = quote_sqlite_ident(table);
        let sql = format!("PRAGMA main.table_xinfo({quoted})");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], |row| {
            let name: String = row.get(1)?;
            Ok(SqliteColumnInfo {
                cid: row.get(0)?,
                foreign_key: fk_map.get(&name).cloned(),
                name,
                data_type: row.get(2)?,
                not_null: row.get::<_, i64>(3)? != 0,
                default_value: row.get(4)?,
                primary_key: row.get(5)?,
                generated: row.get::<_, i64>(6)? != 0,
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
        let sql = format!("PRAGMA main.foreign_key_list({quoted})");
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
        let sql = format!("PRAGMA main.index_list({quoted})");
        let mut stmt = self.conn.prepare(&sql)?;
        let raw_indexes: Vec<(String, bool, String, bool)> = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)? != 0,
                    row.get(3)?,
                    row.get::<_, i64>(4)? != 0,
                ))
            })?
            .collect::<std::result::Result<_, _>>()?;

        let mut out = Vec::with_capacity(raw_indexes.len());
        for (index_name, unique, origin, partial) in raw_indexes {
            let quoted_idx = quote_sqlite_ident(&index_name);
            let col_sql = format!("PRAGMA main.index_info({quoted_idx})");
            let columns = self.conn.prepare(&col_sql).and_then(|mut col_stmt| {
                col_stmt
                    .query_map([], |r| r.get::<_, Option<String>>(2))?
                    .map(|r| r.map(|opt| opt.unwrap_or_else(|| "<expr>".into())))
                    .collect::<std::result::Result<Vec<_>, _>>()
            })?;
            // WITHOUT ROWID primary indexes exist in index_list but not sqlite_schema.
            let ddl = self
                .cache
                .borrow()
                .catalog
                .as_ref()
                .and_then(|c| c.index_ddl.get(&index_name))
                .cloned();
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
