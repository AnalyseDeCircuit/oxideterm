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

fn column_align(
    decl_type: Option<&str>,
    col_idx: usize,
    rows: &[Vec<SqliteValue>],
) -> DataGridAlign {
    let decl = decl_type.unwrap_or("").to_ascii_uppercase();
    if decl.contains("INT")
        || decl.contains("REAL")
        || decl.contains("FLOA")
        || decl.contains("DOUB")
        || decl.contains("NUM")
        || decl.contains("DEC")
    {
        return DataGridAlign::Right;
    }
    if rows
        .iter()
        .take(16)
        .filter_map(|r| r.get(col_idx))
        .find(|v| !matches!(v, SqliteValue::Null))
        .is_some_and(|v| matches!(v, SqliteValue::Integer(_) | SqliteValue::Real(_)))
    {
        return DataGridAlign::Right;
    }
    DataGridAlign::Left
}

pub fn result_set_to_snapshot(
    result: &SqliteResultSet,
    sort: Option<(&str, SqliteSortDirection)>,
    pending: Option<&PendingEditBatch>,
    sortable: bool,
    empty_label: SharedString,
) -> Arc<DataGridSnapshot> {
    let columns: Vec<DataGridColumn> = result
        .columns
        .iter()
        .enumerate()
        .map(|(idx, name)| {
            let decl_type = result.column_types.get(idx).and_then(|t| t.as_deref());
            let align = column_align(decl_type, idx, &result.rows);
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
            }
        })
        .collect();

    let mut rows = Vec::with_capacity(result.rows.len());
    let mut row_keys = Vec::with_capacity(result.rows.len());
    for (row_idx, raw_row) in result.rows.iter().enumerate() {
        let rowid = result.rowids.get(row_idx).copied().flatten();
        let is_deleted = rowid.is_some_and(|id| pending.is_some_and(|p| p.deletes.contains(&id)));
        let mut cells = Vec::with_capacity(raw_row.len());
        for (col_idx, raw_val) in raw_row.iter().enumerate() {
            let col_name = result
                .columns
                .get(col_idx)
                .map(String::as_str)
                .unwrap_or("");
            let decl_type = result.column_types.get(col_idx).and_then(|t| t.as_deref());
            let effective_val = rowid
                .and_then(|id| {
                    pending.and_then(|p| {
                        p.updates
                            .iter()
                            .find(|u| u.rowid == id && u.column == col_name)
                            .map(|u| &u.value)
                    })
                })
                .unwrap_or(raw_val);
            let mut cell = sqlite_value_to_grid_cell(effective_val, decl_type);
            if is_deleted {
                cell.display = format!("[DEL] {}", cell.display).into();
            } else if rowid.is_some_and(|id| {
                pending.is_some_and(|p| {
                    p.updates
                        .iter()
                        .any(|u| u.rowid == id && u.column == col_name)
                })
            }) {
                cell.display = format!("● {}", cell.display).into();
            }
            cells.push(cell);
        }
        row_keys.push(rowid.map(serde_json::Value::from));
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
    rows: &[Vec<SqliteValue>],
) -> f32 {
    let header_chars = name.chars().count() + decl_type.map_or(0, |t| t.chars().count() + 2);
    let sample_chars = rows
        .iter()
        .take(24)
        .filter_map(|row| row.get(col_idx))
        .map(|val| match val {
            SqliteValue::Null => 4,
            SqliteValue::Integer(n) => n.to_string().len(),
            SqliteValue::Real(f) => f.to_string().len(),
            SqliteValue::Blob(_) => 14,
            SqliteValue::Text(s) => s.chars().take(40).count(),
        })
        .max()
        .unwrap_or(0);
    let chars = header_chars.max(sample_chars).clamp(8, 38);
    (chars as f32 * 8.2 + 28.0).clamp(90.0, 320.0)
}
