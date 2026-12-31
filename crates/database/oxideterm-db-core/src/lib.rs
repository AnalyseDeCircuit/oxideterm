// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Engine-independent database workbench contracts for local and plugin drivers.

mod backend;
mod capabilities;
mod error;
mod mutation;
mod query;
mod schema;
mod value;

#[cfg(test)]
mod tests;

pub use backend::DatabaseBackend;
pub use capabilities::{
    DbActionResult, DbCapabilities, DbDialectInfo, DbKeyValueMetric, DbMaintenanceActionDef,
};
pub use error::{DbError, DbErrorCode};
pub use mutation::{DbMutationBatch, DbMutationResult, DbRowDelete, DbRowInsert, DbRowUpdate};
pub use query::{
    DEFAULT_MAX_INLINE_CELL_BYTES, DbExplainRow, DbQueryOutcome, DbQueryRequest, DbResultSet,
    DbRowIdentity, DbSortDirection, DbTableBrowseRequest,
};
pub use schema::{
    DbColumnInfo, DbForeignKeyInfo, DbIndexInfo, DbObjectEntry, DbObjectKind, DbObjectPath,
    DbTableStructure,
};
pub use value::DbValue;
