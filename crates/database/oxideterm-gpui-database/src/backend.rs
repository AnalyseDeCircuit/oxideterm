// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Keep driver paths, keys, versions and cell tokens independent of display strings.

use anyhow::{Context as _, Result, ensure};
use oxideterm_db_core::*;
use oxideterm_sqlite as sql;
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::Arc,
};

pub(crate) type Driver = Arc<dyn DatabaseBackend>;

pub(crate) enum Connection {
    Sqlite(sql::DatabaseWorker),
    Backend(Box<BackendSession>),
}

pub(crate) struct BackendSession {
    pub driver: Driver,
    pub executor: gpui::BackgroundExecutor,
    pub paths: HashMap<String, DbObjectPath>,
    pub metrics: Vec<DbKeyValueMetric>,
    pub folders: Vec<DbObjectEntry>,
    pub expanded: std::collections::HashSet<DbObjectPath>,
}

impl Drop for BackendSession {
    fn drop(&mut self) {
        // Tab replacement and workbench teardown must release the connection too.
        let driver = self.driver.clone();
        self.executor
            .spawn(async move {
                if let Err(error) = driver.close().await {
                    tracing::warn!(code = ?error.code, "Database session close failed");
                }
            })
            .detach();
    }
}

pub(crate) fn qualified(path: &DbObjectPath) -> String {
    // Quote embedded separators; a catalog without a schema needs an empty slot.
    let part = |s: &str| {
        if s.is_empty() || s.contains(['.', '"']) {
            sql::quote_sqlite_ident(s)
        } else {
            s.to_owned()
        }
    };
    let mut parts = Vec::new();
    if let Some(c) = &path.catalog {
        parts.push(part(c));
        if path.schema.is_none() {
            parts.push(String::new());
        }
    }
    if let Some(s) = &path.schema {
        parts.push(part(s));
    }
    parts.push(part(&path.name));
    parts.join(".")
}

impl BackendSession {
    pub fn populate(
        &mut self,
        schema: &mut sql::SqliteSchemaOverview,
        entries: Vec<DbObjectEntry>,
    ) {
        use DbObjectKind::*;
        for entry in entries {
            let (kind, group) = match entry.kind {
                Catalog | Schema | Function | Procedure | Sequence => {
                    self.folders.push(entry);
                    continue;
                }
                Table => (sql::SqliteObjectKind::Table, &mut schema.tables),
                View | MaterializedView => (sql::SqliteObjectKind::View, &mut schema.views),
                Index => (sql::SqliteObjectKind::Index, &mut schema.indexes),
                Trigger => (sql::SqliteObjectKind::Trigger, &mut schema.triggers),
            };
            let name = qualified(&entry.path);
            let table_name = entry.parent_table.map(|name| {
                qualified(&DbObjectPath {
                    name,
                    ..entry.path.clone()
                })
            });
            if matches!(entry.kind, Table | View | MaterializedView)
                && self.paths.insert(name.clone(), entry.path).is_some()
            {
                continue;
            }
            group.push(sql::SqliteObjectEntry {
                kind,
                name,
                table_name,
                ddl: entry.ddl,
                row_count: entry.row_count_estimate,
                columns: Vec::new(),
            });
        }
    }
}

pub(crate) fn structure(info: DbTableStructure) -> Arc<sql::SqliteTableStructure> {
    Arc::new(sql::SqliteTableStructure {
        name: qualified(&info.table),
        is_view: info.is_view,
        rowid_alias: None,
        key_columns: info.key_columns,
        // Only the SQLite worker consumes this integer. Driver versions stay on identities.
        schema_version: 0,
        columns: info
            .columns
            .into_iter()
            .map(|c| sql::SqliteColumnInfo {
                cid: c.cid,
                name: c.name,
                data_type: c.data_type,
                not_null: c.not_null,
                default_value: c.default_value,
                primary_key: c.primary_key,
                generated: c.generated,
                foreign_key: c.foreign_key,
            })
            .collect(),
        indexes: info
            .indexes
            .into_iter()
            .map(|i| sql::SqliteIndexInfo {
                name: i.name,
                unique: i.unique,
                origin: i.origin,
                columns: i.columns,
                partial: i.partial,
                ddl: i.ddl,
            })
            .collect(),
        foreign_keys: info
            .foreign_keys
            .into_iter()
            .map(|f| sql::SqliteForeignKeyInfo {
                id: f.id,
                from_column: f.from_column,
                to_table: qualified(&f.to_table),
                to_column: f.to_column,
                on_update: f.on_update,
                on_delete: f.on_delete,
            })
            .collect(),
        ddl: info.ddl,
    })
}

