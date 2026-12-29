// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    SqliteDatabase, SqliteSchemaOverview, SqliteTableStructure, SqliteValue, query::qualified,
    quote_sqlite_ident as quote,
};
use anyhow::{Result, ensure};
use rusqlite::types::ValueRef;
use std::sync::atomic::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlobalSearchMatchKind {
    Table,
    View,
    Column,
    Index,
    Trigger,
    RowValue,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlobalSearchHit {
    pub kind: GlobalSearchMatchKind,
    pub object_name: String,
    pub table_name: Option<String>,
    pub column_name: Option<String>,
    pub snippet: String,
    pub row_where_clause: Option<String>,
}

pub fn search_schema_objects(schema: &SqliteSchemaOverview, query: &str) -> Vec<GlobalSearchHit> {
    use GlobalSearchMatchKind::*;
    let needle = query.trim().to_lowercase();
    let mut hits = Vec::new();
    if needle.is_empty() {
        return hits;
    }
    for (kind, entries) in [
        (Table, &schema.tables),
        (View, &schema.views),
        (Index, &schema.indexes),
        (Trigger, &schema.triggers),
    ] {
        for entry in entries {
            if entry.name.to_lowercase().contains(&needle) {
                hits.push(GlobalSearchHit {
                    kind,
                    object_name: entry.name.clone(),
                    table_name: entry.table_name.clone(),
                    column_name: None,
                    snippet: entry
                        .ddl
                        .as_deref()
                        .unwrap_or(&entry.name)
                        .chars()
                        .take(180)
                        .collect(),
                    row_where_clause: None,
                });
            }
            for c in &entry.columns {
                if c.name.to_lowercase().contains(&needle) {
                    hits.push(GlobalSearchHit {
                        kind: Column,
                        object_name: c.name.clone(),
                        table_name: Some(entry.name.clone()),
                        column_name: Some(c.name.clone()),
                        snippet: format!("{}.{} {}", entry.name, c.name, c.data_type),
                        row_where_clause: None,
                    });
                }
            }
        }
    }
    hits
}

// Keep binary text and integral REALs intact in both jump predicates and sync SQL.
pub(crate) fn literal(value: ValueRef<'_>) -> String {
    match value {
        ValueRef::Text(bytes) if bytes.contains(&0) || std::str::from_utf8(bytes).is_err() => {
            format!(
                "CAST({} AS TEXT)",
                SqliteValue::Blob(bytes.to_vec()).sql_literal()
            )
        }
        ValueRef::Real(n) if n.is_infinite() => if n.is_sign_negative() {
            "-1e999"
        } else {
            "1e999"
        }
        .into(),
        ValueRef::Real(n) => format!("{n:?}"),
        other => SqliteValue::from_value_ref(other).sql_literal(),
    }
}

pub(crate) fn predicate(keys: &[(String, String)]) -> String {
    keys.iter()
        .map(|(name, v)| format!("{} = {v}", quote(name)))
        .collect::<Vec<_>>()
        .join(" AND ")
}

impl SqliteTableStructure {
    pub(crate) fn key_projection(&self) -> Vec<String> {
        self.key_columns
            .iter()
            .chain(&self.rowid_alias)
            .map(|name| quote(name))
            .collect()
    }

    pub(crate) fn row_keys(&self, row: &rusqlite::Row<'_>) -> Result<Vec<(String, String)>> {
        let mut keys = Vec::new();
        for (i, key) in self.key_columns.iter().enumerate() {
            let v = row.get_ref(i)?;
            if v == ValueRef::Null {
                keys.clear();
                break;
            }
            keys.push((key.clone(), literal(v)));
        }
        if keys.is_empty()
            && let Some(alias) = &self.rowid_alias
        {
            keys.push((alias.clone(), literal(row.get_ref(self.key_columns.len())?)));
        }
        Ok(keys)
    }
}

impl SqliteDatabase {
    pub fn search_database_data(
        &self,
        query: &str,
        max_hits: usize,
    ) -> Result<Vec<GlobalSearchHit>> {
        let limit = max_hits.min(200);
        let mut hits = Vec::new();
        if query.is_empty() || limit == 0 {
            return Ok(hits);
        }
        ensure!(!query.contains('\0'), "sqlite.work.conflict");
        let pattern = format!(
            "%{}%",
            query
                .replace('\\', r"\\")
                .replace('%', r"\%")
                .replace('_', r"\_")
        );
        let mut tables = self.conn().prepare(
            "SELECT name FROM pragma_table_list WHERE schema='main' AND type='table' \
             AND name NOT GLOB 'sqlite_*' ORDER BY lower(name)",
        )?;
        for entry in tables.query_map([], |row| row.get::<_, String>(0))? {
            ensure!(!self.cancel.load(Ordering::Acquire), "sqlite.work.stopped");
            let name = entry?;
            let info = self.table_structure(&name)?;
            let mut projection = info.key_projection();
            let value_index = projection.len();
            let table = qualified(&name);
            for column in &info.columns {
                ensure!(!self.cancel.load(Ordering::Acquire), "sqlite.work.stopped");
                let value = format!("CAST({} AS TEXT)", quote(&column.name));
                projection.push(format!("substr({value}, 1, 180)"));
                let sql = format!(
                    r"SELECT {} FROM {table} WHERE {value} LIKE ?1 ESCAPE '\' LIMIT ?2",
                    projection.join(", ")
                );
                projection.pop();
                let mut stmt = self.conn().prepare(&sql)?;
                let mut rows = stmt.query(rusqlite::params![pattern, limit - hits.len()])?;
                while let Some(row) = rows.next()? {
                    ensure!(!self.cancel.load(Ordering::Acquire), "sqlite.work.stopped");
                    let keys = info.row_keys(row)?;
                    let ValueRef::Text(bytes) = row.get_ref(value_index)? else {
                        anyhow::bail!("sqlite.work.conflict");
                    };
                    hits.push(GlobalSearchHit {
                        kind: GlobalSearchMatchKind::RowValue,
                        object_name: name.clone(),
                        table_name: Some(name.clone()),
                        column_name: Some(column.name.clone()),
                        snippet: String::from_utf8_lossy(bytes).into_owned(),
                        row_where_clause: (!keys.is_empty()).then(|| predicate(&keys)),
                    });
                    if hits.len() == limit {
                        return Ok(hits);
                    }
                }
            }
        }
        Ok(hits)
    }
}
