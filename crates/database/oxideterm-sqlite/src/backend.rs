// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Local workbench driver. The worker remains the sole owner of the connection.

use crate::{
    DatabaseWorker, GridRead, SqliteDatabase, SqliteObjectKind, SqliteOpenMode, SqliteResultSet,
    SqliteSortDirection, SqliteTableBrowseRequest, SqliteTableStructure, SqliteValue,
    current_statement, query::qualified, quote_sqlite_ident as ident,
};
use anyhow::{Result, ensure};
use async_trait::async_trait;
use oxideterm_db_core::*;
use rusqlite::{ErrorCode, Transaction, TransactionBehavior, params_from_iter, types::Value};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
};

pub struct SqliteDatabaseBackend {
    session_id: String,
    worker: Mutex<Option<DatabaseWorker>>,
    mode: SqliteOpenMode,
    capabilities: DbCapabilities,
    foreground: Arc<futures::lock::Mutex<()>>,
}

impl SqliteDatabaseBackend {
    pub fn new(
        session_id: impl Into<String>,
        worker: DatabaseWorker,
        mode: SqliteOpenMode,
    ) -> Self {
        let writable = mode == SqliteOpenMode::ReadWrite;
        let capabilities = DbCapabilities {
            engine_id: "sqlite".into(),
            engine_name: "SQLite".into(),
            engine_version: Some(rusqlite::version().into()),
            read_only: !writable,
            inline_edit: writable,
            insert_row: writable,
            delete_row: writable,
            ddl_edit: writable,
            sql_console: true,
            multi_statement: true,
            explain: true,
            cancel_query: true,
            er_diagram: true,
            import_export: true,
            transactions: true,
            dialect: DbDialectInfo {
                identifier_quote: "\"".into(),
                parameter_style: "?".into(),
                supports_returning: true,
                ..Default::default()
            },
            maintenance_actions: [
                ("vacuum", "VACUUM", true),
                ("integrity_check", "PRAGMA integrity_check", false),
                ("wal_checkpoint", "PRAGMA wal_checkpoint(PASSIVE)", true),
            ]
            .into_iter()
            .map(|(id, label, requires_write)| DbMaintenanceActionDef {
                id: id.into(),
                label: label.into(),
                requires_write,
            })
            .collect(),
            ..Default::default()
        };
        Self {
            session_id: session_id.into(),
            worker: Mutex::new(Some(worker)),
            mode,
            capabilities,
            foreground: Default::default(),
        }
    }

    // Hold the lifecycle lock only while dispatching, never while awaiting SQLite.
    fn with_worker<T>(&self, f: impl FnOnce(&DatabaseWorker) -> T) -> Result<T, DbError> {
        self.worker
            .lock()
            .unwrap()
            .as_ref()
            .map(f)
            .ok_or_else(|| DbError::new(DbErrorCode::ConnectionLost, "SQLite session closed"))
    }

    async fn submit<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut SqliteDatabase) -> Result<T> + Send + 'static,
    ) -> Result<T, DbError> {
        // A second submit would reset an interrupt intended for the first job.
        let active = self
            .foreground
            .try_lock_owned()
            .ok_or_else(|| DbError::new(DbErrorCode::Conflict, "sqlite.work.busy"))?;
        let mode = self.mode;
        let reply = self.with_worker(|worker| {
            worker.submit(move |db| {
                // Dropping the caller's future does not stop a running worker job.
                let _active = active;
                ensure!(db.mode() == mode, "sqlite.work.readonly");
                work(db)
            })
        })?;
        let (result, _, _) = reply.await.map_err(db_error)?;
        result.map_err(db_error)
    }
}

