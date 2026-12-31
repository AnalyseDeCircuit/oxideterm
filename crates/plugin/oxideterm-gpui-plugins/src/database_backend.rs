// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Database driver commands for one workbench session.

use std::{
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

use async_trait::async_trait;
use oxideterm_db_core::{
    DatabaseBackend, DbActionResult, DbCapabilities, DbError, DbErrorCode, DbExplainRow,
    DbKeyValueMetric, DbMutationBatch, DbMutationResult, DbObjectEntry, DbObjectPath,
    DbQueryOutcome, DbQueryRequest, DbResultSet, DbRowIdentity, DbTableBrowseRequest,
    DbTableStructure, DbValue,
};
use oxideterm_plugin_protocol::{PluginError, PluginResponseResult, zeroize_json_value};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::{runtime::Handle, sync::OwnedMutexGuard};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroize;

use crate::{
    plugin_entity::NATIVE_PLUGIN_LIFECYCLE_TIMEOUT,
    plugin_runtime::{NativePluginRuntimeHost, SharedRuntimeHost},
};

const DRIVER_TIMEOUT: Duration = Duration::from_secs(60);

/// The transport takes ownership of credentials and must wipe them on every exit path.
#[async_trait]
pub trait PluginDbTransport: Send + Sync + 'static {
    async fn dispatch_command(
        &self,
        command: &str,
        args: Value,
        timeout: Duration,
    ) -> Result<Value, DbError>;

    async fn cancel_request(&self, request_id: &str) -> Result<(), DbError>;
}

/// Keep routing metadata out of the driver's connection fields.
pub struct PluginDbConnectParams {
    pub command_prefix: Option<String>,
    args: SensitiveJson,
}

impl PluginDbConnectParams {
    pub fn new(args: Value, command_prefix: Option<String>) -> Self {
        Self {
            command_prefix,
            args: SensitiveJson(args),
        }
    }
}

struct SensitiveJson(Value);

impl Drop for SensitiveJson {
    fn drop(&mut self) {
        zeroize_json_value(&mut self.0);
    }
}

struct ActiveQuery {
    id: String,
    cancel: CancellationToken,
}

/// A transport is bound to one session on the process generation that opened it.
pub struct HostPluginDbTransport {
    host: SharedRuntimeHost,
    runtime: Handle,
    plugin_id: String,
    generation: u64,
    active: Mutex<Weak<ActiveQuery>>,
}

impl HostPluginDbTransport {
    pub fn new(
        host: SharedRuntimeHost,
        plugin_id: String,
        generation: u64,
        runtime: Handle,
    ) -> Self {
        Self {
            host,
            runtime,
            plugin_id,
            generation,
            active: Mutex::default(),
        }
    }
}

fn connection_lost() -> DbError {
    DbError::new(DbErrorCode::ConnectionLost, "Database driver disconnected")
}

fn invalid_response() -> DbError {
    DbError::new(DbErrorCode::Internal, "Invalid database driver response")
}

fn driver_error(error: PluginError) -> DbError {
    let code = DbErrorCode::deserialize(Value::String(error.code)).unwrap_or(DbErrorCode::Internal);
    DbError::new(code, error.message)
}

