// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    RowIdentity, SqliteDatabase, SqliteOpenMode, SqliteValue,
    query::{qualified, quote_sqlite_ident as ident},
};
use anyhow::{Result, ensure};
use rusqlite::{Connection, TransactionBehavior, params_from_iter, types::Value};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Debug, Default)]
pub struct PendingEditBatch {
    preview: std::sync::OnceLock<(String, Arc<str>)>,
    rows: Vec<PendingRow>,
    inserts: Vec<(Vec<String>, Vec<SqliteValue>)>,
    schema: Option<i64>,
}
#[derive(Clone, Debug)]
struct PendingRow {
    identity: Arc<RowIdentity>,
    changes: BTreeMap<String, SqliteValue>,
    delete: bool,
}

impl PendingEditBatch {
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.inserts.is_empty()
    }
    pub fn change_count(&self) -> usize {
        self.inserts.len()
            + self
                .rows
                .iter()
                .map(|r| if r.delete { 1 } else { r.changes.len() })
                .sum::<usize>()
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    /// Borrow the changes once per grid row, without copying keys or BLOB payloads.
    pub fn grid_lookup<'a>(
        &'a self,
    ) -> impl Fn(&RowIdentity) -> Option<(bool, &'a BTreeMap<String, SqliteValue>)> + 'a {
        use std::hash::{Hash, Hasher};
        fn fingerprint(key: &RowIdentity) -> u64 {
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
        let mut rows = std::collections::HashMap::<u64, Vec<&PendingRow>>::new();
        for row in &self.rows {
            rows.entry(fingerprint(&row.identity))
                .or_default()
                .push(row);
        }
        move |key| {
            if rows.is_empty() {
                return None;
            }
            let row = *rows
                .get(&fingerprint(key))?
                .iter()
                .find(|r| r.identity.same_key(key))?;
            Some((row.delete, &row.changes))
        }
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
        self.rows
            .iter()
            .any(|r| r.identity.same_key(key) && r.delete)
    }
    pub fn update_for(&self, key: &RowIdentity, column: &str) -> Option<&SqliteValue> {
        self.rows
            .iter()
            .find(|r| r.identity.same_key(key))?
            .changes
            .get(column)
    }
    fn row(&mut self, identity: Arc<RowIdentity>) -> &mut PendingRow {
        if let Some(i) = self
            .rows
            .iter()
            .position(|r| r.identity.same_key(&identity))
        {
            return &mut self.rows[i];
        }
        self.rows.push(PendingRow {
            identity,
            delete: false,
            changes: Default::default(),
        });
        self.rows.last_mut().unwrap()
    }
    pub fn stage_cell_update(&mut self, key: Arc<RowIdentity>, column: String, value: SqliteValue) {
        self.preview.take();
        self.row(key).changes.insert(column, value);
    }
    pub fn toggle_delete_row(&mut self, key: Arc<RowIdentity>) {
        self.preview.take();
        let row = self.row(key);
        row.delete = !row.delete;
        self.rows.retain(|r| r.delete || !r.changes.is_empty());
    }
    pub fn stage_insert(&mut self, columns: Vec<String>, values: Vec<SqliteValue>, schema: i64) {
        self.preview.take();
        self.schema.get_or_insert(schema);
        self.inserts.push((columns, values));
    }

    // A single builder keeps the displayed SQL and bound mutations in lockstep.
    fn statements(
        &self,
        table: &str,
        preview: bool,
    ) -> Vec<(String, Vec<&SqliteValue>, Option<&PendingRow>)> {
        let table = qualified(table);
        let mut list = Vec::new();
        for row in &self.rows {
            let mut args = Vec::new();
            let action = if row.delete {
                format!("DELETE FROM {table}")
            } else {
                let assignments = row
                    .changes
                    .iter()
                    .map(|(k, v)| {
                        args.push(v);
                        format!("{} = {}", ident(k), param(v, preview))
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("UPDATE {table} SET {assignments}")
            };
            let filter = row.identity.condition(preview, &mut args);
            list.push((format!("{action} WHERE {filter}"), args, Some(row)));
        }
        for (cols, values) in &self.inserts {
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
    fn fetch(&self, conn: &Connection) -> Result<Vec<SqliteValue>> {
        let mut args = Vec::new();
        let sql = format!(
            "SELECT * FROM {} WHERE {}",
            qualified(&self.table.name),
            self.condition(false, &mut args)
        );
        let mut stmt = conn.prepare(&sql)?;
        let len = stmt.column_count();
        let params = args.into_iter().map(bind).collect::<Result<Vec<_>>>()?;
        let mut cursor = stmt.query(params_from_iter(params))?;
        let row = cursor
            .next()?
            .ok_or_else(|| anyhow::anyhow!("sqlite.work.conflict"))?;
        let mut out = Vec::with_capacity(len);
        for i in 0..len {
            let v = row.get_ref(i)?;
            if let rusqlite::types::ValueRef::Text(bytes) = v {
                std::str::from_utf8(bytes)?;
            }
            out.push(SqliteValue::from_value_ref(v));
        }
        ensure!(cursor.next()?.is_none(), "sqlite.work.conflict");
        Ok(out)
    }
}

impl SqliteDatabase {
    pub fn read_cell(&self, key: &RowIdentity, index: usize) -> Result<SqliteValue> {
        let read = if self.in_transaction() {
            None
        } else {
            Some(self.conn().unchecked_transaction()?)
        };
        ensure!(
            self.table_structure(&key.table.name)?.schema_version == key.table.schema_version
                && self.data_version()? == key.version,
            "sqlite.work.conflict"
        );
        let mut row = key.fetch(self.conn())?;
        ensure!(index < row.len(), "sqlite.work.conflict");
        if let Some(tx) = read {
            tx.commit()?;
        }
        Ok(row.swap_remove(index))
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
            schema == structure.schema_version && batch.schema.is_none_or(|s| s == schema),
            "sqlite.work.conflict"
        );
        let mut affected = 0;
        for (sql, params, edit) in batch.statements(table, false) {
            if let Some(row) = edit {
                let key = &row.identity;
                ensure!(
                    key.table.name == table && key.table.schema_version == schema,
                    "sqlite.work.conflict"
                );
                let live = key.fetch(&tx)?;
                ensure!(
                    live.len() == key.original.len() && live.len() == structure.columns.len(),
                    "sqlite.work.conflict"
                );
                // DELETE consumes all columns. For a declared key an independent
                // edit to a different column can be kept without overwriting it.
                // Deferred columns compare storage class and byte length so editing
                // a sibling column on a row with a large BLOB/TEXT still works.
                for (i, column) in structure.columns.iter().enumerate() {
                    if row.delete
                        || key
                            .keys
                            .first()
                            .is_some_and(|(k, _)| Some(k) == structure.rowid_alias.as_ref())
                        || column.primary_key > 0
                        || row.changes.contains_key(&column.name)
                    {
                        let matches = match &key.original[i] {
                            SqliteValue::Deferred { bytes, blob } => {
                                matches!(live[i], SqliteValue::Blob(_)) == *blob
                                    && matches!(
                                        live[i],
                                        SqliteValue::Text(_) | SqliteValue::Blob(_)
                                    )
                                    && live[i].byte_len() == *bytes
                            }
                            original => live[i] == *original,
                        };
                        ensure!(matches, "sqlite.work.conflict");
                    }
                }
                ensure!(
                    row.changes
                        .iter()
                        .all(|(col, v)| key.editable(col)
                            && !matches!(v, SqliteValue::Deferred { .. })),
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
