// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::model::{SqliteResultSet, SqliteValue};
use crate::query::quote_sqlite_ident;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportFormat {
    Csv,
    Json,
    SqlInsert,
}

pub fn format_export(result: &SqliteResultSet, table_name: &str, format: ExportFormat) -> String {
    match format {
        ExportFormat::Csv => format_csv(result),
        ExportFormat::Json => format_json(result),
        ExportFormat::SqlInsert => format_sql_insert(result, table_name),
    }
}

fn csv_escape(field: &str) -> String {
    if field.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

fn format_csv(result: &SqliteResultSet) -> String {
    let mut lines = Vec::with_capacity(result.rows.len() + 1);
    lines.push(
        result
            .columns
            .iter()
            .map(|col| csv_escape(col))
            .collect::<Vec<_>>()
            .join(","),
    );
    for row in &result.rows {
        let cells = row
            .iter()
            .map(|val| match val {
                SqliteValue::Null => String::new(),
                other => csv_escape(&other.display_raw()),
            })
            .collect::<Vec<_>>()
            .join(",");
        lines.push(cells);
    }
    lines.join("\n")
}

fn format_json(result: &SqliteResultSet) -> String {
    let records: Vec<serde_json::Value> = result
        .rows
        .iter()
        .map(|row| {
            let mut map = serde_json::Map::with_capacity(result.columns.len());
            for (col, val) in result.columns.iter().zip(row.iter()) {
                let json_val = match val {
                    SqliteValue::Null => serde_json::Value::Null,
                    SqliteValue::Integer(n) => serde_json::json!(n),
                    SqliteValue::Real(f) => serde_json::json!(f),
                    SqliteValue::Text(s) => serde_json::Value::String(s.clone()),
                    SqliteValue::Blob(bytes) => {
                        let hex: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
                        serde_json::Value::String(format!("0x{hex}"))
                    }
                };
                map.insert(col.clone(), json_val);
            }
            serde_json::Value::Object(map)
        })
        .collect();
    serde_json::to_string_pretty(&records).unwrap_or_else(|_| "[]".to_string())
}

fn format_sql_insert(result: &SqliteResultSet, table_name: &str) -> String {
    let quoted_table = quote_sqlite_ident(table_name);
    let cols = result
        .columns
        .iter()
        .map(|col| quote_sqlite_ident(col))
        .collect::<Vec<_>>()
        .join(", ");
    result
        .rows
        .iter()
        .map(|row| {
            let vals = row
                .iter()
                .map(SqliteValue::sql_literal)
                .collect::<Vec<_>>()
                .join(", ");
            format!("INSERT INTO {quoted_table} ({cols}) VALUES ({vals});")
        })
        .collect::<Vec<_>>()
        .join("\n")
}