fn db_error(error: anyhow::Error) -> DbError {
    if let Some(err) = error.downcast_ref::<DbError>() {
        return err.clone();
    }
    if let Some(err) = error.downcast_ref::<rusqlite::Error>() {
        let code = match err {
            rusqlite::Error::SqlInputError {
                msg, sql, offset, ..
            } => {
                let mut err = DbError::new(DbErrorCode::SyntaxError, msg);
                if let Some(prefix) = sql.get(..*offset as usize) {
                    err.line = Some(prefix.bytes().filter(|b| *b == b'\n').count() + 1);
                    err.column = Some(prefix.rsplit('\n').next().unwrap().chars().count() + 1);
                }
                return err;
            }
            rusqlite::Error::QueryReturnedNoRows => DbErrorCode::Conflict,
            _ => match err.sqlite_error_code() {
                Some(ErrorCode::OperationInterrupted) => DbErrorCode::Cancelled,
                Some(ErrorCode::ReadOnly | ErrorCode::AuthorizationForStatementDenied) => {
                    DbErrorCode::ReadOnly
                }
                Some(
                    ErrorCode::ConstraintViolation
                    | ErrorCode::DatabaseBusy
                    | ErrorCode::DatabaseLocked
                    | ErrorCode::SchemaChanged,
                ) => DbErrorCode::Conflict,
                Some(ErrorCode::CannotOpen) => DbErrorCode::ConnectionLost,
                Some(ErrorCode::Unknown) => DbErrorCode::SyntaxError,
                _ => DbErrorCode::Internal,
            },
        };
        return DbError::new(code, err.to_string());
    }
    let message = error.root_cause().to_string();
    let code = if error.is::<futures::channel::oneshot::Canceled>() {
        DbErrorCode::ConnectionLost
    } else {
        match message.as_str() {
            "sqlite.work.stopped" => DbErrorCode::Cancelled,
            "sqlite.work.readonly" => DbErrorCode::ReadOnly,
            "sqlite.work.conflict" | "sqlite.work.busy" | "sqlite.work.finish_tx" => {
                DbErrorCode::Conflict
            }
            "sqlite.work.limit" => DbErrorCode::Unsupported,
            "sqlite.work.empty" => DbErrorCode::SyntaxError,
            _ => DbErrorCode::Internal,
        }
    };
    DbError::new(code, message)
}

impl From<SqliteValue> for DbValue {
    fn from(value: SqliteValue) -> Self {
        match value {
            SqliteValue::Null => Self::Null,
            SqliteValue::Integer(n) => Self::Integer(n),
            SqliteValue::Real(n) => Self::Real(n),
            SqliteValue::Text(s) => Self::Text(s),
            SqliteValue::Blob(bytes) => Self::Blob(bytes),
            SqliteValue::Deferred { bytes, blob } => Self::Deferred {
                bytes: bytes as u64,
                blob,
                preview: None,
                token: None,
            },
        }
    }
}

impl TryFrom<DbValue> for SqliteValue {
    type Error = DbError;

    fn try_from(value: DbValue) -> Result<Self, DbError> {
        Ok(match value {
            DbValue::Null => Self::Null,
            DbValue::Integer(n) => Self::Integer(n),
            DbValue::Real(n) => Self::Real(n),
            DbValue::Text(s) => Self::Text(s),
            DbValue::Blob(bytes) => Self::Blob(bytes),
            DbValue::Deferred {
                bytes,
                blob,
                preview: None,
                token: None,
            } => Self::Deferred {
                bytes: bytes
                    .try_into()
                    .map_err(|_| DbError::new(DbErrorCode::Unsupported, "sqlite.work.limit"))?,
                blob,
            },
            // Other drivers' types and retrieval tokens have no exact SQLite storage class.
            _ => {
                return Err(DbError::new(
                    DbErrorCode::Unsupported,
                    "Unsupported SQLite value",
                ));
            }
        })
    }
}

fn path(name: String) -> DbObjectPath {
    DbObjectPath {
        catalog: None,
        schema: None,
        name,
    }
}

fn check_path(target: &DbObjectPath) -> Result<(), DbError> {
    if target.catalog.is_some() || target.schema.is_some() {
        return Err(DbError::new(
            DbErrorCode::Unsupported,
            "Expected a main database object",
        ));
    }
    Ok(())
}

