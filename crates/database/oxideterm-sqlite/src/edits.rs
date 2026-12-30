// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    RowIdentity, SqliteDatabase, SqliteOpenMode, SqliteValue,
    query::{qualified, quote_sqlite_ident as ident},
};
use anyhow::{Result, ensure};
use rusqlite::{Connection, TransactionBehavior, params_from_iter, types::Value};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

#[derive(Clone, Debug, Default)]
pub struct PendingEditBatch {
    preview: std::sync::OnceLock<(String, Arc<str>)>,
    current: EditSnapshot,
    undo_stack: VecDeque<EditSnapshot>,
    redo_stack: Vec<EditSnapshot>,
}

type PendingInsert = (Vec<String>, Vec<SqliteValue>);

// Share unchanged rows and large insert payloads across history steps.
#[derive(Clone, Debug, Default)]
struct EditSnapshot {
    grid: GridEdits,
    next_order: usize,
    inserts: Arc<Vec<Arc<PendingInsert>>>,
    schema: Option<i64>,
}
#[derive(Clone, Debug)]
struct PendingRow {
    identity: Arc<RowIdentity>,
    fingerprint: u64,
    order: usize,
    changes: BTreeMap<String, Arc<SqliteValue>>,
    delete: bool,
}

/// Immutable index over just the staged rows, shared with virtual cells.
#[derive(Clone, Debug, Default)]
pub struct GridEdits {
    // History and grid readers share the same sorted snapshot. Only a write
    // copies the row handles, never the unchanged cell payloads.
    rows: Arc<Vec<Arc<PendingRow>>>,
    changes: usize,
}

impl GridEdits {
    fn fingerprint(key: &RowIdentity) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for (name, value) in &key.keys {
            name.hash(&mut h);
            match value {
                SqliteValue::Integer(n) => n.hash(&mut h),
                SqliteValue::Real(n) => {
                    if *n != 0.0 {
                        n.to_bits().hash(&mut h)
                    }
                }
                SqliteValue::Text(s) => s.hash(&mut h),
                SqliteValue::Blob(b) => b.hash(&mut h),
                _ => {}
            }
        }
        h.finish()
    }

    fn position(&self, key: &RowIdentity, fingerprint: u64) -> Result<usize, usize> {
        let start = self
            .rows
            .partition_point(|row| row.fingerprint < fingerprint);
        self.rows[start..]
            .iter()
            .take_while(|row| row.fingerprint == fingerprint)
            .position(|row| row.identity.same_key(key))
            .map(|offset| start + offset)
            .ok_or(start)
    }

    fn row(&self, key: &RowIdentity) -> Option<&Arc<PendingRow>> {
        if self.rows.is_empty() {
            return None;
        }
        self.position(key, Self::fingerprint(key))
            .ok()
            .map(|i| &self.rows[i])
    }

    pub fn get(&self, key: &RowIdentity) -> Option<(bool, &BTreeMap<String, Arc<SqliteValue>>)> {
        self.row(key).map(|r| (r.delete, &r.changes))
    }

    pub fn changed(&self, previous: &Self, key: &RowIdentity) -> bool {
        if Arc::ptr_eq(&self.rows, &previous.rows) {
            return false;
        }
        let fingerprint = Self::fingerprint(key);
        let current = self.position(key, fingerprint).ok().map(|i| &self.rows[i]);
        let old = previous
            .position(key, fingerprint)
            .ok()
            .map(|i| &previous.rows[i]);
        match (current, old) {
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            (None, None) => false,
            _ => true,
        }
    }
}

