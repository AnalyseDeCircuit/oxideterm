// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use rusqlite::types::ValueRef;
use serde::{Deserialize, Serialize};
use std::{path::PathBuf, sync::Arc};

/// Typed SQLite value preserving exact storage class without lossy JSON coercion.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SqliteValue {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
    Deferred { bytes: usize, blob: bool },
}

impl SqliteValue {
    // Strict database reads must reject invalid text, not validate it and
    // then ask the lossy conversion to scan the same bytes again.
    pub(crate) fn read(value: ValueRef<'_>) -> Result<Self, simdutf8::compat::Utf8Error> {
        match value {
            ValueRef::Text(bytes) => Ok(Self::Text(simdutf8::compat::from_utf8(bytes)?.to_owned())),
            other => Ok(Self::from_value_ref(other)),
        }
    }

    pub fn from_value_ref(value: ValueRef<'_>) -> Self {
        match value {
            ValueRef::Null => Self::Null,
            ValueRef::Integer(v) => Self::Integer(v),
            ValueRef::Real(v) => Self::Real(v),
            ValueRef::Text(bytes) => Self::Text(String::from_utf8_lossy(bytes).into_owned()),
            ValueRef::Blob(bytes) => Self::Blob(bytes.to_vec()),
        }
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Null => "NULL",
            Self::Integer(_) => "INTEGER",
            Self::Real(_) => "REAL",
            Self::Text(text) if looks_like_json(text) => "JSON",
            Self::Text(_) => "TEXT",
            Self::Blob(_) | Self::Deferred { blob: true, .. } => "BLOB",
            Self::Deferred { .. } => "TEXT",
        }
    }

    pub fn byte_len(&self) -> usize {
        match self {
            Self::Null => 0,
            Self::Integer(_) | Self::Real(_) => 8,
            Self::Text(text) => text.len(),
            Self::Blob(bytes) => bytes.len(),
            Self::Deferred { bytes, .. } => *bytes,
        }
    }

    pub fn display_raw(&self) -> String {
        match self {
            Self::Null => "NULL".to_string(),
            Self::Integer(v) => v.to_string(),
            Self::Real(v) => v.to_string(),
            Self::Text(text) => text.clone(),
            Self::Blob(bytes) => format_bytes_hex(bytes),
            Self::Deferred { bytes, .. } => format!("⟨{} · {bytes} B⟩", self.type_name()),
        }
    }

    pub fn predicate_literal(&self) -> String {
        if let Self::Text(s) = self
            && memchr::memchr(0, s.as_bytes()).is_some()
        {
            return format!("CAST({} AS TEXT)", blob_literal(s.as_bytes()));
        }
        self.sql_literal()
    }

    pub fn sql_literal(&self) -> String {
        match self {
            Self::Deferred { .. } => "/* … */".to_string(),
            Self::Null => "NULL".to_string(),
            Self::Integer(v) => v.to_string(),
            Self::Real(v) => {
                if v.is_finite() {
                    v.to_string()
                } else {
                    "NULL".to_string()
                }
            }
            Self::Text(text) => text_literal(text),
            Self::Blob(bytes) => blob_literal(bytes),
        }
    }
}

pub(crate) fn text_literal(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('\'');
    let mut start = 0;
    for at in memchr::memchr_iter(b'\'', text.as_bytes()) {
        out.push_str(&text[start..=at]);
        out.push('\'');
        start = at + 1;
    }
    out.push_str(&text[start..]);
    out.push('\'');
    out
}

pub fn encode_hex(bytes: &[u8]) -> String {
    hex_simd::encode_to_string(bytes, hex_simd::AsciiCase::Upper)
}

pub(crate) fn blob_literal(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2 + 3);
    out.push_str("X'");
    hex_simd::encode_append(bytes, &mut out, hex_simd::AsciiCase::Upper);
    out.push('\'');
    out
}

pub fn looks_like_json(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.len() < 2 {
        return false;
    }
    let starts_json = (trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']'));
    starts_json && serde_json::from_str::<serde_json::Value>(trimmed).is_ok()
}

pub fn format_value_pretty_json(value: &SqliteValue) -> String {
    match value {
        SqliteValue::Text(text) => serde_json::from_str::<serde_json::Value>(text.trim())
            .and_then(|parsed| serde_json::to_string_pretty(&parsed))
            .unwrap_or_else(|_| text.clone()),
        other => other.display_raw(),
    }
}

pub fn format_value_hex(value: &SqliteValue) -> String {
    match value {
        SqliteValue::Deferred { .. } => value.display_raw(),
        SqliteValue::Null => "NULL".to_string(),
        SqliteValue::Blob(bytes) => format_bytes_hex(bytes),
        SqliteValue::Text(text) => format_bytes_hex(text.as_bytes()),
        SqliteValue::Integer(v) => format_bytes_hex(&v.to_be_bytes()),
        SqliteValue::Real(v) => format_bytes_hex(&v.to_be_bytes()),
    }
}