fn structure(info: &SqliteTableStructure) -> DbTableStructure {
    DbTableStructure {
        table: path(info.name.clone()),
        is_view: info.is_view,
        key_columns: info.key_columns.clone(),
        schema_version: Some(info.schema_version.to_string()),
        ddl: info.ddl.clone(),
        columns: info
            .columns
            .iter()
            .map(|c| DbColumnInfo {
                cid: c.cid,
                name: c.name.clone(),
                data_type: c.data_type.clone(),
                not_null: c.not_null,
                default_value: c.default_value.clone(),
                primary_key: c.primary_key,
                generated: c.generated,
                foreign_key: c.foreign_key.clone(),
            })
            .collect(),
        indexes: info
            .indexes
            .iter()
            .map(|i| DbIndexInfo {
                name: i.name.clone(),
                unique: i.unique,
                origin: i.origin.clone(),
                columns: i.columns.clone(),
                partial: i.partial,
                ddl: i.ddl.clone(),
            })
            .collect(),
        foreign_keys: info
            .foreign_keys
            .iter()
            .map(|fk| DbForeignKeyInfo {
                id: fk.id,
                from_column: fk.from_column.clone(),
                to_table: path(fk.to_table.clone()),
                to_column: fk.to_column.clone(),
                on_update: fk.on_update.clone(),
                on_delete: fk.on_delete.clone(),
            })
            .collect(),
    }
}

// The wire identity has no original row. Include both external and local changes
// in its opaque stamp so a stale key cannot silently address a replacement row.
fn row_version(table: &SqliteTableStructure, (external, local): (i64, u64)) -> String {
    format!("{}:{external}:{local}", table.schema_version)
}

fn result_set(set: SqliteResultSet, limit: usize) -> DbResultSet {
    // Release the native identities first: they share the payloads with the result rows.
    let identities = set
        .identities
        .into_iter()
        .map(|id| {
            let id = Arc::unwrap_or_clone(id?);
            Some(Arc::new(DbRowIdentity {
                table: path(id.table.name.clone()),
                keys: id
                    .keys
                    .into_iter()
                    .map(|(name, value)| (name, value.into()))
                    .collect(),
                schema_version: Some(row_version(&id.table, id.version)),
            }))
        })
        .collect();
    let rows = set
        .rows
        .into_iter()
        .map(|mut row| {
            Arc::make_mut(&mut row)
                .iter_mut()
                .map(|cell| {
                    let value = std::mem::replace(cell, SqliteValue::Null);
                    if matches!(value, SqliteValue::Text(_) | SqliteValue::Blob(_))
                        && value.byte_len() > limit
                    {
                        DbValue::Deferred {
                            bytes: value.byte_len() as u64,
                            blob: matches!(value, SqliteValue::Blob(_)),
                            preview: None,
                            token: None,
                        }
                    } else {
                        value.into()
                    }
                })
                .collect()
        })
        .collect();
    DbResultSet {
        columns: set.columns,
        column_types: set.column_types,
        rows,
        identities,
        total_rows: set.total_rows,
        duration_ms: set.duration_ms,
        truncated: set.truncated,
        rerun_sql: set.rerun_sql,
    }
}

// Preview and execution share identifier validation and statement construction.
// Only preview interpolates literals; executed statements always bind parameters.
#[derive(Default)]
struct Arguments {
    preview: bool,
    values: Vec<Value>,
}

impl Arguments {
    fn push(&mut self, value: DbValue) -> Result<String> {
        let value = SqliteValue::try_from(value)?;
        self.values.push(match value {
            SqliteValue::Deferred { .. } => anyhow::bail!("sqlite.work.limit"),
            SqliteValue::Real(n) if !n.is_finite() => anyhow::bail!("sqlite.work.limit"),
            _ if self.preview => return Ok(value.predicate_literal()),
            SqliteValue::Null => Value::Null,
            SqliteValue::Integer(n) => Value::Integer(n),
            SqliteValue::Real(n) => Value::Real(n),
            SqliteValue::Text(s) => Value::Text(s),
            SqliteValue::Blob(b) => Value::Blob(b),
        });
        Ok("?".into())
    }