impl PendingEditBatch {
    fn checkpoint(&mut self) {
        self.preview.take();
        if self.undo_stack.len() == 100 {
            self.undo_stack.pop_front();
        }
        self.undo_stack.push_back(self.current.clone());
        self.redo_stack.clear();
    }
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }
    pub fn undo(&mut self) -> bool {
        self.preview.take();
        let Some(previous) = self.undo_stack.pop_back() else {
            return false;
        };
        self.redo_stack
            .push(std::mem::replace(&mut self.current, previous));
        true
    }
    pub fn redo(&mut self) -> bool {
        self.preview.take();
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack
            .push_back(std::mem::replace(&mut self.current, next));
        true
    }
    pub fn is_empty(&self) -> bool {
        self.current.grid.rows.is_empty() && self.current.inserts.is_empty()
    }
    pub fn change_count(&self) -> usize {
        self.current.inserts.len() + self.current.grid.changes
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn grid_lookup(&self) -> GridEdits {
        self.current.grid.clone()
    }

    pub fn shared_preview(&self, table: &str) -> Arc<str> {
        let (name, sql) = self
            .preview
            .get_or_init(|| (table.to_owned(), self.preview_sql(table).into()));
        if name == table {
            sql.clone()
        } else {
            self.preview_sql(table).into()
        }
    }
    pub fn deleted(&self, key: &RowIdentity) -> bool {
        self.current.grid.row(key).is_some_and(|r| r.delete)
    }
    pub fn update_for(&self, key: &RowIdentity, column: &str) -> Option<&SqliteValue> {
        self.current
            .grid
            .row(key)?
            .changes
            .get(column)
            .map(Arc::as_ref)
    }
    fn change_row(
        &mut self,
        identity: Arc<RowIdentity>,
        update: Option<(String, Arc<SqliteValue>)>,
    ) {
        let fingerprint = GridEdits::fingerprint(&identity);
        let position = self.current.grid.position(&identity, fingerprint);
        if update.is_some() && position.is_ok_and(|i| self.current.grid.rows[i].delete) {
            return;
        }
        self.checkpoint();
        let grid = &mut self.current.grid;
        let i = position.unwrap_or_else(|i| {
            let order = self.current.next_order;
            self.current.next_order += 1;
            // A checkpoint holds the old vector. Allocate its successor once,
            // without growing a freshly copied full-capacity vector.
            let mut rows = Vec::with_capacity(grid.rows.len() + 1);
            rows.extend_from_slice(&grid.rows[..i]);
            rows.push(Arc::new(PendingRow {
                identity,
                fingerprint,
                order,
                delete: false,
                changes: BTreeMap::new(),
            }));
            rows.extend_from_slice(&grid.rows[i..]);
            grid.rows = Arc::new(rows);
            i
        });
        let rows = Arc::make_mut(&mut grid.rows);
        let row = Arc::make_mut(&mut rows[i]);
        if let Some((name, value)) = update {
            if row.changes.insert(name, value).is_none() {
                grid.changes += 1;
            }
        } else if row.delete {
            grid.changes = grid.changes - 1 + row.changes.len();
            if row.changes.is_empty() {
                rows.remove(i);
            } else {
                row.delete = false;
            }
        } else {
            grid.changes = grid.changes - row.changes.len() + 1;
            row.delete = true;
        }
    }
    pub fn stage_cell_update(
        &mut self,
        key: Arc<RowIdentity>,
        column: String,
        value: impl Into<Arc<SqliteValue>>,
    ) {
        self.change_row(key, Some((column, value.into())));
    }
    pub fn toggle_delete_row(&mut self, key: Arc<RowIdentity>) {
        self.change_row(key, None);
    }
    pub fn stage_insert(&mut self, columns: Vec<String>, values: Vec<SqliteValue>, schema: i64) {
        self.checkpoint();
        self.current.schema.get_or_insert(schema);
        let mut inserts = Vec::with_capacity(self.current.inserts.len() + 1);
        inserts.extend_from_slice(&self.current.inserts);
        inserts.push(Arc::new((columns, values)));
        self.current.inserts = Arc::new(inserts);
    }

    // A single builder keeps the displayed SQL and bound mutations in lockstep.
    fn statements(
        &self,
        table: &str,
        preview: bool,
    ) -> Vec<(String, Vec<&SqliteValue>, Option<&PendingRow>)> {
        let table = qualified(table);
        let mut list = Vec::new();
        // Trigger and constraint semantics depend on first-edit order, not index order.
        let mut ordered: Vec<_> = self.current.grid.rows.iter().map(Arc::as_ref).collect();
        ordered.sort_unstable_by_key(|row| row.order);
        for row in ordered {
            let mut args = Vec::new();
            let action = if row.delete {
                format!("DELETE FROM {table}")
            } else {
                let assignments = row
                    .changes
                    .iter()
                    .map(|(k, v)| {
                        args.push(v.as_ref());
                        format!("{} = {}", ident(k), param(v, preview))
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("UPDATE {table} SET {assignments}")
            };
            let filter = row.identity.condition(preview, &mut args);
            list.push((format!("{action} WHERE {filter}"), args, Some(row)));
        }
        for insert in self.current.inserts.iter() {
            let (cols, values) = insert.as_ref();
            let tail = if cols.is_empty() {
                "DEFAULT VALUES".into()
            } else {
                let names = cols.iter().map(|c| ident(c)).collect::<Vec<_>>().join(", ");
                let placeholders = values
                    .iter()
                    .map(|v| param(v, preview))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("({names}) VALUES ({placeholders})")
            };
            list.push((
                format!("INSERT INTO {table} {tail}"),
                values.iter().collect(),
                None,
            ));
        }
        list
    }
    pub fn preview_sql(&self, table: &str) -> String {
        if self.is_empty() {
            return String::new();
        }
        let mut sql = "BEGIN IMMEDIATE;\n".to_owned();
        for (line, _, _) in self.statements(table, true) {
            sql.push_str(&line);
            sql.push_str(";\n");
        }
        sql.push_str("COMMIT;");
        sql
    }
}

fn param(value: &SqliteValue, preview: bool) -> String {
    if preview {
        value.sql_literal()
    } else {
        "?".into()
    }
}

fn bind(value: &SqliteValue) -> Result<Value> {
    Ok(match value {
        SqliteValue::Null => Value::Null,
        SqliteValue::Integer(v) => Value::Integer(*v),
        SqliteValue::Real(v) => Value::Real(*v),
        SqliteValue::Text(v) => Value::Text(v.clone()),
        SqliteValue::Blob(v) => Value::Blob(v.clone()),
        SqliteValue::Deferred { .. } => anyhow::bail!("sqlite.work.limit"),
    })
}

impl RowIdentity {
    fn condition<'a>(&'a self, preview: bool, args: &mut Vec<&'a SqliteValue>) -> String {
        self.keys
            .iter()
            .map(|(k, v)| {
                args.push(v);
                format!("{} = {}", ident(k), param(v, preview))
            })
            .collect::<Vec<_>>()
            .join(" AND ")
    }
    fn with_row<T>(
        &self,
        conn: &Connection,
        projection: &str,
        read: impl FnOnce(&rusqlite::Row<'_>, usize) -> Result<T>,
    ) -> Result<T> {
        let mut args = Vec::new();
        let sql = format!(
            "SELECT {projection} FROM {} WHERE {}",
            qualified(&self.table.name),
            self.condition(false, &mut args)
        );
        let mut stmt = conn.prepare_cached(&sql)?;
        let len = stmt.column_count();
        let params = args.into_iter().map(bind).collect::<Result<Vec<_>>>()?;
        let mut cursor = stmt.query(params_from_iter(params))?;
        let row = cursor
            .next()?
            .ok_or_else(|| anyhow::anyhow!("sqlite.work.conflict"))?;
        let result = read(row, len)?;
        ensure!(cursor.next()?.is_none(), "sqlite.work.conflict");
        Ok(result)
    }

    fn fetch(&self, conn: &Connection, projection: &str) -> Result<Vec<SqliteValue>> {
        self.with_row(conn, projection, |row, len| {
            let mut out = Vec::with_capacity(len);
            for i in 0..len {
                out.push(SqliteValue::read(row.get_ref(i)?)?);
            }
            Ok(out)
        })
    }
}

pub struct GridReader<'a> {
    conn: &'a Connection,
    version: (i64, u64),
    schema: i64,
    columns: Option<(String, Vec<String>)>,
}
impl GridReader<'_> {
    pub fn read_columns(
        &mut self,
        key: &RowIdentity,
        indices: &[usize],
    ) -> Result<Vec<SqliteValue>> {
        ensure!(!indices.is_empty(), "sqlite.work.conflict");
        self.check(key)?;
        // SELECT * omits hidden virtual-table columns present in table_xinfo.
        if self
            .columns
            .as_ref()
            .is_none_or(|(name, _)| name != &key.table.name)
        {
            let stmt = self.conn.prepare(&format!(
                "SELECT * FROM {} LIMIT 0",
                qualified(&key.table.name)
            ))?;
            self.columns = Some((
                key.table.name.clone(),
                stmt.column_names().into_iter().map(ident).collect(),
            ));
        }
        let (_, names) = self.columns.as_ref().unwrap();
        ensure!(names.len() == key.original.len(), "sqlite.work.conflict");
        let projection = indices
            .iter()
            .map(|&i| names.get(i).map(String::as_str))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| anyhow::anyhow!("sqlite.work.conflict"))?
            .join(", ");
        key.fetch(self.conn, &projection)
    }
    fn check(&self, key: &RowIdentity) -> Result<()> {
        ensure!(
            self.schema == key.table.schema_version && self.version == key.version,
            "sqlite.work.conflict"
        );
        Ok(())
    }
}