fn format_bytes_hex(bytes: &[u8]) -> String {
    use hex_simd::{AsOut, AsciiCase};
    const MAX_HEX_BYTES: usize = 64 * 1024;
    const ROW_BYTES: usize = 16;
    // Offset, spaced hex pairs, group separators, ASCII and newline.
    const LINE_BYTES: usize = 8 + ROW_BYTES * 3 + 2 + ROW_BYTES + 1;
    let slice = &bytes[..bytes.len().min(MAX_HEX_BYTES)];
    let mut out = String::with_capacity(slice.len().div_ceil(ROW_BYTES) * LINE_BYTES);
    let mut digits = [0u8; ROW_BYTES * 2];
    for (row_idx, chunk) in slice.chunks(ROW_BYTES).enumerate() {
        use std::fmt::Write;
        if row_idx > 0 {
            out.push('\n');
        }
        let _ = write!(&mut out, "{:06X}  ", row_idx * ROW_BYTES);
        let hex = hex_simd::encode(chunk, digits.as_mut_slice().as_out(), AsciiCase::Upper);
        for i in 0..ROW_BYTES {
            if i == ROW_BYTES / 2 {
                out.push(' ');
            }
            if i < chunk.len() {
                out.push(hex[2 * i] as char);
                out.push(hex[2 * i + 1] as char);
                out.push(' ');
            } else {
                out.push_str("   ");
            }
        }
        out.push(' ');
        for &byte in chunk {
            let ch = if (0x20..=0x7E).contains(&byte) {
                byte as char
            } else {
                '.'
            };
            out.push(ch);
        }
    }
    if bytes.len() > MAX_HEX_BYTES {
        use std::fmt::Write;
        let _ = write!(
            &mut out,
            "\n… ({} more bytes omitted)",
            bytes.len() - MAX_HEX_BYTES
        );
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqliteObjectKind {
    Table,
    View,
    Index,
    Trigger,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqliteObjectEntry {
    pub kind: SqliteObjectKind,
    pub name: String,
    pub table_name: Option<String>,
    pub row_count: Option<u64>,
    pub columns: Vec<SqliteColumnInfo>,
    pub ddl: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqliteColumnInfo {
    pub cid: i64,
    pub name: String,
    pub data_type: String,
    pub not_null: bool,
    pub default_value: Option<String>,
    pub primary_key: i64,
    pub generated: bool,
    pub foreign_key: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqliteIndexInfo {
    pub name: String,
    pub unique: bool,
    pub origin: String,
    pub columns: Vec<String>,
    pub partial: bool,
    pub ddl: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqliteForeignKeyInfo {
    pub id: i64,
    pub from_column: String,
    pub to_table: String,
    pub to_column: String,
    pub on_update: String,
    pub on_delete: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqliteTableStructure {
    pub name: String,
    pub is_view: bool,
    pub rowid_alias: Option<String>,
    pub key_columns: Vec<String>,
    pub schema_version: i64,
    pub columns: Vec<SqliteColumnInfo>,
    pub indexes: Vec<SqliteIndexInfo>,
    pub foreign_keys: Vec<SqliteForeignKeyInfo>,
    pub ddl: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SqliteSchemaOverview {
    pub tables: Vec<SqliteObjectEntry>,
    pub views: Vec<SqliteObjectEntry>,
    pub indexes: Vec<SqliteObjectEntry>,
    pub triggers: Vec<SqliteObjectEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqlitePragmaInfo {
    pub path: PathBuf,
    pub file_size_bytes: u64,
    pub sqlite_version: String,
    pub journal_mode: String,
    pub foreign_keys: bool,
    pub page_size: i64,
    pub page_count: i64,
    pub encoding: String,
    pub schema_version: i64,
    pub busy_timeout_ms: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqliteSortDirection {
    Asc,
    Desc,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqliteTableBrowseRequest {
    pub table: String,
    pub where_clause: Option<String>,
    pub sort_column: Option<String>,
    pub sort_direction: SqliteSortDirection,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RowIdentity {
    pub(crate) table: Arc<SqliteTableStructure>,
    pub(crate) keys: Vec<(String, SqliteValue)>,
    pub(crate) original: Arc<[SqliteValue]>,
    pub(crate) version: (i64, u64),
}

impl RowIdentity {
    pub fn same_key(&self, other: &Self) -> bool {
        self.table.name == other.table.name && self.keys == other.keys
    }
    pub fn editable(&self, column: &str) -> bool {
        self.table
            .columns
            .iter()
            .any(|c| c.name == column && !c.generated)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SqliteResultSet {
    pub rerun_sql: Option<String>,
    pub columns: Vec<String>,
    pub column_types: Vec<Option<String>>,
    pub rows: Vec<Arc<[SqliteValue]>>,
    pub identities: Vec<Option<Arc<RowIdentity>>>,
    pub total_rows: Option<u64>,
    pub duration_ms: f64,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqliteExplainRow {
    pub id: i64,
    pub parent: i64,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SqliteQueryOutcome {
    pub results: Vec<SqliteResultSet>,
    pub changed: bool,
    pub rows_affected: usize,
    pub statements_executed: usize,
    pub duration_ms: f64,
    pub message: String,
}