    fn predicate(
        &mut self,
        table: &SqliteTableStructure,
        identity: DbRowIdentity,
        version: (i64, u64),
    ) -> Result<String> {
        ensure!(
            identity
                .schema_version
                .is_none_or(|v| v == row_version(table, version)),
            "sqlite.work.conflict"
        );
        let keys = identity.keys;
        let rowid = matches!(keys.as_slice(), [(name, DbValue::Integer(_))]
            if table.rowid_alias.as_ref() == Some(name));
        ensure!(
            rowid || (!keys.is_empty() && keys.iter().map(|(name, _)| name).eq(&table.key_columns)),
            "sqlite.work.conflict"
        );
        let mut conditions = Vec::with_capacity(keys.len());
        for (name, value) in keys {
            ensure!(value != DbValue::Null, "sqlite.work.conflict");
            conditions.push(format!("{} = {}", ident(&name), self.push(value)?));
        }
        Ok(conditions.join(" AND "))
    }
}

fn read_cell(db: &SqliteDatabase, id: DbRowIdentity, column: &str) -> Result<DbValue> {
    let tx = (!db.in_transaction())
        .then(|| db.conn().unchecked_transaction())
        .transpose()?;
    let table = db.table_structure(&id.table.name)?;
    ensure!(
        table.columns.iter().any(|c| c.name == column),
        "sqlite.work.conflict"
    );
    let mut args = Arguments::default();
    let filter = args.predicate(&table, id, db.data_version()?)?;
    let sql = format!(
        "SELECT {} FROM {} WHERE {filter}",
        ident(column),
        qualified(&table.name)
    );
    let value = db
        .conn()
        .query_row(&sql, params_from_iter(args.values), |row| {
            Ok(SqliteValue::read(row.get_ref(0)?))
        })??;
    if let Some(tx) = tx {
        tx.commit()?;
    }
    Ok(value.into())
}

enum Edit {
    Update(DbRowUpdate),
    Delete(DbRowDelete),
    Insert(DbRowInsert),
}

impl Edit {
    fn table(&self) -> &DbObjectPath {
        match self {
            Self::Update(row) => &row.identity.table,
            Self::Delete(row) => &row.identity.table,
            Self::Insert(row) => &row.table,
        }
    }

    fn statement(
        self,
        table: &SqliteTableStructure,
        version: (i64, u64),
        args: &mut Arguments,
    ) -> Result<String> {
        let name = qualified(&table.name);
        let mut seen = HashSet::new();
        let mut column = |col: String| -> Result<String> {
            ensure!(
                table.columns.iter().any(|c| c.name == col && !c.generated),
                "sqlite.work.readonly"
            );
            let quoted = ident(&col);
            ensure!(seen.insert(col), "sqlite.work.conflict");
            Ok(quoted)
        };
        Ok(match self {
            Self::Update(row) => {
                ensure!(!row.changes.is_empty(), "sqlite.work.empty");
                let mut set = Vec::with_capacity(row.changes.len());
                for (col, value) in row.changes {
                    set.push(format!("{} = {}", column(col)?, args.push(value)?));
                }
                let filter = args.predicate(table, row.identity, version)?;
                format!("UPDATE {name} SET {} WHERE {filter}", set.join(", "))
            }
            Self::Delete(row) => {
                let filter = args.predicate(table, row.identity, version)?;
                format!("DELETE FROM {name} WHERE {filter}")
            }
            Self::Insert(row) if row.values.is_empty() => {
                format!("INSERT INTO {name} DEFAULT VALUES")
            }
            Self::Insert(row) => {
                let mut columns = Vec::with_capacity(row.values.len());
                let mut params = Vec::with_capacity(row.values.len());
                for (col, value) in row.values {
                    columns.push(column(col)?);
                    params.push(args.push(value)?);
                }
                format!(
                    "INSERT INTO {name} ({}) VALUES ({})",
                    columns.join(", "),
                    params.join(", ")
                )
            }
        })
    }
}

