// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{DbObjectPath, DbValue};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

pub const DEFAULT_MAX_INLINE_CELL_BYTES: usize = 4096;

fn inline_limit() -> usize {
    DEFAULT_MAX_INLINE_CELL_BYTES
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DbSortDirection {
    #[default]
    Asc,
    Desc,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbTableBrowseRequest {
    pub table: DbObjectPath,
    pub where_clause: Option<String>,
    pub sort_column: Option<String>,
    #[serde(default)]
    pub sort_direction: DbSortDirection,
    pub limit: usize,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "inline_limit")]
    pub max_inline_cell_bytes: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbRowIdentity {
    pub table: DbObjectPath,
    pub keys: Vec<(String, DbValue)>,
    /// Opaque driver version to return unchanged with reads and edits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_version: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbResultSet {
    pub columns: Vec<String>,
    pub column_types: Vec<Option<String>>,
    pub rows: Vec<Arc<[DbValue]>>,
    pub identities: Vec<Option<Arc<DbRowIdentity>>>,
    pub total_rows: Option<u64>,
    pub duration_ms: f64,
    pub truncated: bool,
    pub rerun_sql: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbQueryRequest {
    pub sql: String,
    /// UTF-8 byte offset for current-statement execution; absent runs the script.
    pub cursor_offset: Option<usize>,
    #[serde(default = "inline_limit")]
    pub max_inline_cell_bytes: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbQueryOutcome {
    pub results: Vec<DbResultSet>,
    pub changed: bool,
    pub rows_affected: usize,
    pub statements_executed: usize,
    pub duration_ms: f64,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbExplainRow {
    pub id: i64,
    pub parent: i64,
    pub detail: String,
}
