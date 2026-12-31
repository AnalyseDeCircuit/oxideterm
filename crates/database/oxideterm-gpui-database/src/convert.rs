// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::SharedString;
use oxideterm_gpui_datagrid::{
    DataGridAlign, DataGridCell, DataGridCellKind, DataGridColumn, DataGridSnapshot, DataGridSort,
    DataGridSortDirection, DataGridSource,
};
use oxideterm_sqlite::{
    SqliteResultSet, SqliteSortDirection, SqliteTableStructure, SqliteValue, looks_like_json,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

pub fn sqlite_value_to_grid_cell(value: &SqliteValue, col_decl_type: Option<&str>) -> DataGridCell {
    match value {
        SqliteValue::Deferred { .. } => {
            DataGridCell::new_typed(DataGridCellKind::Binary, value.display_raw().into(), None)
        }
        SqliteValue::Null => DataGridCell::new_typed(DataGridCellKind::Null, "NULL".into(), None),
        SqliteValue::Integer(n) => {
            let s: SharedString = n.to_string().into();
            DataGridCell::new_typed(DataGridCellKind::Int, s.clone(), Some(s))
        }
        SqliteValue::Real(f) => {
            let s: SharedString = f.to_string().into();
            DataGridCell::new_typed(DataGridCellKind::Float, s.clone(), Some(s))
        }
        SqliteValue::Text(text) => {
            let decl = col_decl_type.unwrap_or("").to_ascii_uppercase();
            let kind = if decl.contains("JSON") || looks_like_json(text) {
                DataGridCellKind::Json
            } else if decl.contains("TIME") || decl.contains("DATE") {
                DataGridCellKind::Timestamp
            } else if decl.contains("BOOL") {
                DataGridCellKind::Bool
            } else {
                DataGridCellKind::Text
            };
            let raw: SharedString = text.clone().into();
            let display = single_line_preview(&raw, 220);
            DataGridCell::new_typed(kind, display, Some(raw))
        }
        SqliteValue::Blob(bytes) => {
            let label = format_blob_chip(bytes.len());
            DataGridCell::new_typed(DataGridCellKind::Binary, label.into(), None)
        }
    }
}

fn single_line_preview(raw: &SharedString, limit: usize) -> SharedString {
    let end = if raw.len() > limit {
        raw.char_indices().nth(limit).map(|(i, _)| i)
    } else {
        None
    };
    let prefix = &raw[..end.unwrap_or(raw.len())];
    let bytes = prefix.as_bytes();
    let mut breaks = memchr::memchr3_iter(b'\n', b'\r', b'\t', bytes).peekable();
    if end.is_none() && breaks.peek().is_none() {
        return raw.clone();
    }
    let mut line =
        String::with_capacity(prefix.len() + if end.is_some() { '…'.len_utf8() } else { 0 });
    let mut start = 0;
    for at in breaks {
        line.push_str(&prefix[start..at]);
        if bytes[at] != b'\n' || at == 0 || bytes[at - 1] != b'\r' {
            line.push(' ');
        }
        start = at + 1;
    }
    line.push_str(&prefix[start..]);
    if end.is_some() {
        line.push('…');
    }
    line.into()
}

fn format_blob_chip(bytes: usize) -> String {
    if bytes < 1024 {
        format!("[BLOB {bytes} B]")
    } else if bytes < 1024 * 1024 {
        format!("[BLOB {:.1} KiB]", bytes as f64 / 1024.0)
    } else {
        format!("[BLOB {:.1} MiB]", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn column_align(decl_type: Option<&str>) -> DataGridAlign {
    // Keep data columns left-aligned so adjacent numeric/ID and text columns
    // never collide across vertical cell dividers; only explicit boolean flags center.
    if decl_type
        .unwrap_or("")
        .to_ascii_uppercase()
        .contains("BOOL")
    {
        return DataGridAlign::Center;
    }
    DataGridAlign::Left
}

fn requires_value(table: &SqliteTableStructure, col: &oxideterm_sqlite::SqliteColumnInfo) -> bool {
    col.not_null
        || (col.primary_key > 0
            && table.key_columns.len() == 1
            && col.data_type.trim().eq_ignore_ascii_case("integer")
            && !table.indexes.iter().any(|index| index.origin == "pk"))
}

pub(super) fn column_requires_value(table: &SqliteTableStructure, name: &str) -> bool {
    table
        .columns
        .iter()
        .find(|c| c.name == name)
        .is_some_and(|col| requires_value(table, col))
}

fn unique_columns(table: &SqliteTableStructure) -> HashSet<String> {
    table
        .indexes
        .iter()
        .filter(|idx| idx.unique && idx.columns.len() == 1)
        .map(|idx| idx.columns[0].to_ascii_lowercase())
        .collect()
}

// Reject composite keys and ambiguous source columns, just like foreign_key_target.
fn single_foreign_keys(
    table: &SqliteTableStructure,
) -> HashMap<String, &oxideterm_sqlite::SqliteForeignKeyInfo> {
    let mut by_name = HashMap::new();
    let mut ids = HashSet::new();
    let mut composite = HashSet::new();
    for fk in &table.foreign_keys {
        if !ids.insert(fk.id) {
            composite.insert(fk.id);
        }
        by_name
            .entry(fk.from_column.to_ascii_lowercase())
            .and_modify(|slot| *slot = None)
            .or_insert(Some(fk));
    }
    by_name
        .into_iter()
        .filter_map(|(name, entry)| {
            let fk = entry?;
            (!composite.contains(&fk.id)).then_some((name, fk))
        })
        .collect()
}

pub(super) fn foreign_key_target<'a>(
    structure: &'a SqliteTableStructure,
    column: &str,
) -> Option<&'a oxideterm_sqlite::SqliteForeignKeyInfo> {
    let keys = &structure.foreign_keys;
    let mut matches = keys
        .iter()
        .filter(|fk| fk.from_column.eq_ignore_ascii_case(column));
    let fk = matches.next()?;
    // A single value cannot identify a composite or ambiguous relationship.
    (matches.next().is_none() && keys.iter().filter(|key| key.id == fk.id).count() == 1)
        .then_some(fk)
}

pub(super) struct SqliteCells {
    pub page: Arc<SqliteResultSet>,
    pub edits: oxideterm_sqlite::GridEdits,
    pub backend: Option<(
        Arc<crate::backend::BackendPage>,
        Arc<crate::backend::Changes>,
    )>,
}

impl DataGridSource for SqliteCells {
    fn row_count(&self) -> usize {
        self.page.rows.len()
    }

    fn deleted(&self, row: usize) -> bool {
        if let Some((page, edits)) = &self.backend {
            return edits.deleted(page, row);
        }
        self.page
            .identities
            .get(row)
            .and_then(Option::as_deref)
            .and_then(|key| self.edits.get(key))
            .is_some_and(|(deleted, _)| deleted)
    }

    fn valid_text(&self, row: usize, col: usize, text: &str) -> bool {
        if !self
            .page
            .column_types
            .get(col)
            .and_then(Option::as_deref)
            .is_some_and(|ty| ty.eq_ignore_ascii_case("blob"))
        {
            return true;
        }
        let staged = self
            .page
            .identities
            .get(row)
            .and_then(Option::as_deref)
            .and_then(|key| self.edits.get(key))
            .and_then(|(_, changes)| changes.get(&self.page.columns[col]));
        !matches!(
            staged
                .map(Arc::as_ref)
                .or_else(|| self.page.rows.get(row)?.get(col)),
            Some(SqliteValue::Null)
        ) || crate::state::valid_hex(text)
    }

    fn inline_editable(&self, row: usize, col: usize, column: &DataGridColumn) -> bool {
        if let Some((page, edits)) = &self.backend {
            return page.identified(row)
                && !edits.deleted(page, row)
                && edits
                    .value(page, row, &column.key)
                    .map(Arc::as_ref)
                    .or_else(|| self.page.rows.get(row)?.get(col))
                    .is_some_and(|v| {
                        !matches!(v, SqliteValue::Blob(_) | SqliteValue::Deferred { .. })
                    });
        }
        // Column editability was resolved against the same schema at snapshot creation.
        let Some(key) = self.page.identities.get(row).and_then(Option::as_deref) else {
            return false;
        };
        let staged = match self.edits.get(key) {
            Some((true, _)) => return false,
            Some((false, changes)) => changes.get(column.key.as_ref()).map(Arc::as_ref),
            None => None,
        };
        staged
            .or_else(|| self.page.rows.get(row)?.get(col))
            .is_some_and(|v| !matches!(v, SqliteValue::Blob(_) | SqliteValue::Deferred { .. }))
    }

    fn editable(&self, row: usize, col: usize) -> bool {
        if let Some((page, edits)) = &self.backend {
            return page.identified(row) && !edits.deleted(page, row);
        }
        self.page
            .identities
            .get(row)
            .and_then(Option::as_deref)
            .is_some_and(|key| {
                self.page
                    .columns
                    .get(col)
                    .is_some_and(|name| key.editable(name))
                    && !self.edits.get(key).is_some_and(|(deleted, _)| deleted)
            })
    }

    fn cell(&self, row: usize, col: usize, column: &DataGridColumn) -> Option<DataGridCell> {
        let value = self.page.rows.get(row)?.get(col)?;
        let edit = self
            .page
            .identities
            .get(row)
            .and_then(Option::as_deref)
            .and_then(|key| self.edits.get(key));
        let changed = edit
            .and_then(|(_, changes)| changes.get(column.key.as_ref()))
            .or_else(|| {
                self.backend
                    .as_ref()
                    .and_then(|(page, edits)| edits.value(page, row, &column.key))
            });
        let decl = self.page.column_types.get(col).and_then(Option::as_deref);
        let mut cell = sqlite_value_to_grid_cell(changed.map(Arc::as_ref).unwrap_or(value), decl);
        cell.modified = changed.is_some()
            && !edit.is_some_and(|(deleted, _)| deleted)
            && !self
                .backend
                .as_ref()
                .is_some_and(|(page, edits)| edits.deleted(page, row));
        Some(cell)
    }
}

pub fn result_set_to_snapshot(
    result: &Arc<SqliteResultSet>,
    sort: Option<(&str, SqliteSortDirection)>,
    table: Option<&crate::session::TableTabState>,
    sortable: bool,
    structure: Option<&SqliteTableStructure>,
    editable: bool,
    empty_label: SharedString,
) -> Arc<DataGridSnapshot> {
    let by_name: HashMap<_, _> = structure
        .into_iter()
        .flat_map(|s| s.columns.iter())
        .map(|c| (c.name.to_ascii_lowercase(), c))
        .collect();
    let unique = structure.map(unique_columns).unwrap_or_default();
    let foreign = structure.map(single_foreign_keys).unwrap_or_default();
    let columns: Vec<DataGridColumn> = result
        .columns
        .iter()
        .enumerate()
        .map(|(idx, name)| {
            let decl_type = result.column_types.get(idx).and_then(|t| t.as_deref());
            let align = column_align(decl_type);
            let normalized = structure.map(|_| name.to_ascii_lowercase());
            let col_info = normalized
                .as_ref()
                .and_then(|key| by_name.get(key).copied());
            let is_primary_key = col_info.is_some_and(|c| c.primary_key > 0);
            let fk_display = col_info
                .and_then(|c| c.foreign_key.as_deref())
                .map(|s| s.trim_end_matches('.').to_owned().into());
            let fk_target = normalized
                .as_ref()
                .and_then(|key| foreign.get(key))
                .map(|fk| {
                    if fk.to_column.is_empty() {
                        fk.to_table.clone().into()
                    } else {
                        format!("{}.{}", fk.to_table, fk.to_column).into()
                    }
                });
            let is_foreign_key = fk_display.is_some() || fk_target.is_some();
            let is_unique = normalized.as_ref().is_some_and(|key| unique.contains(key));
            let exact = col_info.filter(|c| c.name == *name);
            let not_null = structure
                .zip(exact)
                .is_some_and(|(s, col)| requires_value(s, col));
            let key_icon_px = (if is_primary_key { 15.0 } else { 0.0 })
                + (if is_foreign_key { 15.0 } else { 0.0 })
                + (if is_unique && !is_primary_key && !is_foreign_key {
                    22.0
                } else {
                    0.0
                });
            let width = estimate_column_width(name, decl_type, idx, &result.rows, key_icon_px);
            DataGridColumn {
                key: name.clone().into(),
                label: name.clone().into(),
                data_type: decl_type
                    .filter(|t| !t.is_empty())
                    .map(|t| t.to_string().into()),
                width,
                min_width: 56.0,
                max_width: 560.0,
                align,
                sortable,
                is_primary_key,
                is_foreign_key,
                is_unique,
                not_null,
                fk_display,
                fk_target,
                editable: editable
                    && structure.is_some_and(|s| !s.is_view)
                    && exact.is_some_and(|c| !c.generated),
            }
        })
        .collect();

    let source = Arc::new(SqliteCells {
        page: result.clone(),
        backend: table.and_then(|t| {
            Some((
                t.backend_page.clone()?,
                t.backend_edits.as_ref()?.current.clone(),
            ))
        }),
        edits: table
            .map(|t| t.pending_edits.grid_lookup())
            .unwrap_or_default(),
    });
    let sort = sort.map(|(col, dir)| DataGridSort {
        column: col.to_string().into(),
        direction: match dir {
            SqliteSortDirection::Asc => DataGridSortDirection::Asc,
            SqliteSortDirection::Desc => DataGridSortDirection::Desc,
        },
    });

    Arc::new(DataGridSnapshot {
        columns,
        source: Some(source),
        rows: Vec::new(),
        row_keys: Vec::new(),
        sort,
        empty_label,
        show_row_numbers: true,
    })
}

pub fn structure_columns_snapshot(
    structure: &SqliteTableStructure,
    empty_label: SharedString,
) -> Arc<DataGridSnapshot> {
    let plain = |key: &'static str,
                 label: &'static str,
                 width: f32,
                 min_width: f32,
                 max_width: f32,
                 align: DataGridAlign| DataGridColumn {
        key: key.into(),
        label: label.into(),
        data_type: None,
        width,
        min_width,
        max_width,
        align,
        sortable: false,
        is_primary_key: false,
        is_foreign_key: false,
        is_unique: false,
        not_null: false,
        fk_display: None,
        fk_target: None,
        editable: false,
    };
    let columns = vec![
        plain("name", "Column", 180.0, 90.0, 400.0, DataGridAlign::Left),
        plain("type", "Type", 120.0, 72.0, 240.0, DataGridAlign::Left),
        plain("key", "Key", 150.0, 80.0, 320.0, DataGridAlign::Left),
        plain(
            "nullable",
            "Nullable",
            100.0,
            72.0,
            160.0,
            DataGridAlign::Center,
        ),
        plain(
            "default",
            "Default",
            180.0,
            80.0,
            360.0,
            DataGridAlign::Left,
        ),
    ];

    let unique = unique_columns(structure);
    let rows = structure
        .columns
        .iter()
        .map(|col| {
            let is_unique = !unique.is_empty() && unique.contains(&col.name.to_ascii_lowercase());
            let mut key_parts = Vec::new();
            if col.primary_key > 0 {
                key_parts.push(if col.foreign_key.is_some() {
                    "PK".to_string()
                } else {
                    "PRIMARY KEY".to_string()
                });
            }
            if let Some(fk) = &col.foreign_key {
                key_parts.push(format!("FK → {}", fk.trim_end_matches('.')));
            }
            if is_unique && col.primary_key == 0 {
                key_parts.push("UNIQUE".to_string());
            }
            let key_label = if key_parts.is_empty() {
                "—".to_string()
            } else {
                key_parts.join(" · ")
            };
            let nullable = if col.not_null { "NOT NULL" } else { "NULL" };
            let default_cell = match &col.default_value {
                Some(def) => DataGridCell::new_typed(
                    DataGridCellKind::Text,
                    def.clone().into(),
                    Some(def.clone().into()),
                ),
                None => DataGridCell::new_typed(DataGridCellKind::Null, "NULL".into(), None),
            };
            vec![
                DataGridCell::new_typed(
                    DataGridCellKind::Text,
                    col.name.clone().into(),
                    Some(col.name.clone().into()),
                ),
                DataGridCell::new_typed(
                    DataGridCellKind::Timestamp,
                    if col.data_type.is_empty() {
                        "ANY".into()
                    } else {
                        col.data_type.clone().into()
                    },
                    Some(col.data_type.clone().into()),
                ),
                DataGridCell::new_typed(
                    if col.primary_key > 0 {
                        DataGridCellKind::Int
                    } else if col.foreign_key.is_some() {
                        DataGridCellKind::Json
                    } else {
                        DataGridCellKind::Text
                    },
                    key_label.clone().into(),
                    Some(key_label.into()),
                ),
                DataGridCell::new_typed(
                    if col.not_null {
                        DataGridCellKind::Bool
                    } else {
                        DataGridCellKind::Null
                    },
                    nullable.into(),
                    Some(nullable.into()),
                ),
                default_cell,
            ]
        })
        .collect();

    Arc::new(DataGridSnapshot {
        columns,
        rows,
        source: None,
        row_keys: Vec::new(),
        sort: None,
        empty_label,
        show_row_numbers: true,
    })
}

fn estimate_column_width(
    name: &str,
    decl_type: Option<&str>,
    col_idx: usize,
    rows: &[Arc<[SqliteValue]>],
    extra_header_px: f32,
) -> f32 {
    // Header renders a compact normalized type chip (at most ~6 chars), so
    // verbose SQL declarations like `TIMESTAMP WITH TIME ZONE` should not bloat width.
    let type_chars = decl_type
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map_or(0, |t| t.chars().count().min(6) + 2);
    let header_chars = name.chars().count() + type_chars;
    let sample_chars = rows
        .iter()
        .take(24)
        .filter_map(|row| row.get(col_idx))
        .map(|val| match val {
            SqliteValue::Null => 4,
            SqliteValue::Integer(n) => n.to_string().len(),
            SqliteValue::Real(f) => f.to_string().len(),
            SqliteValue::Blob(_) | SqliteValue::Deferred { .. } => 14,
            SqliteValue::Text(s) => s.chars().take(40).count(),
        })
        .max()
        .unwrap_or(0);
    let chars = header_chars.max(sample_chars).clamp(5, 34);
    (chars as f32 * 7.2 + 18.0 + extra_header_px).clamp(64.0, 260.0)
}
