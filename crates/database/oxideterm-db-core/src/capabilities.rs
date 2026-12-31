// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::DbResultSet;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DbCapabilities {
    pub engine_id: String,
    pub engine_name: String,
    pub engine_version: Option<String>,
    pub read_only: bool,
    pub has_catalogs: bool,
    pub has_schemas: bool,
    pub lazy_schema_tree: bool,
    pub inline_edit: bool,
    pub insert_row: bool,
    pub delete_row: bool,
    pub ddl_edit: bool,
    pub sql_console: bool,
    pub multi_statement: bool,
    pub explain: bool,
    pub cancel_query: bool,
    pub er_diagram: bool,
    pub import_export: bool,
    pub transactions: bool,
    pub dialect: DbDialectInfo,
    pub maintenance_actions: Vec<DbMaintenanceActionDef>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DbDialectInfo {
    pub identifier_quote: String,
    pub parameter_style: String,
    pub supports_returning: bool,
    pub extra_keywords: Vec<String>,
    pub extra_functions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbMaintenanceActionDef {
    pub id: String,
    pub label: String,
    pub requires_write: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbKeyValueMetric {
    pub key: String,
    pub label: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DbActionResult {
    pub message: String,
    pub metrics: Vec<DbKeyValueMetric>,
    pub results: Vec<DbResultSet>,
}
