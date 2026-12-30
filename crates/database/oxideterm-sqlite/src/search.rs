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

/// Match a pre-lowercased filter using SQLite's ASCII-only case folding.
pub fn identifier_contains(name: &str, filter_lower: &str) -> bool {
    let needle = filter_lower.as_bytes();
    let Some(&first) = needle.first() else {
        return true;
    };
    if needle.len() > name.len() {
        return false;
    }
    // Bound the work per candidate even for long, repetitive filters.
    if needle.len() > 32 {
        return memchr::memmem::find(name.to_ascii_lowercase().as_bytes(), needle).is_some();
    }
    let bytes = name.as_bytes();
    let starts = &bytes[..=bytes.len() - needle.len()];
    memchr::memchr2_iter(first, first.to_ascii_uppercase(), starts)
        .any(|at| bytes[at..at + needle.len()].eq_ignore_ascii_case(needle))
}

pub fn search_schema_objects(schema: &SqliteSchemaOverview, query: &str) -> Vec<GlobalSearchHit> {
    use GlobalSearchMatchKind::*;
    let needle = query.trim().to_lowercase();
    let mut hits = Vec::new();
    if needle.is_empty() {
        return hits;
    }
    let matches = |name: &str| {
        if name.is_ascii() {
            identifier_contains(name, &needle)
        } else {
            name.to_lowercase().contains(&needle)
        }
    };
    for (kind, entries) in [
        (Table, &schema.tables),
        (View, &schema.views),
        (Index, &schema.indexes),
        (Trigger, &schema.triggers),
    ] {
        for entry in entries {
            if matches(&entry.name) {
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
                if matches(&c.name) {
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
        ValueRef::Text(bytes) => match simdutf8::compat::from_utf8(bytes) {
            Ok(text) if memchr::memchr(0, bytes).is_none() => crate::model::text_literal(text),
            _ => format!("CAST({} AS TEXT)", crate::model::blob_literal(bytes)),
        },
        ValueRef::Blob(bytes) => crate::model::blob_literal(bytes),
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
            let keys = info.key_projection();
            let table = qualified(&name);
            // Preserve column-major results even though a scan visits rows first.
            let max_columns =
                self.conn()
                    .limit(rusqlite::limits::Limit::SQLITE_LIMIT_COLUMN)? as usize;
            let width = max_columns.saturating_sub(keys.len()).clamp(1, 8);
            for columns in info.columns.chunks(width) {
                let mut grouped = vec![Vec::new(); columns.len()];
                let room = limit - hits.len();
                let mut end = columns.len();
                'scan: while end > 0 {
                    let mut remaining = room;
                    for group in &mut grouped[..end] {
                        group.clear();
                    }
                    ensure!(!self.cancel.load(Ordering::Acquire), "sqlite.work.stopped");
                    let mut projection = keys.clone();
                    let mut predicates = Vec::new();
                    for column in &columns[..end] {
                        let value = format!("CAST({} AS TEXT)", quote(&column.name));
                        let test = format!(r"{value} LIKE ?1 ESCAPE '\'");
                        projection.push(format!("CASE WHEN {test} THEN substr({value},1,180) END"));
                        predicates.push(test);
                    }
                    let sql = format!(
                        "SELECT {} FROM {table} WHERE {}",
                        projection.join(", "),
                        predicates.join(" OR ")
                    );
                    let mut stmt = self.conn().prepare(&sql)?;
                    let mut rows = stmt.query([&pattern])?;
                    while let Some(row) = rows.next()? {
                        ensure!(!self.cancel.load(Ordering::Acquire), "sqlite.work.stopped");
                        for (i, group) in grouped[..end].iter_mut().enumerate() {
                            if let ValueRef::Text(bytes) = row.get_ref(keys.len() + i)? {
                                let key = info.row_keys(row)?;
                                group.push(GlobalSearchHit {
                                    kind: GlobalSearchMatchKind::RowValue,
                                    object_name: name.clone(),
                                    table_name: Some(name.clone()),
                                    column_name: Some(columns[i].name.clone()),
                                    snippet: String::from_utf8_lossy(bytes).into_owned(),
                                    row_where_clause: (!key.is_empty()).then(|| predicate(&key)),
                                });
                                remaining -= 1;
                                if remaining == 0 {
                                    // A dense later column can fill the page immediately. Only
                                    // earlier columns can displace it; stop decoding its tail.
                                    end =
                                        grouped[..end].iter().rposition(|g| !g.is_empty()).unwrap();
                                    continue 'scan;
                                }
                            }
                        }
                    }
                    break;
                }
                hits.extend(grouped.into_iter().flatten().take(room));
                if hits.len() == limit {
                    return Ok(hits);
                }
            }
        }
        Ok(hits)
    }
}
