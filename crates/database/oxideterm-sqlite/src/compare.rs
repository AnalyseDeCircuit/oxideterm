// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    SqliteDatabase, SqliteObjectEntry, SqliteSchemaOverview, SqliteTableStructure,
    query::qualified,
    quote_sqlite_ident as quote,
    search::{literal, predicate},
    sql_tools::{Kind, tokens},
};
use anyhow::{Context, Result, ensure};
use rusqlite::{TransactionBehavior, params_from_iter, types::Value};
use std::{collections::HashMap, sync::atomic::Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffKind {
    Added,
    Removed,
    Modified,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaDiffItem {
    pub kind: DiffKind,
    pub object_type: &'static str,
    pub name: String,
    pub detail: String,
    pub migration_sql: Option<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SchemaDiffReport {
    pub items: Vec<SchemaDiffItem>,
}

fn normalized(sql: &str) -> Vec<String> {
    tokens(sql)
        .filter(|t| t.kind != Kind::Comment)
        .map(|t| {
            if t.kind == Kind::Word {
                t.text.to_ascii_lowercase()
            } else {
                t.text.to_owned()
            }
        })
        .collect()
}

// Split only outer definitions, retaining nested expressions, collations and references.
fn definitions(ddl: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0;
    let mut start = 0;
    for t in tokens(ddl) {
        if depth == 1 && matches!(t.text, "," | ")") {
            parts.push(ddl[start..t.start].trim());
            start = t.start + 1;
        }
        if t.text == "(" {
            if depth == 0 {
                start = t.start + 1;
            }
            depth += 1;
        } else if t.text == ")" {
            depth -= 1;
            if depth == 0 {
                parts.push(ddl[t.start + 1..].trim());
                break;
            }
        }
    }
    parts
}

fn diff_columns(
    source: &SqliteObjectEntry,
    target: &SqliteObjectEntry,
    items: &mut Vec<SchemaDiffItem>,
) {
    let a = source.ddl.as_deref().unwrap_or_default();
    let b = target.ddl.as_deref().unwrap_or_default();
    let (defs, old) = (definitions(a), definitions(b));
    if defs.len() <= source.columns.len() || old.len() <= target.columns.len() {
        items.push(SchemaDiffItem {
            kind: DiffKind::Modified,
            object_type: "table",
            name: source.name.clone(),
            detail: a.into(),
            migration_sql: None,
        });
        return;
    }
    let find = |entry: &SqliteObjectEntry, name: &str| {
        entry
            .columns
            .iter()
            .position(|c| c.name.eq_ignore_ascii_case(name))
    };
    let table = qualified(&source.name);
    for (i, col) in source.columns.iter().enumerate() {
        let def = defs[i];
        let (kind, migration_sql) = if let Some(j) = find(target, &col.name) {
            if normalized(def) == normalized(old[j])
                && col.primary_key == target.columns[j].primary_key
            {
                continue;
            }
            (DiffKind::Modified, None)
        } else {
            let supported = col.primary_key == 0
                && (!col.not_null
                    || col
                        .default_value
                        .as_deref()
                        .is_some_and(|v| !v.eq_ignore_ascii_case("NULL")))
                && !tokens(def).any(|t| {
                    [
                        "UNIQUE",
                        "STORED",
                        "CURRENT_TIME",
                        "CURRENT_DATE",
                        "CURRENT_TIMESTAMP",
                    ]
                    .iter()
                    .any(|s| t.is(s))
                });
            (
                DiffKind::Added,
                supported.then(|| format!("ALTER TABLE {table} ADD COLUMN {def}\n;")),
            )
        };
        items.push(SchemaDiffItem {
            kind,
            object_type: "column",
            name: format!("{}.{}", source.name, col.name),
            detail: def.into(),
            migration_sql,
        });
    }
    for (i, col) in target.columns.iter().enumerate() {
        if find(source, &col.name).is_none() {
            items.push(SchemaDiffItem {
                kind: DiffKind::Removed,
                object_type: "column",
                name: format!("{}.{}", target.name, col.name),
                detail: old[i].into(),
                migration_sql: (col.primary_key == 0 && !tokens(old[i]).any(|t| t.is("UNIQUE")))
                    .then(|| format!("ALTER TABLE {table} DROP COLUMN {};", quote(&col.name))),
            });
        }
    }
    let constraints = |defs: &[&str], n: usize| normalized(&defs[n..].join(","));
    let order: Vec<_> = source
        .columns
        .iter()
        .filter_map(|c| find(target, &c.name))
        .collect();
    if constraints(&defs, source.columns.len()) != constraints(&old, target.columns.len())
        || !order.is_sorted()
    {
        items.push(SchemaDiffItem {
            kind: DiffKind::Modified,
            object_type: "table",
            name: source.name.clone(),
            detail: a.into(),
            migration_sql: None,
        });
    }
}

fn objects(schema: &SqliteSchemaOverview) -> [(&'static str, &[SqliteObjectEntry]); 4] {
    [
        ("table", &schema.tables),
        ("index", &schema.indexes),
        ("view", &schema.views),
        ("trigger", &schema.triggers),
    ]
}

pub fn compare_sqlite_schemas(
    source: &SqliteDatabase,
    target: &SqliteDatabase,
) -> Result<SchemaDiffReport> {
    let (a, b) = (source.load_schema()?, target.load_schema()?);
    let mut report = SchemaDiffReport::default();
    let mut drops = Vec::new();
    let mut replaced_views: Vec<String> = Vec::new();
    for ((ty, desired), (_, existing)) in objects(&a).into_iter().zip(objects(&b)) {
        let mut remaining: HashMap<_, _> = existing
            .iter()
            .map(|e| (e.name.to_ascii_lowercase(), e))
            .collect();
        let drop_sql = |name: &str| {
            format!(
                "DROP {} IF EXISTS {};",
                ty.to_ascii_uppercase(),
                qualified(name)
            )
        };
        for entry in desired {
            let previous = remaining.remove(&entry.name.to_ascii_lowercase());
            let ddl = entry.ddl.as_deref().context("sqlite.work.empty")?;
            let recreate = ty == "trigger"
                && entry
                    .table_name
                    .as_ref()
                    .is_some_and(|n| replaced_views.contains(n));
            let create = format!("{ddl};");
            let (kind, sql) = if let Some(old) = previous {
                if !recreate
                    && normalized(ddl) == normalized(old.ddl.as_deref().unwrap_or_default())
                {
                    continue;
                }
                if ty == "table" {
                    diff_columns(entry, old, &mut report.items);
                    continue;
                }
                if ty == "view" {
                    replaced_views.push(entry.name.clone());
                }
                (
                    DiffKind::Modified,
                    format!("{}\n{create}", drop_sql(&entry.name)),
                )
            } else {
                (DiffKind::Added, create)
            };
            report.items.push(SchemaDiffItem {
                kind,
                object_type: ty,
                name: entry.name.clone(),
                detail: ddl.into(),
                migration_sql: Some(sql),
            });
        }
        for entry in existing
            .iter()
            .filter(|e| remaining.contains_key(&e.name.to_ascii_lowercase()))
        {
            drops.push(SchemaDiffItem {
                kind: DiffKind::Removed,
                object_type: ty,
                name: entry.name.clone(),
                detail: entry.ddl.clone().unwrap_or_default(),
                migration_sql: Some(drop_sql(&entry.name)),
            });
        }
    }
    drops.reverse();
    // Replace indexes, views and triggers before removing columns they used.
    report
        .items
        .sort_by_key(|item| item.kind == DiffKind::Removed);
    drops.append(&mut report.items);
    Ok(SchemaDiffReport { items: drops })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowDiffKind {
    OnlyInSource,
    OnlyInTarget,
    Modified,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowDiffEntry {
    pub kind: RowDiffKind,
    pub key_label: String,
    pub changed_columns: Vec<String>,
    pub sync_sql: String,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DataCompareReport {
    pub table: String,
    pub identical_count: usize,
    pub only_in_source: usize,
    pub only_in_target: usize,
    pub modified: usize,
    pub entries: Vec<RowDiffEntry>,
}

fn writable_columns(info: &SqliteTableStructure) -> Vec<String> {
    info.columns
        .iter()
        .filter(|c| !c.generated)
        .map(|c| c.name.clone())
        .collect()
}

fn quoted(names: &[String]) -> String {
    names
        .iter()
        .map(|n| quote(n))
        .collect::<Vec<_>>()
        .join(", ")
}

fn running(source: &SqliteDatabase, target: &SqliteDatabase) -> Result<()> {
    ensure!(
        !source.cancel.load(Ordering::Acquire) && !target.cancel.load(Ordering::Acquire),
        "sqlite.work.stopped"
    );
    Ok(())
}

/// Probe the other database by key instead of comparing two independently
/// truncated pages: a shifted page must never generate a spurious DELETE.
pub fn compare_table_data(
    source: &SqliteDatabase,
    target: &SqliteDatabase,
    table: &str,
    max_rows: usize,
) -> Result<DataCompareReport> {
    let mut report = DataCompareReport {
        table: table.into(),
        ..Default::default()
    };
    let limit = max_rows.min(5000);
    let mut remaining = limit;
    let _source_read = (!source.in_transaction())
        .then(|| source.conn().unchecked_transaction())
        .transpose()?;
    let _target_read = (!target.in_transaction())
        .then(|| target.conn().unchecked_transaction())
        .transpose()?;
    let a = source.table_structure(table)?;
    let b = target.table_structure(table)?;
    let cols = writable_columns(&a);
    let other = writable_columns(&b);
    ensure!(
        !a.is_view
            && !b.is_view
            && a.key_columns == b.key_columns
            && cols.len() == other.len()
            && cols.iter().all(|c| other.contains(c))
            && !a.key_projection().is_empty()
            && a.rowid_alias == b.rowid_alias,
        "sqlite.work.conflict"
    );
    let name = qualified(table);
    let fields = quoted(&cols);
    for (db, peer, forward) in [(source, target, true), (target, source, false)] {
        if remaining == 0 {
            break;
        }
        let keys = a.key_projection();
        let prefix = keys.len();
        let key_sql = keys.join(", ");
        let projection = if forward {
            format!("{key_sql}, {fields}")
        } else {
            key_sql.clone()
        };
        let peer_fields = if forward { fields.as_str() } else { "1" };
        let prepare = |columns: &[String]| {
            let predicate = columns
                .iter()
                .map(|k| format!("{k} = ?"))
                .collect::<Vec<_>>()
                .join(" AND ");
            peer.conn().prepare(&format!(
                "SELECT {peer_fields} FROM {name} WHERE {predicate}"
            ))
        };
        let primary = a.key_columns.len();
        let mut primary_lookup = (primary > 0)
            .then(|| prepare(&keys[..primary]))
            .transpose()?;
        let mut rowid_lookup = a
            .rowid_alias
            .as_ref()
            .map(|_| prepare(&keys[primary..]))
            .transpose()?;
        let mut scan = db.conn().prepare(&format!(
            "SELECT {projection} FROM {name} ORDER BY {key_sql} LIMIT {limit}"
        ))?;
        let mut rows = scan.query([])?;
        while let Some(row) = rows.next()? {
            running(db, peer)?;
            let mut use_primary = primary > 0;
            for i in 0..primary {
                if row.get_ref(i)? == rusqlite::types::ValueRef::Null {
                    use_primary = false;
                    break;
                }
            }
            let (lookup, range) = if use_primary {
                (primary_lookup.as_mut(), 0..primary)
            } else {
                (rowid_lookup.as_mut(), primary..prefix)
            };
            let lookup = lookup.context("sqlite.work.conflict")?;
            for (param, column) in range.enumerate() {
                lookup.raw_bind_parameter(
                    param + 1,
                    rusqlite::types::ToSqlOutput::Borrowed(row.get_ref(column)?),
                )?;
            }
            let mut found = lookup.raw_query();
            let key_label;
            let matching = found.next()?;
            let mut changed_columns = Vec::new();
            let (kind, sync_sql) = if !forward {
                if matching.is_some() {
                    continue;
                }
                report.only_in_target += 1;
                key_label = predicate(&a.row_keys(row)?);
                (
                    RowDiffKind::OnlyInTarget,
                    format!("DELETE FROM {name} WHERE {key_label};"),
                )
            } else if let Some(previous) = matching {
                let mut assignments = Vec::new();
                for (i, c) in cols.iter().enumerate() {
                    let v = row.get_ref(prefix + i)?;
                    if v != previous.get_ref(i)? {
                        changed_columns.push(c.clone());
                        assignments.push(format!("{} = {}", quote(c), literal(v)));
                    }
                }
                if assignments.is_empty() {
                    report.identical_count += 1;
                    remaining -= 1;
                    if remaining == 0 {
                        break;
                    }
                    continue;
                }
                report.modified += 1;
                key_label = predicate(&a.row_keys(row)?);
                (
                    RowDiffKind::Modified,
                    format!(
                        "UPDATE {name} SET {} WHERE {};",
                        assignments.join(", "),
                        key_label
                    ),
                )
            } else {
                let keys = a.row_keys(row)?;
                key_label = predicate(&keys);
                let mut insert_cols = cols.clone();
                let mut values = Vec::new();
                if let Some(alias) = &a.rowid_alias
                    && keys[0].0 == *alias
                {
                    insert_cols.push(alias.clone());
                }
                for i in 0..cols.len() {
                    values.push(literal(row.get_ref(prefix + i)?));
                }
                if insert_cols.len() > cols.len() {
                    values.push(keys[0].1.clone());
                }
                report.only_in_source += 1;
                (
                    RowDiffKind::OnlyInSource,
                    format!(
                        "INSERT INTO {name} ({}) VALUES ({});",
                        quoted(&insert_cols),
                        values.join(", ")
                    ),
                )
            };
            report.entries.push(RowDiffEntry {
                kind,
                key_label,
                changed_columns,
                sync_sql,
            });
            remaining -= 1;
            if remaining == 0 {
                break;
            }
        }
    }
    Ok(report)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransferSummary {
    pub table: String,
    pub rows_copied: usize,
    pub created_table: bool,
}

pub fn transfer_table_data(
    source: &SqliteDatabase,
    target: &mut SqliteDatabase,
    table: &str,
    create_if_missing: bool,
    batch_size: usize,
    mut on_progress: impl FnMut(usize, usize),
) -> Result<TransferSummary> {
    target.require_idle_writer()?;
    running(source, target)?;
    let _read = (!source.in_transaction())
        .then(|| source.conn().unchecked_transaction())
        .transpose()?;
    let info = source.table_structure(table)?;
    ensure!(!info.is_view, "sqlite.work.conflict");
    let name = qualified(table);
    let total: usize =
        source
            .conn()
            .query_row(&format!("SELECT COUNT(*) FROM {name}"), [], |r| r.get(0))?;
    let cancel = target.cancel.clone();
    let tx = target
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    let created_table: bool = tx.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM main.sqlite_schema \
         WHERE type IN ('table','view') AND name=?1 COLLATE NOCASE)",
        [table],
        |r| r.get(0),
    )?;
    if created_table {
        ensure!(create_if_missing, "sqlite.work.conflict");
        tx.execute(&info.ddl, [])?;
    }
    let ordinary: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_list \
         WHERE schema='main' AND type='table' AND name=?1 COLLATE NOCASE)",
        [table],
        |r| r.get(0),
    )?;
    ensure!(ordinary, "sqlite.work.conflict");
    let mut cols = writable_columns(&info);
    if created_table
        && info.key_columns.is_empty()
        && let Some(alias) = &info.rowid_alias
    {
        cols.push(alias.clone());
    }
    let fields = quoted(&cols);
    let mut scan = source
        .conn()
        .prepare(&format!("SELECT {fields} FROM {name}"))?;
    let mut rows = scan.query([])?;
    let mut insert = tx.prepare(&format!(
        "INSERT OR ABORT INTO {name} ({fields}) VALUES ({})",
        vec!["?"; cols.len()].join(", ")
    ))?;
    let mut copied = 0;
    let mut batch = Vec::new();
    let mut bytes = 0;
    // Bound batches by bytes as well as rows, even for large BLOBs.
    while copied < total {
        while batch.len() < batch_size.max(1)
            && copied + batch.len() < total
            && bytes < 4 * 1024 * 1024
        {
            ensure!(
                !source.cancel.load(Ordering::Acquire) && !cancel.load(Ordering::Acquire),
                "sqlite.work.stopped"
            );
            let row = rows.next()?.context("sqlite.work.conflict")?;
            let mut values = Vec::with_capacity(cols.len());
            for i in 0..cols.len() {
                let v = match row.get_ref(i)? {
                    rusqlite::types::ValueRef::Text(text) => {
                        Value::Text(simdutf8::compat::from_utf8(text)?.to_owned())
                    }
                    other => Value::from(other),
                };
                bytes += match &v {
                    Value::Text(s) => s.len(),
                    Value::Blob(b) => b.len(),
                    _ => 0,
                } + std::mem::size_of::<Value>();
                values.push(v);
            }
            batch.push(values);
        }
        for values in batch.drain(..) {
            ensure!(!cancel.load(Ordering::Acquire), "sqlite.work.stopped");
            ensure!(
                insert.execute(params_from_iter(values))? == 1,
                "sqlite.work.conflict"
            );
            copied += 1;
        }
        bytes = 0;
        if copied < total {
            on_progress(copied, total);
        }
    }
    drop(insert);
    ensure!(
        !source.cancel.load(Ordering::Acquire) && !cancel.load(Ordering::Acquire),
        "sqlite.work.stopped"
    );
    tx.commit()?;
    target.invalidate();
    on_progress(copied, total);
    Ok(TransferSummary {
        table: table.into(),
        rows_copied: copied,
        created_table,
    })
}