pub(crate) async fn browse(
    driver: Driver,
    target: DbObjectPath,
    req: sql::SqliteTableBrowseRequest,
) -> Result<(
    sql::SqliteResultSet,
    Arc<sql::SqliteTableStructure>,
    Option<Arc<BackendPage>>,
)> {
    let result = driver
        .browse_table(DbTableBrowseRequest {
            table: target.clone(),
            where_clause: req.where_clause,
            sort_column: req.sort_column,
            sort_direction: match req.sort_direction {
                sql::SqliteSortDirection::Asc => DbSortDirection::Asc,
                sql::SqliteSortDirection::Desc => DbSortDirection::Desc,
            },
            limit: req.limit,
            offset: req.offset,
            max_inline_cell_bytes: DEFAULT_MAX_INLINE_CELL_BYTES,
        })
        .await?;
    let info = driver.table_structure(&target).await?;
    ensure!(info.table == target, "sqlite.work.conflict");
    let (page, meta) = page(result, Some(&target))?;
    Ok((page, structure(info), Some(meta)))
}

#[derive(Clone)]
enum Kind {
    Bool,
    Decimal,
    Json,
    Temporal(Option<String>),
    Deferred(Option<String>),
}

fn display(v: &DbValue) -> sql::SqliteValue {
    use sql::SqliteValue as V;
    match v {
        DbValue::Null => V::Null,
        DbValue::Integer(n) => V::Integer(*n),
        DbValue::Real(n) => V::Real(*n),
        DbValue::Blob(b) => V::Blob(b.clone()),
        DbValue::Deferred { bytes, blob, .. } => V::Deferred {
            bytes: usize::try_from(*bytes).unwrap_or(usize::MAX),
            blob: *blob,
        },
        _ => V::Text(v.display_raw()),
    }
}

fn typed(v: &sql::SqliteValue, kind: Option<&Kind>, decl: &str) -> Result<DbValue> {
    let sql::SqliteValue::Text(text) = v else {
        return Ok(v.clone().into());
    };
    Ok(match kind {
        Some(Kind::Bool) => DbValue::Bool(text.trim().to_ascii_lowercase().parse()?),
        Some(Kind::Decimal) => DbValue::Decimal(text.clone()),
        Some(Kind::Json) => DbValue::Json(text.clone()),
        Some(Kind::Temporal(subtype)) => DbValue::Temporal {
            text: text.clone(),
            subtype: subtype.clone(),
        },
        _ => match decl
            .split(['(', ' '])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "boolean" | "bool" => DbValue::Bool(text.trim().to_ascii_lowercase().parse()?),
            "numeric" | "decimal" | "uuid" | "bigint" => DbValue::Decimal(text.clone()),
            "json" | "jsonb" => DbValue::Json(text.clone()),
            ty @ ("date" | "time" | "timestamp" | "timestamptz" | "interval") => {
                DbValue::Temporal {
                    text: text.clone(),
                    subtype: Some(ty.into()),
                }
            }
            _ => DbValue::Text(text.clone()),
        },
    })
}

pub(crate) async fn er_graph(
    driver: Driver,
    paths: Vec<DbObjectPath>,
) -> Result<crate::session::ErScene> {
    let mut graph = sql::ErGraph::default();
    for path in paths {
        let info = driver.table_structure(&path).await?;
        let name = qualified(&path);
        for fk in info.foreign_keys {
            graph.edges.push(sql::ErEdge {
                from_table: name.clone(),
                from_column: fk.from_column,
                to_table: qualified(&fk.to_table),
                to_column: fk.to_column,
                on_delete: fk.on_delete,
            });
        }
        graph.nodes.push(sql::ErTableNode {
            name,
            x: 0.,
            y: 0.,
            width: 230.,
            height: 36. + 22. * info.columns.len().max(1) as f32,
            columns: info
                .columns
                .into_iter()
                .map(|c| sql::ErColumnNode {
                    name: c.name,
                    data_type: c.data_type,
                    primary_key: c.primary_key > 0,
                    foreign_key: c.foreign_key.is_some(),
                    not_null: c.not_null,
                })
                .collect(),
        });
    }
    sql::auto_layout_er_graph(&mut graph);
    Ok(crate::session::ErScene::new(graph))
}

type Key = Arc<[u8]>;