#[async_trait]
impl PluginDbTransport for HostPluginDbTransport {
    async fn dispatch_command(
        &self,
        command: &str,
        args: Value,
        timeout: Duration,
    ) -> Result<Value, DbError> {
        // The process request owner takes over only after the host lock is acquired.
        let mut pending = SensitiveJson(args);
        let host = self.host.clone();
        let plugin_id = self.plugin_id.clone();
        let generation = self.generation;
        let is_cancel = command.ends_with(".query.cancel");
        let query = if command.ends_with(".query.execute") {
            let query = Arc::new(ActiveQuery {
                id: pending.0["requestId"]
                    .as_str()
                    .ok_or_else(invalid_response)?
                    .into(),
                cancel: CancellationToken::new(),
            });
            *self.active.lock().unwrap() = Arc::downgrade(&query);
            Some(query)
        } else {
            None
        };
        let command = command.to_owned();
        let dispatch = move |mut host: OwnedMutexGuard<NativePluginRuntimeHost>| async move {
            if host.process_generation(&plugin_id) != Some(generation) {
                return Err(connection_lost());
            }
            let reply = host
                .dispatch_command(&plugin_id, command, pending.0.take(), timeout)
                .await
                .map_err(|_| connection_lost())?;
            match reply.response.result {
                PluginResponseResult::Ok { value } => Ok(value),
                PluginResponseResult::Error { error } => Err(driver_error(error)),
            }
        };

        // GPUI's background executor has no Tokio context. Once submitted, the
        // runtime must drain the frame even if the workbench drops its waiter:
        // interrupting a partial exchange kills the shared plugin process.
        let exchange = async {
            let guard = if is_cancel {
                host.clone().try_lock_owned().ok()
            } else {
                Some(host.clone().lock_owned().await)
            };
            if let Some(guard) = guard {
                return self
                    .runtime
                    .spawn(dispatch(guard))
                    .await
                    .map_err(|_| connection_lost())?;
            }
            // The host has a single writer and no out-of-band CancelRequest API.
            // Queue the ID-scoped driver command without blocking the foreground.
            self.runtime.spawn(async move {
                if dispatch(host.lock_owned().await)
                    .await
                    .and_then(check_response)
                    .is_err()
                {
                    tracing::warn!("Database driver cancellation failed");
                }
            });
            Ok(Value::Null)
        };
        if let Some(query) = query {
            tokio::select! {
                biased;
                _ = query.cancel.cancelled() => Err(DbError::new(DbErrorCode::Cancelled, "Query cancelled")),
                result = exchange => result,
            }
        } else {
            exchange.await
        }
    }