fn apply_batch(db: &SqliteDatabase, batch: DbMutationBatch) -> Result<DbMutationResult> {
    db.require_idle_writer()?;
    let behavior = if batch.dry_run {
        TransactionBehavior::Deferred
    } else {
        TransactionBehavior::Immediate
    };
    // Read metadata under the same snapshot as the writes, once per distinct table.
    let tx = Transaction::new_unchecked(db.conn(), behavior)?;
    let version = db.data_version()?;
    let mut tables = HashMap::new();
    let mut preview = batch.dry_run.then(|| String::from("BEGIN IMMEDIATE;\n"));
    let mut rows_affected = 0;
    let edits = batch
        .updates
        .into_iter()
        .map(Edit::Update)
        .chain(batch.deletes.into_iter().map(Edit::Delete))
        .chain(batch.inserts.into_iter().map(Edit::Insert));
    for edit in edits {
        let target = edit.table();
        check_path(target)?;
        let table = match tables.entry(target.name.clone()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => {
                let table = db.table_structure(entry.key())?;
                ensure!(!table.is_view, "sqlite.work.readonly");
                entry.insert(table)
            }
        };
        let mut args = Arguments {
            preview: batch.dry_run,
            values: Vec::new(),
        };
        let sql = edit.statement(table, version, &mut args)?;
        if let Some(script) = &mut preview {
            script.push_str(&sql);
            script.push_str(";\n");
        } else {
            ensure!(
                tx.execute(&sql, params_from_iter(args.values))? == 1,
                "sqlite.work.conflict"
            );
            rows_affected += 1;
        }
    }
    tx.commit()?;
    if let Some(script) = &mut preview {
        script.push_str("COMMIT;");
    } else if rows_affected > 0 {
        db.invalidate();
    }
    Ok(DbMutationResult {
        rows_affected,
        preview_sql: preview,
    })
}

fn metric(key: &str, value: impl ToString) -> DbKeyValueMetric {
    DbKeyValueMetric {
        key: key.into(),
        label: key.into(),
        value: value.to_string(),
    }
}

#[async_trait]
impl DatabaseBackend for SqliteDatabaseBackend {
    fn session_id(&self) -> &str {
        &self.session_id
    }

    fn capabilities(&self) -> &DbCapabilities {
        &self.capabilities
    }

    async fn introspect_schema(
        &self,
        parent: Option<DbObjectPath>,
    ) -> Result<Vec<DbObjectEntry>, DbError> {
        self.submit(move |db| {
            if parent.is_some() {
                return Ok(Vec::new());
            }
            let catalog = db.load_catalog()?;
            Ok(catalog
                .tables
                .into_iter()
                .chain(catalog.views)
                .chain(catalog.indexes)
                .chain(catalog.triggers)
                .map(|entry| {
                    let (kind, parent_table) = match entry.kind {
                        SqliteObjectKind::Table => (DbObjectKind::Table, None),
                        SqliteObjectKind::View => (DbObjectKind::View, None),
                        SqliteObjectKind::Index => (DbObjectKind::Index, entry.table_name),
                        SqliteObjectKind::Trigger => (DbObjectKind::Trigger, entry.table_name),
                    };
                    DbObjectEntry {
                        kind,
                        path: path(entry.name),
                        parent_table,
                        row_count_estimate: entry.row_count,
                        has_children: false,
                        ddl: entry.ddl,
                    }
                })
                .collect())
        })
        .await
    }

    async fn table_structure(&self, target: &DbObjectPath) -> Result<DbTableStructure, DbError> {
        check_path(target)?;
        let name = target.name.clone();
        self.submit(move |db| Ok(structure(db.table_structure(&name)?.as_ref())))
            .await
    }

    async fn browse_table(&self, request: DbTableBrowseRequest) -> Result<DbResultSet, DbError> {
        check_path(&request.table)?;
        self.submit(move |db| {
            let set = db.browse_table(&SqliteTableBrowseRequest {
                table: request.table.name,
                where_clause: request.where_clause,
                sort_column: request.sort_column,
                sort_direction: match request.sort_direction {
                    DbSortDirection::Asc => SqliteSortDirection::Asc,
                    DbSortDirection::Desc => SqliteSortDirection::Desc,
                },
                limit: request.limit,
                offset: request.offset,
            })?;
            Ok(result_set(set, request.max_inline_cell_bytes))
        })
        .await
    }

