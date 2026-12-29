// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::SharedString;
use oxideterm_gpui_datagrid::{
    DataGridAlign, DataGridCell, DataGridCellKind, DataGridColumn, DataGridSnapshot, DataGridSort,
    DataGridSortDirection,
};
use oxideterm_sqlite::{
    PendingEditBatch, SqliteResultSet, SqliteSortDirection, SqliteTableStructure, SqliteValue,
    looks_like_json,
};
use std::sync::Arc;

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
            let display = single_line_preview(text, 220);
            DataGridCell::new_typed(kind, display.into(), Some(text.clone().into()))
        }
        SqliteValue::Blob(bytes) => {
            let label = format_blob_chip(bytes.len());
            let hex: String = bytes.iter().take(128).map(|b| format!("{b:02X}")).collect();
            DataGridCell::new_typed(
                DataGridCellKind::Binary,
                label.into(),
                Some(format!("0x{hex}").into()),
            )
        }
    }
}

fn single_line_preview(raw: &str, limit: usize) -> String {
    let end = raw.char_indices().nth(limit).map(|(i, _)| i);
    let prefix = &raw[..end.unwrap_or(raw.len())];
    let mut line = prefix.replace("\r\n", " ").replace(['\n', '\r', '\t'], " ");
    if end.is_some() {
        line.push('…');
    }
    line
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

pub(super) fn grid_row(
    result: &SqliteResultSet,
    raw_row: &[SqliteValue],
    edit: Option<(bool, &std::collections::BTreeMap<String, SqliteValue>)>,
) -> Vec<DataGridCell> {
    let is_deleted = edit.is_some_and(|(deleted, _)| deleted);
    let mut cells = Vec::with_capacity(raw_row.len());
    for (col_idx, raw_val) in raw_row.iter().enumerate() {
        let col_name = result
            .columns
            .get(col_idx)
            .map(String::as_str)
            .unwrap_or("");
        let decl_type = result.column_types.get(col_idx).and_then(|t| t.as_deref());
        let changed = edit.and_then(|(_, changes)| changes.get(col_name));
        let mut cell = sqlite_value_to_grid_cell(changed.unwrap_or(raw_val), decl_type);
        if is_deleted {
            cell.display = format!("[DEL] {}", cell.display).into();
        } else if changed.is_some() {
            cell.display = format!("● {}", cell.display).into();
        }
        cells.push(cell);
    }
    cells
}

pub fn result_set_to_snapshot(
    result: &SqliteResultSet,
    sort: Option<(&str, SqliteSortDirection)>,
    pending: Option<&PendingEditBatch>,
    sortable: bool,
    structure: Option<&SqliteTableStructure>,
    editable: bool,
    empty_label: SharedString,
) -> Arc<DataGridSnapshot> {
    let columns: Vec<DataGridColumn> = result
        .columns
        .iter()
        .enumerate()
        .map(|(idx, name)| {
            let decl_type = result.column_types.get(idx).and_then(|t| t.as_deref());
            let align = column_align(decl_type);
            let width = estimate_column_width(name, decl_type, idx, &result.rows);
            DataGridColumn {
                key: name.clone().into(),
                label: name.clone().into(),
                data_type: decl_type
                    .filter(|t| !t.is_empty())
                    .map(|t| t.to_string().into()),
                width,
                min_width: 72.0,
                max_width: 560.0,
                align,
                sortable,
                fk_target: structure
                    .and_then(|s| foreign_key_target(s, name))
                    .map(|fk| {
                        if fk.to_column.is_empty() {
                            fk.to_table.clone().into()
                        } else {
                            format!("{}.{}", fk.to_table, fk.to_column).into()
                        }
                    }),
                editable: editable
                    && structure.is_some_and(|s| {
                        !s.is_view && s.columns.iter().any(|c| c.name == *name && !c.generated)
                    }),
            }
        })
        .collect();

    let lookup = pending.map(PendingEditBatch::grid_lookup);
    let mut rows = Vec::with_capacity(result.rows.len());
    let mut row_keys = Vec::with_capacity(result.rows.len());
    for (row_idx, raw_row) in result.rows.iter().enumerate() {
        let identity = result.identities.get(row_idx).and_then(|k| k.as_deref());
        let edit = identity.and_then(|key| lookup.as_ref().and_then(|find| find(key)));
        let cells = grid_row(result, raw_row, edit);
        row_keys.push(None);
        rows.push(cells);
    }

    let sort = sort.map(|(col, dir)| DataGridSort {
        column: col.to_string().into(),
        direction: match dir {
            SqliteSortDirection::Asc => DataGridSortDirection::Asc,
            SqliteSortDirection::Desc => DataGridSortDirection::Desc,
        },
    });

    Arc::new(DataGridSnapshot {
        columns,
        rows,
        row_keys,
        sort,
        empty_label,
        show_row_numbers: true,
    })
}

pub fn structure_columns_snapshot(
    structure: &SqliteTableStructure,
    empty_label: SharedString,
) -> Arc<DataGridSnapshot> {
    let columns = vec![
        DataGridColumn {
            key: "name".into(),
            label: "Column".into(),
            data_type: None,
            width: 180.0,
            min_width: 90.0,
            max_width: 400.0,
            align: DataGridAlign::Left,
            sortable: false,
            fk_target: None,
            editable: false,
        },
        DataGridColumn {
            key: "type".into(),
            label: "Type".into(),
            data_type: None,
            width: 120.0,
            min_width: 72.0,
            max_width: 240.0,
            align: DataGridAlign::Left,
            sortable: false,
            fk_target: None,
            editable: false,
        },
        DataGridColumn {
            key: "key".into(),
            label: "Key".into(),
            data_type: None,
            width: 150.0,
            min_width: 80.0,
            max_width: 320.0,
            align: DataGridAlign::Left,
            sortable: false,
            fk_target: None,
            editable: false,
        },
        DataGridColumn {
            key: "nullable".into(),
            label: "Nullable".into(),
            data_type: None,
            width: 100.0,
            min_width: 72.0,
            max_width: 160.0,
            align: DataGridAlign::Center,
            sortable: false,
            fk_target: None,
            editable: false,
        },
        DataGridColumn {
            key: "default".into(),
            label: "Default".into(),
            data_type: None,
            width: 180.0,
            min_width: 80.0,
            max_width: 360.0,
            align: DataGridAlign::Left,
            sortable: false,
            fk_target: None,
            editable: false,
        },
    ];

    let rows = structure
        .columns
        .iter()
        .map(|col| {
            let key_label = if col.primary_key > 0 {
                if let Some(fk) = &col.foreign_key {
                    format!("PK · FK → {fk}")
                } else {
                    "PRIMARY KEY".to_string()
                }
            } else if let Some(fk) = &col.foreign_key {
                format!("FK → {fk}")
            } else {
                "—".to_string()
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
    let chars = header_chars.max(sample_chars).clamp(8, 38);
    (chars as f32 * 8.2 + 28.0).clamp(90.0, 320.0)
}