    async fn cancel_request(&self, request_id: &str) -> Result<(), DbError> {
        if let Some(query) = self.active.lock().unwrap().upgrade()
            && query.id == request_id
        {
            query.cancel.cancel();
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Connected {
    session_id: String,
    capabilities: DbCapabilities,
    #[serde(default)]
    overview: Vec<DbKeyValueMetric>,
}

// A driver can return a structured error as its command value to preserve
// coordinates that the native PluginError envelope cannot represent.
fn check_response(mut value: Value) -> Result<Value, DbError> {
    if let Some(error) = value.get_mut("error") {
        return Err(serde_json::from_value(error.take()).unwrap_or_else(|_| invalid_response()));
    }
    if value.get("code").is_some() && value.get("message").is_some() {
        return Err(serde_json::from_value(value).unwrap_or_else(|_| invalid_response()));
    }
    Ok(value)
}

pub struct PluginDatabaseBackend {
    transport: Arc<dyn PluginDbTransport>,
    prefix: String,
    session_id: String,
    capabilities: DbCapabilities,
    active: Mutex<Weak<String>>,
}

/// Wraps a `DatabaseBackend` with a host cleanup hook (for example, releasing an
/// ephemeral SSH tunnel lease) that runs once on `close()` or drop.
pub struct GuardedDatabaseBackend {
    inner: Arc<dyn DatabaseBackend>,
    on_close: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl GuardedDatabaseBackend {
    pub fn new(inner: Arc<dyn DatabaseBackend>, on_close: impl FnOnce() + Send + 'static) -> Self {
        Self {
            inner,
            on_close: Mutex::new(Some(Box::new(on_close))),
        }
    }

    fn release_guard(&self) {
        if let Some(cleanup) = self.on_close.lock().unwrap().take() {
            cleanup();
        }
    }
}

impl Drop for GuardedDatabaseBackend {
    fn drop(&mut self) {
        self.release_guard();
    }
}

#[async_trait]
impl DatabaseBackend for GuardedDatabaseBackend {
    fn session_id(&self) -> &str {
        self.inner.session_id()
    }

    fn capabilities(&self) -> &DbCapabilities {
        self.inner.capabilities()
    }

    async fn introspect_schema(
        &self,
        parent: Option<DbObjectPath>,
    ) -> Result<Vec<DbObjectEntry>, DbError> {
        self.inner.introspect_schema(parent).await
    }

    async fn table_structure(&self, target: &DbObjectPath) -> Result<DbTableStructure, DbError> {
        self.inner.table_structure(target).await
    }

    async fn browse_table(&self, request: DbTableBrowseRequest) -> Result<DbResultSet, DbError> {
        self.inner.browse_table(request).await
    }

    async fn read_deferred_cell(
        &self,
        target: &DbObjectPath,
        identity: &DbRowIdentity,
        column: &str,
        token: Option<&str>,
    ) -> Result<DbValue, DbError> {
        self.inner
            .read_deferred_cell(target, identity, column, token)
            .await
    }

    async fn execute_query(&self, request: DbQueryRequest) -> Result<DbQueryOutcome, DbError> {
        self.inner.execute_query(request).await
    }

    async fn cancel_active_query(&self) -> Result<(), DbError> {
        self.inner.cancel_active_query().await
    }

    async fn apply_mutations(&self, batch: DbMutationBatch) -> Result<DbMutationResult, DbError> {
        self.inner.apply_mutations(batch).await
    }

    async fn explain(&self, sql: &str) -> Result<Vec<DbExplainRow>, DbError> {
        self.inner.explain(sql).await
    }

    async fn run_maintenance_action(
        &self,
        action_id: &str,
        params: Value,
    ) -> Result<DbActionResult, DbError> {
        self.inner.run_maintenance_action(action_id, params).await
    }

    async fn overview_metrics(&self) -> Result<Vec<DbKeyValueMetric>, DbError> {
        self.inner.overview_metrics().await
    }

    async fn close(&self) -> Result<(), DbError> {
        let result = self.inner.close().await;
        self.release_guard();
        result
    }
}

impl PluginDatabaseBackend {
    pub async fn connect(
        transport: Arc<dyn PluginDbTransport>,
        mut params: PluginDbConnectParams,
    ) -> Result<(Self, Vec<DbKeyValueMetric>), DbError> {
        let prefix = params.command_prefix.take().unwrap_or_else(|| "db".into());
        let response = transport
            .dispatch_command(
                &format!("{prefix}.connect"),
                params.args.0.take(),
                DRIVER_TIMEOUT,
            )
            .await
            .and_then(check_response)
            .map_err(|mut error| {
                // Drivers may echo a DSN or the entire credential object on failure.
                error.message.zeroize();
                error.message = "Database connection failed".into();
                error
            })?;
        let response = SensitiveJson(response);
        let connected = Connected::deserialize(&response.0).map_err(|_| invalid_response())?;
        if connected.session_id.is_empty() {
            return Err(invalid_response());
        }
        Ok((
            Self {
                transport,
                prefix,
                session_id: connected.session_id,
                capabilities: connected.capabilities,
                active: Mutex::default(),
            },
            connected.overview,
        ))
    }

    async fn dispatch(&self, suffix: &str, mut args: Value) -> Result<Value, DbError> {
        args["sessionId"] = Value::String(self.session_id.clone());
        let timeout = match suffix {
            "query.cancel" | "disconnect" => NATIVE_PLUGIN_LIFECYCLE_TIMEOUT,
            _ => DRIVER_TIMEOUT,
        };
        self.transport
            .dispatch_command(&format!("{}.{suffix}", self.prefix), args, timeout)
            .await
            .and_then(check_response)
    }

    async fn call<T: DeserializeOwned>(&self, suffix: &str, args: Value) -> Result<T, DbError> {
        serde_json::from_value(self.dispatch(suffix, args).await?).map_err(|_| invalid_response())
    }
}

#[async_trait]
impl DatabaseBackend for PluginDatabaseBackend {
    fn session_id(&self) -> &str {
        &self.session_id
    }

    fn capabilities(&self) -> &DbCapabilities {
        &self.capabilities
    }

    async fn introspect_schema(
        &self,
        parent: Option<DbObjectPath>,
    ) -> Result<Vec<DbObjectEntry>, DbError> {
        self.call("schema.list", json!({"parent": parent})).await
    }

    async fn table_structure(&self, target: &DbObjectPath) -> Result<DbTableStructure, DbError> {
        self.call("table.structure", json!({"table": target})).await
    }

    async fn browse_table(&self, request: DbTableBrowseRequest) -> Result<DbResultSet, DbError> {
        self.call("table.browse", json!(request)).await
    }

    async fn read_deferred_cell(
        &self,
        target: &DbObjectPath,
        identity: &DbRowIdentity,
        column: &str,
        token: Option<&str>,
    ) -> Result<DbValue, DbError> {
        self.call(
            "cell.read",
            json!({"table": target, "identity": identity, "column": column, "token": token}),
        )
        .await
    }

    async fn execute_query(&self, request: DbQueryRequest) -> Result<DbQueryOutcome, DbError> {
        // Only the executing future owns the ID, including on early drop or timeout.
        let id = Arc::new(uuid::Uuid::new_v4().to_string());
        {
            let mut active = self.active.lock().unwrap();
            if active.upgrade().is_some() {
                return Err(DbError::new(DbErrorCode::Conflict, "Query already active"));
            }
            *active = Arc::downgrade(&id);
        }
        let mut args = json!(request);
        args["requestId"] = json!(id.as_str());
        self.call("query.execute", args).await
    }

    async fn cancel_active_query(&self) -> Result<(), DbError> {
        let Some(id) = self.active.lock().unwrap().upgrade() else {
            return Ok(());
        };
        self.transport.cancel_request(&id).await?;
        self.dispatch("query.cancel", json!({"requestId": id.as_str()}))
            .await?;
        Ok(())
    }

    async fn apply_mutations(&self, batch: DbMutationBatch) -> Result<DbMutationResult, DbError> {
        self.call("rows.mutate", json!(batch)).await
    }

    async fn explain(&self, sql: &str) -> Result<Vec<DbExplainRow>, DbError> {
        self.call("explain", json!({"sql": sql})).await
    }

    async fn run_maintenance_action(
        &self,
        action_id: &str,
        params: Value,
    ) -> Result<DbActionResult, DbError> {
        let mut args = json!({"actionId": action_id});
        args["params"] = params;
        self.call("action.run", args).await
    }

    async fn overview_metrics(&self) -> Result<Vec<DbKeyValueMetric>, DbError> {
        self.call("overview", json!({})).await
    }

    async fn close(&self) -> Result<(), DbError> {
        self.dispatch("disconnect", json!({})).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_db_core::{DbRowDelete, DbSortDirection};
    use std::collections::VecDeque;
    use tokio::sync::Notify;

    #[derive(Default)]
    struct Driver {
        replies: Mutex<VecDeque<(&'static str, Value, Value)>>,
        query_id: Mutex<Option<String>>,
        cancelled: Notify,
    }

    impl Driver {
        fn expect(&self, command: &'static str, args: Value, reply: Value) {
            self.replies
                .lock()
                .unwrap()
                .push_back((command, args, reply));
        }
    }

    #[async_trait]
    impl PluginDbTransport for Driver {
        async fn dispatch_command(
            &self,
            command: &str,
            args: Value,
            _timeout: Duration,
        ) -> Result<Value, DbError> {
            let mut args = SensitiveJson(args);
            let (expected, params, reply) = self.replies.lock().unwrap().pop_front().unwrap();
            assert_eq!(command, expected);
            if command.ends_with(".connect") {
                assert!(args.0["fields"]["password"] == "synthetic-password");
                zeroize_json_value(&mut args.0["fields"]);
                args.0.as_object_mut().unwrap().remove("fields");
            }
            if command.ends_with(".query.execute") {
                let id = args.0.as_object_mut().unwrap().remove("requestId").unwrap();
                let previous = self
                    .query_id
                    .lock()
                    .unwrap()
                    .replace(id.as_str().unwrap().into());
                assert_ne!(previous.as_deref(), id.as_str());
            }
            if command.ends_with(".query.cancel") {
                let id = args.0.as_object_mut().unwrap().remove("requestId").unwrap();
                assert_eq!(id.as_str(), self.query_id.lock().unwrap().as_deref());
            }
            assert_eq!(args.0, params);
            if command.ends_with(".query.execute") && reply.is_null() {
                self.cancelled.notified().await;
                return Err(DbError::new(DbErrorCode::Cancelled, "cancelled"));
            }
            Ok(reply)
        }

        async fn cancel_request(&self, request_id: &str) -> Result<(), DbError> {
            assert_eq!(self.query_id.lock().unwrap().as_deref(), Some(request_id));
            self.cancelled.notify_one();
            Ok(())
        }
    }

    fn params(prefix: Option<&str>) -> PluginDbConnectParams {
        PluginDbConnectParams::new(
            json!({"connectionTypeId":"pg", "fields":{"password":"synthetic-password"}}),
            prefix.map(str::to_owned),
        )
    }

    fn query(sql: &str) -> DbQueryRequest {
        DbQueryRequest {
            sql: sql.into(),
            cursor_offset: Some(2),
            max_inline_cell_bytes: 4096,
        }
    }

    #[tokio::test]
    async fn session_routes_deferred_reads_edits_and_cancellation_to_the_right_request() {
        let driver = Arc::new(Driver::default());
        driver.expect(
            "db.connect",
            json!({"connectionTypeId":"pg"}),
            json!({
                "sessionId":"s1", "capabilities":{"engineId":"postgres", "cancelQuery":true},
                "overview":[{"key":"version", "label":"Version", "value":"16.4"}]
            }),
        );
        let (db, overview) = PluginDatabaseBackend::connect(driver.clone(), params(None))
            .await
            .unwrap();
        assert_eq!(db.session_id(), "s1");
        assert_eq!(db.capabilities().engine_id, "postgres");
        assert!(db.capabilities().cancel_query);
        assert_eq!(overview[0].value, "16.4");

        let table = json!({"schema":"public", "name":"orders"});
        let identity = json!({
            "table":table, "keys":[["id",{"kind":"integer","value":7}]], "schemaVersion":"v3"
        });
        driver.expect(
            "db.schema.list",
            json!({"sessionId":"s1","parent":null}),
            json!([{"kind":"table","path":table}]),
        );
        let objects = db.introspect_schema(None).await.unwrap();
        let path = &objects[0].path;
        assert_eq!(path.name, "orders");
        driver.expect(
            "db.table.browse",
            json!({
                "sessionId":"s1","table":table,"whereClause":"id = 7","limit":20,"offset":0,
                "sortColumn":"id","sortDirection":"desc","maxInlineCellBytes":4
            }),
            json!({
                "columns":["notes"], "columnTypes":["TEXT"], "identities":[identity],
                "rows":[[{"kind":"deferred","value":{"bytes":7,"blob":false,"token":"cell-7"}}]],
                "durationMs":0.5, "truncated":false
            }),
        );
        let page = db
            .browse_table(DbTableBrowseRequest {
                table: path.clone(),
                where_clause: Some("id = 7".into()),
                sort_column: Some("id".into()),
                sort_direction: DbSortDirection::Desc,
                limit: 20,
                offset: 0,
                max_inline_cell_bytes: 4,
            })
            .await
            .unwrap();
        let DbValue::Deferred { token, .. } = &page.rows[0][0] else {
            panic!("expected a deferred cell");
        };
        let row = page.identities[0].as_deref().unwrap();
        driver.expect(
            "db.cell.read",
            json!({"sessionId":"s1","table":table,"identity":identity,"column":"notes","token":"cell-7"}),
            json!({"kind":"text","value":"shipped"}),
        );
        assert_eq!(
            db.read_deferred_cell(path, row, &page.columns[0], token.as_deref())
                .await
                .unwrap(),
            DbValue::Text("shipped".into())
        );

        driver.expect(
            "db.query.execute",
            json!({"sessionId":"s1","sql":"SELECT 1","cursorOffset":2,"maxInlineCellBytes":4096}),
            json!({
                "results":[], "changed":false, "rowsAffected":0, "statementsExecuted":1,
                "durationMs":2.5, "message":"done"
            }),
        );
        assert_eq!(
            db.execute_query(query("SELECT 1"))
                .await
                .unwrap()
                .statements_executed,
            1
        );
        driver.expect(
            "db.rows.mutate",
            json!({"sessionId":"s1","updates":[],"inserts":[],"deletes":[{"identity":identity}],"dryRun":true}),
            json!({"rowsAffected":0,"previewSql":"DELETE FROM orders WHERE id = 7"}),
        );
        let preview = db
            .apply_mutations(DbMutationBatch {
                deletes: vec![DbRowDelete {
                    identity: row.clone(),
                }],
                dry_run: true,
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(
            preview.preview_sql.as_deref(),
            Some("DELETE FROM orders WHERE id = 7")
        );

        driver.expect(
            "db.query.execute",
            json!({"sessionId":"s1","sql":"SELECT slow()","cursorOffset":2,"maxInlineCellBytes":4096}),
            Value::Null,
        );
        driver.expect("db.query.cancel", json!({"sessionId":"s1"}), Value::Null);
        let mut running = db.execute_query(query("SELECT slow()"));
        assert!(futures_util::poll!(&mut running).is_pending());
        db.cancel_active_query().await.unwrap();
        assert_eq!(running.await.unwrap_err().code, DbErrorCode::Cancelled);
        db.cancel_active_query().await.unwrap();
        driver.expect("db.disconnect", json!({"sessionId":"s1"}), Value::Null);
        db.close().await.unwrap();
        assert!(driver.replies.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn driver_errors_preserve_codes_and_locations_but_not_echoed_credentials() {
        let driver = Arc::new(Driver::default());
        driver.expect(
            "pg.connect",
            json!({"connectionTypeId":"pg"}),
            json!({"error":{"code":"AUTH_FAILED","message":"rejected synthetic-password"}}),
        );
        let Err(error) = PluginDatabaseBackend::connect(driver.clone(), params(Some("pg"))).await
        else {
            panic!("expected authentication failure");
        };
        assert_eq!(error.code, DbErrorCode::AuthFailed);
        assert!(!error.message.contains("synthetic-password"));

        driver.expect(
            "pg.connect",
            json!({"connectionTypeId":"pg"}),
            json!({"sessionId":"s2","capabilities":{"engineId":"pg"}}),
        );
        let (db, _) = PluginDatabaseBackend::connect(driver.clone(), params(Some("pg")))
            .await
            .unwrap();
        driver.expect(
            "pg.query.execute",
            json!({"sessionId":"s2","sql":"bad","cursorOffset":2,"maxInlineCellBytes":4096}),
            json!({"error":{"code":"SYNTAX_ERROR","message":"unexpected token","line":2,"column":11}}),
        );
        let error = db.execute_query(query("bad")).await.unwrap_err();
        assert_eq!(error.code, DbErrorCode::SyntaxError);
        assert_eq!((error.line, error.column), (Some(2), Some(11)));
        driver.expect(
            "pg.rows.mutate",
            json!({"sessionId":"s2","updates":[],"inserts":[],"deletes":[],"dryRun":false}),
            json!({"code":"CONFLICT","message":"row changed"}),
        );
        let error = db
            .apply_mutations(DbMutationBatch::default())
            .await
            .unwrap_err();
        assert_eq!(error.code, DbErrorCode::Conflict);
        assert_eq!(error.message, "row changed");
    }
}