    async fn read_deferred_cell(
        &self,
        target: &DbObjectPath,
        identity: &DbRowIdentity,
        column: &str,
        token: Option<&str>,
    ) -> Result<DbValue, DbError> {
        check_path(target)?;
        if target != &identity.table || token.is_some() {
            return Err(DbError::new(DbErrorCode::Conflict, "sqlite.work.conflict"));
        }
        let id = identity.clone();
        let column = column.to_owned();
        self.with_worker(|worker| {
            worker.grid_read(GridRead::Inspector, move |db| read_cell(db, id, &column))
        })?
        .await
        .map_err(db_error)
    }

    async fn execute_query(&self, request: DbQueryRequest) -> Result<DbQueryOutcome, DbError> {
        self.submit(move |db| {
            let sql = match request.cursor_offset {
                Some(offset) => current_statement(&request.sql, offset),
                None => &request.sql,
            };
            let out = db.execute_sql(sql)?;
            Ok(DbQueryOutcome {
                results: out
                    .results
                    .into_iter()
                    .map(|set| result_set(set, request.max_inline_cell_bytes))
                    .collect(),
                changed: out.changed,
                rows_affected: out.rows_affected,
                statements_executed: out.statements_executed,
                duration_ms: out.duration_ms,
                message: out.message,
            })
        })
        .await
    }

    async fn cancel_active_query(&self) -> Result<(), DbError> {
        self.with_worker(|worker| {
            if self.foreground.try_lock().is_none() {
                worker.interrupt();
            }
        })
    }

    async fn apply_mutations(&self, batch: DbMutationBatch) -> Result<DbMutationResult, DbError> {
        if self.mode == SqliteOpenMode::ReadOnly {
            return Err(DbError::new(DbErrorCode::ReadOnly, "sqlite.work.readonly"));
        }
        self.submit(move |db| apply_batch(db, batch)).await
    }

    async fn explain(&self, sql: &str) -> Result<Vec<DbExplainRow>, DbError> {
        let sql = sql.to_owned();
        self.submit(move |db| {
            Ok(db
                .explain_query_plan(&sql)?
                .into_iter()
                .map(|row| DbExplainRow {
                    id: row.id,
                    parent: row.parent,
                    detail: row.detail,
                })
                .collect())
        })
        .await
    }

    async fn run_maintenance_action(
        &self,
        action_id: &str,
        params: serde_json::Value,
    ) -> Result<DbActionResult, DbError> {
        if !params.is_null() && !params.as_object().is_some_and(|o| o.is_empty()) {
            return Err(DbError::new(
                DbErrorCode::Unsupported,
                "Unexpected SQLite action parameters",
            ));
        }
        let action = self
            .capabilities
            .maintenance_actions
            .iter()
            .find(|a| a.id == action_id)
            .ok_or_else(|| DbError::new(DbErrorCode::Unsupported, "Unknown SQLite action"))?;
        if action.requires_write && self.mode == SqliteOpenMode::ReadOnly {
            return Err(DbError::new(DbErrorCode::ReadOnly, "sqlite.work.readonly"));
        }
        let action = action.clone();
        self.submit(move |db| {
            let mut result = DbActionResult {
                message: action.label,
                ..Default::default()
            };
            match action.id.as_str() {
                "vacuum" => db.vacuum()?,
                "integrity_check" => result.message = db.integrity_check()?.join("\n"),
                "wal_checkpoint" => {
                    let (busy, log, checkpointed) = db.wal_checkpoint()?;
                    result.metrics = vec![
                        metric("busy", busy),
                        metric("log", log),
                        metric("checkpointed", checkpointed),
                    ];
                }
                _ => unreachable!("only declared SQLite actions can be dispatched"),
            }
            Ok(result)
        })
        .await
    }

    async fn overview_metrics(&self) -> Result<Vec<DbKeyValueMetric>, DbError> {
        self.submit(|db| {
            let info = db.pragma_info()?;
            Ok(vec![
                metric("version", info.sqlite_version),
                metric("encoding", info.encoding),
                metric("file_size_bytes", info.file_size_bytes),
                metric("journal_mode", info.journal_mode),
                metric("foreign_keys", info.foreign_keys),
                metric("page_size", info.page_size),
                metric("page_count", info.page_count),
                metric("schema_version", info.schema_version),
                metric("busy_timeout_ms", info.busy_timeout_ms),
                metric("in_transaction", db.in_transaction()),
            ])
        })
        .await
    }