impl SqliteDatabase {
    pub fn read_cell(&self, key: &RowIdentity, index: usize) -> Result<SqliteValue> {
        self.read_columns(key, &[index])?
            .pop()
            .ok_or_else(|| anyhow::anyhow!("sqlite.work.conflict"))
    }
    pub fn read_row(&self, key: &RowIdentity) -> Result<Vec<SqliteValue>> {
        self.with_grid_reader(|reader| {
            reader.check(key)?;
            key.fetch(reader.conn, "*")
        })
    }
    pub fn read_columns(&self, key: &RowIdentity, indices: &[usize]) -> Result<Vec<SqliteValue>> {
        self.with_grid_reader(|reader| reader.read_columns(key, indices))
    }

    pub fn with_grid_reader<T>(
        &self,
        read: impl FnOnce(&mut GridReader<'_>) -> Result<T>,
    ) -> Result<T> {
        let tx = self
            .conn()
            .is_autocommit()
            .then(|| self.conn().unchecked_transaction())
            .transpose()?;
        let mut reader = GridReader {
            conn: self.conn(),
            schema: self
                .conn()
                .query_row("PRAGMA main.schema_version", [], |row| row.get(0))?,
            version: self.data_version()?,
            columns: None,
        };
        let result = read(&mut reader)?;
        if let Some(tx) = tx {
            tx.commit()?;
        }
        Ok(result)
    }

    pub fn commit_edits(&mut self, table: &str, batch: &PendingEditBatch) -> Result<usize> {
        if batch.is_empty() {
            return Ok(0);
        }
        ensure!(
            self.mode() == SqliteOpenMode::ReadWrite,
            "sqlite.work.readonly"
        );
        ensure!(!self.in_transaction(), "sqlite.work.finish_tx");
        let structure = self.table_structure(table)?;
        ensure!(!structure.is_view, "sqlite.work.readonly");
        let tx = self
            .conn_mut()
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let schema: i64 = tx.query_row("PRAGMA main.schema_version", [], |r| r.get(0))?;
        ensure!(
            schema == structure.schema_version && batch.current.schema.is_none_or(|s| s == schema),
            "sqlite.work.conflict"
        );
        let mut utf8 = None;
        let mut affected = 0;
        for (sql, params, edit) in batch.statements(table, false) {
            if let Some(row) = edit {
                let key = &row.identity;
                ensure!(
                    key.table.name == table && key.table.schema_version == schema,
                    "sqlite.work.conflict"
                );
                ensure!(
                    key.original.len() == structure.columns.len(),
                    "sqlite.work.conflict"
                );
                let rowid = key
                    .keys
                    .first()
                    .is_some_and(|(k, _)| Some(k) == structure.rowid_alias.as_ref());
                let mut fields = Vec::new();
                let mut expected = Vec::new();
                for (column, original) in structure.columns.iter().zip(key.original.iter()) {
                    if !row.delete
                        && !rowid
                        && column.primary_key == 0
                        && !row.changes.contains_key(&column.name)
                    {
                        continue;
                    }
                    let name = ident(&column.name);
                    if let SqliteValue::Deferred { bytes, blob } = original {
                        // octet_length(TEXT) counts database-encoding bytes. rusqlite
                        // reports UTF-8 bytes, so UTF-16 databases require conversion.
                        if !*blob && utf8.is_none() {
                            utf8 = Some(
                                tx.query_row("PRAGMA main.encoding", [], |r| {
                                    r.get::<_, String>(0)
                                })? == "UTF-8",
                            );
                        }
                        if *blob || utf8 == Some(true) {
                            let kind = if *blob { "blob" } else { "text" };
                            fields.push(format!("CASE WHEN typeof({name})='{kind}' THEN octet_length({name}) ELSE -1 END"));
                            expected.push((original, Some(*bytes)));
                            continue;
                        }
                    }
                    fields.push(name);
                    expected.push((original, None));
                }
                ensure!(!fields.is_empty(), "sqlite.work.conflict");
                key.with_row(&tx, &fields.join(", "), |live, len| {
                    use rusqlite::types::ValueRef;
                    ensure!(len == expected.len(), "sqlite.work.conflict");
                    for (i, (original, length)) in expected.iter().copied().enumerate() {
                        let matches = match (live.get_ref(i)?, original, length) {
                            (ValueRef::Integer(n), _, Some(bytes)) => n == bytes as i64,
                            (
                                ValueRef::Text(s),
                                SqliteValue::Deferred { bytes, blob: false },
                                None,
                            ) => simdutf8::compat::from_utf8(s)?.len() == *bytes,
                            (ValueRef::Null, SqliteValue::Null, None) => true,
                            (ValueRef::Integer(v), SqliteValue::Integer(n), None) => v == *n,
                            (ValueRef::Real(v), SqliteValue::Real(n), None) => v == *n,
                            (ValueRef::Text(v), SqliteValue::Text(s), None) => v == s.as_bytes(),
                            (ValueRef::Blob(v), SqliteValue::Blob(b), None) => v == b.as_slice(),
                            _ => false,
                        };
                        ensure!(matches, "sqlite.work.conflict");
                    }
                    Ok(())
                })?;
                ensure!(
                    row.changes.iter().all(|(col, v)| key.editable(col)
                        && !matches!(v.as_ref(), SqliteValue::Deferred { .. })),
                    "sqlite.work.readonly"
                );
            }
            let args = params.into_iter().map(bind).collect::<Result<Vec<_>>>()?;
            ensure!(
                tx.execute(&sql, params_from_iter(args))? == 1,
                "sqlite.work.conflict"
            );
            affected += 1;
        }
        tx.commit()?;
        self.invalidate();
        Ok(affected)
    }
}