// The existing file codecs are exposed through SqliteDatabase. Stage a bounded
// file in memory, then send one atomic batch, never SQL or a local file path.
pub(crate) fn import_batch(
    path: &std::path::Path,
    preview: &sql::ImportPreview,
    mut options: sql::ImportOptions,
    table: DbObjectPath,
) -> Result<DbMutationBatch> {
    ensure!(
        preview.total_rows <= crate::session::MAX_PAGE_SIZE,
        "sqlite.work.limit"
    );
    let mut db = sql::SqliteDatabase::open_in_memory()?;
    options.table = "staging".into();
    options.create_table = true;
    db.import_previewed_file(path, preview, &options, |_| {})?;
    let page = db.browse_table(&sql::SqliteTableBrowseRequest {
        table: options.table,
        where_clause: None,
        sort_column: None,
        sort_direction: sql::SqliteSortDirection::Asc,
        limit: preview.total_rows,
        offset: 0,
    })?;
    ensure!(page.rows.len() == preview.total_rows, "sqlite.work.limit");
    let mut batch = DbMutationBatch::default();
    for (index, row) in page.rows.iter().enumerate() {
        let mut values = Vec::with_capacity(row.len());
        for (col, cell) in row.iter().enumerate() {
            let value = if matches!(cell, sql::SqliteValue::Deferred { .. }) {
                let key = page.identities[index]
                    .as_ref()
                    .context("sqlite.work.limit")?;
                db.read_cell(key, col)?
            } else {
                cell.clone()
            };
            values.push((page.columns[col].clone(), value.into()));
        }
        batch.inserts.push(DbRowInsert {
            table: table.clone(),
            values,
        });
    }
    Ok(batch)
}

#[derive(Default)]
pub(crate) struct BackendPage {
    ids: Vec<Option<Arc<DbRowIdentity>>>,
    keys: Vec<Option<Key>>,
    kinds: HashMap<(usize, usize), Kind>,
}

pub(crate) fn page(
    set: DbResultSet,
    table: Option<&DbObjectPath>,
) -> Result<(sql::SqliteResultSet, Arc<BackendPage>)> {
    let mut meta = BackendPage {
        ids: set.identities,
        ..Default::default()
    };
    if let Some(table) = table {
        for id in &meta.ids {
            // Match edits across pagination and sorting, without replacing the original version.
            let key = id
                .as_ref()
                .filter(|i| !i.keys.is_empty() && &i.table == table)
                .map(|i| serde_json::to_vec(&i.keys).map(Key::from))
                .transpose()?;
            meta.keys.push(key);
        }
    }
    let mut rows = Vec::with_capacity(set.rows.len());
    for (r, row) in set.rows.into_iter().enumerate() {
        ensure!(row.len() == set.columns.len(), "sqlite.work.conflict");
        rows.push(
            row.iter()
                .enumerate()
                .map(|(c, value)| {
                    let kind = match value {
                        DbValue::Bool(_) => Some(Kind::Bool),
                        DbValue::Decimal(_) => Some(Kind::Decimal),
                        DbValue::Json(_) => Some(Kind::Json),
                        DbValue::Temporal { subtype, .. } => Some(Kind::Temporal(subtype.clone())),
                        DbValue::Deferred { token, .. } => Some(Kind::Deferred(token.clone())),
                        _ => None,
                    };
                    if let Some(kind) = kind {
                        meta.kinds.insert((r, c), kind);
                    }
                    display(value)
                })
                .collect(),
        );
    }
    Ok((
        sql::SqliteResultSet {
            columns: set.columns,
            column_types: set.column_types,
            rows,
            identities: vec![],
            total_rows: set.total_rows,
            duration_ms: set.duration_ms,
            truncated: set.truncated,
            rerun_sql: None,
        },
        Arc::new(meta),
    ))
}

impl BackendPage {
    fn key(&self, row: usize) -> Option<&Key> {
        self.keys.get(row)?.as_ref()
    }

    pub fn identified(&self, row: usize) -> bool {
        self.key(row).is_some()
    }

    pub async fn read(
        &self,
        driver: &Driver,
        row: usize,
        col: usize,
        name: &str,
    ) -> Result<sql::SqliteValue> {
        let id = self
            .ids
            .get(row)
            .and_then(Option::as_deref)
            .context("sqlite.work.limit")?;
        let Some(Kind::Deferred(token)) = self.kinds.get(&(row, col)) else {
            anyhow::bail!("sqlite.work.conflict");
        };
        let value = driver
            .read_deferred_cell(&id.table, id, name, token.as_deref())
            .await?;
        ensure!(
            !matches!(value, DbValue::Deferred { .. }),
            "sqlite.work.limit"
        );
        Ok(match value {
            DbValue::Text(text) | DbValue::Json(text) | DbValue::Temporal { text, .. } => {
                sql::SqliteValue::Text(text)
            }
            DbValue::Blob(bytes) => sql::SqliteValue::Blob(bytes),
            other => display(&other),
        })
    }
}

