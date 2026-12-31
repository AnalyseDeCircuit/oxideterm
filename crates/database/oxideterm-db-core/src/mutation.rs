// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{DbObjectPath, DbRowIdentity, DbValue};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbRowUpdate {
    pub identity: DbRowIdentity,
    pub changes: Vec<(String, DbValue)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbRowInsert {
    pub table: DbObjectPath,
    pub values: Vec<(String, DbValue)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbRowDelete {
    pub identity: DbRowIdentity,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DbMutationBatch {
    pub updates: Vec<DbRowUpdate>,
    pub inserts: Vec<DbRowInsert>,
    pub deletes: Vec<DbRowDelete>,
    pub dry_run: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbMutationResult {
    pub rows_affected: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview_sql: Option<String>,
}
