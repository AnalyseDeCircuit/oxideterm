// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::engine::{SqliteDatabase, SqliteOpenMode};
use crate::model::SqliteValue;
use crate::query::quote_sqlite_ident;
use anyhow::{Result, bail};
use rusqlite::types::Value as SqlParam;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq)]
pub struct PendingCellUpdate {
    pub rowid: i64,
    pub column: String,
    pub value: SqliteValue,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PendingRowInsert {
    pub columns: Vec<String>,
    pub values: Vec<SqliteValue>,
}

/// Staged table mutations accumulated before explicit atomic commit.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PendingEditBatch {
    pub updates: Vec<PendingCellUpdate>,
    pub inserts: Vec<PendingRowInsert>,
    pub deletes: BTreeSet<i64>,
}

impl PendingEditBatch {
    pub fn is_empty(&self) -> bool {
        self.updates.is_empty() && self.inserts.is_empty() && self.deletes.is_empty()
    }

    pub fn change_count(&self) -> usize {
        self.updates.len() + self.inserts.len() + self.deletes.len()
    }

    pub fn stage_cell_update(&mut self, rowid: i64, column: String, value: SqliteValue) {
        if let Some(existing) = self
            .updates
            .iter_mut()
            .find(|u| u.rowid == rowid && u.column == column)
        {
            existing.value = value;
        } else {
            self.updates.push(PendingCellUpdate {
                rowid,
                column,
                value,
            });
        }
    }

    pub fn toggle_delete_row(&mut self, rowid: i64) {
        if !self.deletes.remove(&rowid) {
            self.deletes.insert(rowid);
        }
    }

    pub fn stage_insert(&mut self, columns: Vec<String>, values: Vec<SqliteValue>) {
        self.inserts.push(PendingRowInsert { columns, values });
    }

    pub fn clear(&mut self) {
        self.updates.clear();
        self.inserts.clear();
        self.deletes.clear();
    }

    pub fn preview_sql(&self, table: &str) -> String {
        if self.is_empty() {
            return String::new();
        }
        let quoted_table = quote_sqlite_ident(table);
        let mut lines = vec!["BEGIN TRANSACTION;".to_string()];
        for update in &self.updates {
            if self.deletes.contains(&update.rowid) {
                continue;
            }
            lines.push(format!(
                "UPDATE {quoted_table} SET {} = {} WHERE _rowid_ = {};",
                quote_sqlite_ident(&update.column),
                update.value.sql_literal(),
                update.rowid
            ));
        }
        for insert in &self.inserts {
            let cols = insert
                .columns
                .iter()
                .map(|c| quote_sqlite_ident(c))
                .collect::<Vec<_>>()
                .join(", ");
            let vals = insert
                .values
                .iter()
                .map(SqliteValue::sql_literal)
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(format!(
                "INSERT INTO {quoted_table} ({cols}) VALUES ({vals});"
            ));
        }
        for &rowid in &self.deletes {
            lines.push(format!(
                "DELETE FROM {quoted_table} WHERE _rowid_ = {rowid};"
            ));
        }
        lines.push("COMMIT;".to_string());
        lines.join("\n")
    }
}

fn to_sql_param(value: &SqliteValue) -> SqlParam {
    match value {
        SqliteValue::Null => SqlParam::Null,
        SqliteValue::Integer(v) => SqlParam::Integer(*v),
        SqliteValue::Real(v) => SqlParam::Real(*v),
        SqliteValue::Text(v) => SqlParam::Text(v.clone()),
        SqliteValue::Blob(v) => SqlParam::Blob(v.clone()),
    }
}

impl SqliteDatabase {
    pub fn commit_edits(&mut self, table: &str, batch: &PendingEditBatch) -> Result<usize> {
        if batch.is_empty() {
            return Ok(0);
        }
        if self.mode() == SqliteOpenMode::ReadOnly {
            bail!("Database is open in read-only mode; switch to read-write to commit changes");
        }
        let quoted_table = quote_sqlite_ident(table);
        let tx = self.conn_mut().transaction()?;
        let mut affected = 0usize;

        for update in &batch.updates {
            if batch.deletes.contains(&update.rowid) {
                continue;
            }
            let sql = format!(
                "UPDATE {quoted_table} SET {} = ?1 WHERE _rowid_ = ?2",
                quote_sqlite_ident(&update.column)
            );
            affected += tx.execute(
                &sql,
                rusqlite::params![to_sql_param(&update.value), update.rowid],
            )?;
        }

        for insert in &batch.inserts {
            if insert.columns.is_empty() || insert.columns.len() != insert.values.len() {
                bail!("Invalid staged row insert column/value count");
            }
            let cols = insert
                .columns
                .iter()
                .map(|c| quote_sqlite_ident(c))
                .collect::<Vec<_>>()
                .join(", ");
            let placeholders = (1..=insert.values.len())
                .map(|i| format!("?{i}"))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!("INSERT INTO {quoted_table} ({cols}) VALUES ({placeholders})");
            let params: Vec<SqlParam> = insert.values.iter().map(to_sql_param).collect();
            affected += tx.execute(&sql, rusqlite::params_from_iter(params))?;
        }

        for &rowid in &batch.deletes {
            let sql = format!("DELETE FROM {quoted_table} WHERE _rowid_ = ?1");
            affected += tx.execute(&sql, [rowid])?;
        }

        tx.commit()?;
        Ok(affected)
    }
}