#[derive(Clone)]
struct RowEdit {
    identity: Arc<DbRowIdentity>,
    deleted: bool,
    values: BTreeMap<String, (Arc<sql::SqliteValue>, DbValue)>,
}

#[derive(Clone, Default)]
pub(crate) struct Changes {
    rows: BTreeMap<Key, Arc<RowEdit>>,
    inserts: Vec<Arc<DbRowInsert>>,
}

impl Changes {
    pub fn deleted(&self, page: &BackendPage, row: usize) -> bool {
        page.key(row)
            .and_then(|k| self.rows.get(k))
            .is_some_and(|r| r.deleted)
    }

    pub fn value(
        &self,
        page: &BackendPage,
        row: usize,
        name: &str,
    ) -> Option<&Arc<sql::SqliteValue>> {
        Some(&self.rows.get(page.key(row)?)?.values.get(name)?.0)
    }

    pub fn batch(&self, dry_run: bool) -> DbMutationBatch {
        let mut batch = DbMutationBatch {
            dry_run,
            ..Default::default()
        };
        for row in self.rows.values() {
            let identity = (*row.identity).clone();
            if row.deleted {
                batch.deletes.push(DbRowDelete { identity });
            } else {
                let changes = row
                    .values
                    .iter()
                    .map(|(name, (_, v))| (name.clone(), v.clone()))
                    .collect();
                batch.updates.push(DbRowUpdate { identity, changes });
            }
        }
        batch
            .inserts
            .extend(self.inserts.iter().map(|i| (**i).clone()));
        batch
    }
}

#[derive(Default)]
pub(crate) struct BackendEdits {
    pub current: Arc<Changes>,
    undo: VecDeque<Arc<Changes>>,
    redo: Vec<Arc<Changes>>,
    pub preview: Option<Arc<str>>,
}

impl BackendEdits {
    pub fn count(&self) -> usize {
        self.current.inserts.len()
            + self
                .current
                .rows
                .values()
                .map(|r| if r.deleted { 1 } else { r.values.len() })
                .sum::<usize>()
    }

    pub fn is_empty(&self) -> bool {
        self.current.rows.is_empty() && self.current.inserts.is_empty()
    }

    fn checkpoint(&mut self) -> &mut Changes {
        self.preview = None;
        if self.undo.len() == 100 {
            self.undo.pop_front();
        }
        self.undo.push_back(self.current.clone());
        self.redo.clear();
        Arc::make_mut(&mut self.current)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn step(&mut self, redo: bool) {
        self.preview = None;
        if redo {
            if let Some(next) = self.redo.pop() {
                self.undo
                    .push_back(std::mem::replace(&mut self.current, next));
            }
        } else if let Some(prev) = self.undo.pop_back() {
            self.redo.push(std::mem::replace(&mut self.current, prev));
        }
    }

    pub fn change(
        &mut self,
        page: &BackendPage,
        row: usize,
        update: Option<(usize, String, Arc<sql::SqliteValue>, &str)>,
    ) -> Result<()> {
        let key = page.key(row).context("sqlite.work.conflict")?;
        let identity = page.ids[row].clone().context("sqlite.work.conflict")?;
        let value = if let Some((col, name, value, decl)) = update {
            let typed = typed(&value, page.kinds.get(&(row, col)), decl)?;
            Some((name, (value, typed)))
        } else {
            None
        };
        let rows = &mut self.checkpoint().rows;
        let edit = Arc::make_mut(rows.entry(key.clone()).or_insert_with(|| {
            Arc::new(RowEdit {
                identity,
                deleted: false,
                values: Default::default(),
            })
        }));
        if let Some((name, value)) = value {
            edit.values.insert(name, value);
        } else if edit.deleted && edit.values.is_empty() {
            rows.remove(key);
        } else {
            edit.deleted = !edit.deleted;
        }
        Ok(())
    }

    pub fn insert(
        &mut self,
        table: DbObjectPath,
        info: &sql::SqliteTableStructure,
        names: Vec<String>,
        values: Vec<sql::SqliteValue>,
    ) -> Result<()> {
        let values = names
            .into_iter()
            .zip(values)
            .map(|(name, v)| {
                let c = info
                    .columns
                    .iter()
                    .find(|c| c.name == name)
                    .context("sqlite.work.conflict")?;
                Ok((name, typed(&v, None, &c.data_type)?))
            })
            .collect::<Result<_>>()?;
        self.checkpoint()
            .inserts
            .push(Arc::new(DbRowInsert { table, values }));
        Ok(())
    }
}
