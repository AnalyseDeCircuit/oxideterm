// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    DbActionResult, DbCapabilities, DbError, DbExplainRow, DbKeyValueMetric, DbMutationBatch,
    DbMutationResult, DbObjectEntry, DbObjectPath, DbQueryOutcome, DbQueryRequest, DbResultSet,
    DbRowIdentity, DbTableBrowseRequest, DbTableStructure, DbValue,
};
use async_trait::async_trait;

/// One session per workbench. Cancellation must not queue behind the active query.
#[async_trait]
pub trait DatabaseBackend: Send + Sync + 'static {
    fn session_id(&self) -> &str;
    fn capabilities(&self) -> &DbCapabilities;

    async fn introspect_schema(
        &self,
        parent: Option<DbObjectPath>,
    ) -> Result<Vec<DbObjectEntry>, DbError>;

    async fn table_structure(&self, target: &DbObjectPath) -> Result<DbTableStructure, DbError>;

    async fn browse_table(&self, request: DbTableBrowseRequest) -> Result<DbResultSet, DbError>;

    async fn read_deferred_cell(
        &self,
        target: &DbObjectPath,
        identity: &DbRowIdentity,
        column: &str,
        token: Option<&str>,
    ) -> Result<DbValue, DbError>;

    async fn execute_query(&self, request: DbQueryRequest) -> Result<DbQueryOutcome, DbError>;

    async fn cancel_active_query(&self) -> Result<(), DbError>;

    async fn apply_mutations(&self, batch: DbMutationBatch) -> Result<DbMutationResult, DbError>;

    async fn explain(&self, sql: &str) -> Result<Vec<DbExplainRow>, DbError>;

    async fn run_maintenance_action(
        &self,
        action_id: &str,
        params: serde_json::Value,
    ) -> Result<DbActionResult, DbError>;

    async fn overview_metrics(&self) -> Result<Vec<DbKeyValueMetric>, DbError>;

    async fn close(&self) -> Result<(), DbError>;
}