    async fn close(&self) -> Result<(), DbError> {
        // Dropping the only sender interrupts running work and releases the snapshot.
        self.worker.lock().unwrap().take();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::executor::block_on;

    fn query(sql: &str) -> DbQueryRequest {
        DbQueryRequest {
            sql: sql.into(),
            cursor_offset: None,
            max_inline_cell_bytes: DEFAULT_MAX_INLINE_CELL_BYTES,
        }
    }

    #[test]
    fn worker_session_preserves_row_identity_preview_and_atomic_commit() {
        block_on(async {
            let file = std::env::temp_dir().join(format!(
                "oxideterm-backend-{}-{}.db",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            let db = SqliteDatabase::create(&file).unwrap();
            db.execute_sql(
                "CREATE TABLE items(id INTEGER PRIMARY KEY, title TEXT, data BLOB);
                 CREATE INDEX by_title ON items(title);
                 INSERT INTO items VALUES(1,'keep',NULL),(2,'old',X'FF'),(3,'del',X'0102030405');",
            )
            .unwrap();
            drop(db);
            let mode = SqliteOpenMode::ReadWrite;
            let opened = DatabaseWorker::open(file.clone(), mode, None)
                .await
                .unwrap();
            let backend = SqliteDatabaseBackend::new("editor", opened.worker, mode);
            let session: &dyn DatabaseBackend = &backend;

            let catalog = session.introspect_schema(None).await.unwrap();
            assert_eq!(catalog[0].kind, DbObjectKind::Table);
            assert_eq!(catalog[0].path.name, "items");
            assert_eq!(catalog[1].kind, DbObjectKind::Index);
            assert_eq!(catalog[1].parent_table.as_deref(), Some("items"));
            let table = catalog[0].path.clone();
            let info = session.table_structure(&table).await.unwrap();
            assert_eq!(info.key_columns, ["id"]);
            assert_eq!(info.columns[2].data_type, "BLOB");
            assert_eq!(info.indexes[0].columns, ["title"]);

            let page = session
                .browse_table(DbTableBrowseRequest {
                    table: table.clone(),
                    where_clause: Some("id > 1".into()),
                    sort_column: Some("id".into()),
                    sort_direction: DbSortDirection::Desc,
                    limit: 10,
                    offset: 0,
                    max_inline_cell_bytes: 4,
                })
                .await
                .unwrap();
            assert_eq!(page.total_rows, Some(2));
            assert_eq!(page.rows[0][0], DbValue::Integer(3));
            assert_eq!(page.rows[1][2], DbValue::Blob(vec![255]));
            assert_eq!(
                page.rows[0][2],
                DbValue::Deferred {
                    bytes: 5,
                    blob: true,
                    preview: None,
                    token: None,
                }
            );
            let first = page.identities[0].as_deref().unwrap();
            assert_eq!(first.keys, [("id".to_owned(), DbValue::Integer(3))]);
            assert_eq!(
                session
                    .read_deferred_cell(&table, first, "data", None)
                    .await
                    .unwrap(),
                DbValue::Blob(vec![1, 2, 3, 4, 5])
            );
            let mut batch = DbMutationBatch {
                updates: vec![DbRowUpdate {
                    identity: page.identities[1].as_deref().unwrap().clone(),
                    changes: vec![("title".into(), DbValue::Text("it's new".into()))],
                }],
                deletes: vec![DbRowDelete {
                    identity: first.clone(),
                }],
                inserts: vec![DbRowInsert {
                    table: table.clone(),
                    values: vec![
                        ("id".into(), DbValue::Integer(4)),
                        ("title".into(), DbValue::Text("add".into())),
                    ],
                }],
                dry_run: true,
            };
            let preview = session.apply_mutations(batch.clone()).await.unwrap();
            assert_eq!(preview.rows_affected, 0);
            assert_eq!(
                preview.preview_sql.as_deref(),
                Some(
                    "BEGIN IMMEDIATE;\nUPDATE main.\"items\" SET \"title\" = 'it''s new' WHERE \"id\" = 2;\nDELETE FROM main.\"items\" WHERE \"id\" = 3;\nINSERT INTO main.\"items\" (\"id\", \"title\") VALUES (4, 'add');\nCOMMIT;"
                )
            );
            let read = query("SELECT id, title FROM items ORDER BY id");
            let before = session.execute_query(read.clone()).await.unwrap();
            assert_eq!(before.results[0].rows.len(), 3);
            assert_eq!(before.results[0].rows[1][1], DbValue::Text("old".into()));
            assert_eq!(before.results[0].rows[2][0], DbValue::Integer(3));

            batch.dry_run = false;
            let result = session.apply_mutations(batch).await.unwrap();
            assert_eq!(result.rows_affected, 3);
            let after = session.execute_query(read.clone()).await.unwrap();
            let rows = &after.results[0].rows;
            assert_eq!(rows.len(), 3);
            assert_eq!(rows[0][1], DbValue::Text("keep".into()));
            assert_eq!(
                &*rows[1],
                &[DbValue::Integer(2), DbValue::Text("it's new".into())]
            );
            assert_eq!(
                &*rows[2],
                &[DbValue::Integer(4), DbValue::Text("add".into())]
            );
            assert_eq!(
                session
                    .read_deferred_cell(&table, first, "data", None)
                    .await
                    .unwrap_err()
                    .code,
                DbErrorCode::Conflict
            );

            // Fail only after the first insert, so autocommit would leave an observable row.
            let invalid = DbMutationBatch {
                inserts: [5, 1]
                    .into_iter()
                    .map(|id| DbRowInsert {
                        table: table.clone(),
                        values: vec![("id".into(), DbValue::Integer(id))],
                    })
                    .collect(),
                ..Default::default()
            };
            assert_eq!(
                session.apply_mutations(invalid).await.unwrap_err().code,
                DbErrorCode::Conflict
            );
            assert_eq!(
                session.execute_query(read).await.unwrap().results[0].rows,
                *rows
            );
            let plan = session
                .explain("SELECT title FROM items WHERE id=1")
                .await
                .unwrap();
            assert!(
                plan[0]
                    .detail
                    .contains("SEARCH items USING INTEGER PRIMARY KEY")
            );
            let metrics = session.overview_metrics().await.unwrap();
            assert_eq!(
                metrics.iter().find(|m| m.key == "encoding").unwrap().value,
                "UTF-8"
            );
            assert_eq!(
                session
                    .run_maintenance_action("integrity_check", serde_json::Value::Null)
                    .await
                    .unwrap()
                    .message,
                "ok"
            );
            session.close().await.unwrap();
            assert_eq!(
                session.overview_metrics().await.unwrap_err().code,
                DbErrorCode::ConnectionLost
            );
            std::fs::remove_file(file).unwrap();
        });
    }

    #[test]
    fn interrupt_does_not_cancel_the_next_statement() {
        block_on(async {
            let mode = SqliteOpenMode::ReadWrite;
            let opened = DatabaseWorker::open(":memory:".into(), mode, None)
                .await
                .unwrap();
            let session = SqliteDatabaseBackend::new("cancel", opened.worker, mode);
            let mut active = session.execute_query(query(
                "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<10000000)
                 SELECT sum(i) FROM n",
            ));
            assert!(futures::poll!(&mut active).is_pending());
            session.cancel_active_query().await.unwrap();
            assert_eq!(active.await.unwrap_err().code, DbErrorCode::Cancelled);
            let mut next = query("SELECT 42; SELECT zeroblob(4097)");
            next.cursor_offset = Some(12);
            let out = session.execute_query(next).await.unwrap();
            assert_eq!(out.statements_executed, 1);
            assert_eq!(
                out.results[0].rows[0][0],
                DbValue::Deferred {
                    bytes: 4097,
                    blob: true,
                    preview: None,
                    token: None,
                }
            );
        });
    }
}
