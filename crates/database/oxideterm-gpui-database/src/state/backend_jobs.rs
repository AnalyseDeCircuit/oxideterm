// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_db_core::{
    DEFAULT_MAX_INLINE_CELL_BYTES, DbErrorCode, DbObjectPath, DbQueryRequest, DbResultSet,
};
use oxideterm_sqlite as sql;

type Page = (
    sql::SqliteResultSet,
    Arc<SqliteTableStructure>,
    Option<Arc<backend::BackendPage>>,
);
type Results = (
    Vec<Arc<sql::SqliteResultSet>>,
    Vec<Arc<backend::BackendPage>>,
);

enum QueryReply {
    Explain(Vec<sql::SqliteExplainRow>),
    Executed(oxideterm_db_core::DbQueryOutcome, Results),
}

fn results(sets: Vec<DbResultSet>) -> Result<Results> {
    let mut results = Vec::with_capacity(sets.len());
    let mut pages = Vec::with_capacity(sets.len());
    for set in sets {
        let (page, meta) = backend::page(set, None)?;
        results.push(Arc::new(page));
        pages.push(meta);
    }
    Ok((results, pages))
}

impl SqliteWorkbenchEntity {
    pub(super) fn refresh_backend(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(b) = self.sessions.get(&id).and_then(SqliteTabSession::backend) else {
            return;
        };
        let driver = b.driver.clone();
        let expanded = b.expanded.clone();
        self.submit_backend(
            id,
            async move {
                let mut entries = driver.introspect_schema(None).await?;
                let mut loaded = std::collections::HashSet::new();
                let mut index = 0;
                while index < entries.len() {
                    let path = &entries[index].path;
                    if entries[index].has_children
                        && expanded.contains(path)
                        && loaded.insert(path.clone())
                    {
                        let children = driver.introspect_schema(Some(path.clone())).await?;
                        entries.extend(children);
                    }
                    index += 1;
                }
                let metrics = match driver.overview_metrics().await {
                    Ok(metrics) => Ok(metrics),
                    Err(e) if e.code == DbErrorCode::Unsupported => Ok(Vec::new()),
                    Err(e) => Err(e),
                };
                Ok((entries, loaded, metrics))
            },
            |this, id, result, cx| {
                let Ok((entries, expanded, metrics)) = result else {
                    return;
                };
                this.invalidate_tables(id, cx);
                let s = this.sessions.get_mut(&id).unwrap();
                let Connection::Backend(b) = &mut s.connection else {
                    return;
                };
                b.paths.clear();
                b.folders.clear();
                b.expanded = expanded;
                s.schema = Default::default();
                b.populate(&mut s.schema, entries);
                s.schema_epoch += 1;
                s.pending_expansions.clone_from(&s.expanded_tables);
                match metrics {
                    Ok(metrics) => b.metrics = metrics,
                    Err(e) => {
                        s.status_notice = Some((jobs::failure(e.into(), &this.env.i18n), true))
                    }
                }
                match s.active_tab() {
                    Some(InnerTab {
                        id: inner,
                        kind: InnerTabKind::Table(_),
                        ..
                    }) => {
                        let inner = *inner;
                        this.reload_table_tab(id, inner, cx);
                    }
                    None => {
                        if let Some(t) = s.schema.tables.first().or_else(|| s.schema.views.first())
                        {
                            let name = t.name.clone();
                            let view = t.kind == sql::SqliteObjectKind::View;
                            this.open_table_tab(id, name, view, cx);
                        } else {
                            this.open_overview_tab(id, cx);
                        }
                    }
                    _ => {}
                }
            },
            cx,
        );
    }

    pub(crate) fn expand_backend_folder(
        &mut self,
        id: TabId,
        parent: DbObjectPath,
        cx: &mut Context<Self>,
    ) {
        let Some(b) = self.session(id).and_then(SqliteTabSession::backend) else {
            return;
        };
        if b.expanded.contains(&parent) {
            return;
        }
        let driver = b.driver.clone();
        self.submit_backend(
            id,
            async move {
                let entries = driver.introspect_schema(Some(parent.clone())).await?;
                Ok((parent, entries))
            },
            |this, id, result, _| {
                let Ok((parent, entries)) = result else {
                    return;
                };
                let s = this.sessions.get_mut(&id).unwrap();
                if let Connection::Backend(b) = &mut s.connection {
                    b.expanded.insert(parent);
                    b.populate(&mut s.schema, entries);
                    s.schema_epoch += 1;
                }
            },
            cx,
        );
    }

    pub(super) fn submit_browse(
        &mut self,
        id: TabId,
        req: SqliteTableBrowseRequest,
        done: impl FnOnce(&mut Self, TabId, Result<Page, String>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if let Some(b) = self.session(id).and_then(SqliteTabSession::backend) {
            let target = b.paths.get(&req.table).cloned();
            let driver = b.driver.clone();
            self.submit_backend(
                id,
                async move {
                    let path = target.ok_or_else(|| anyhow::anyhow!("sqlite.work.conflict"))?;
                    backend::browse(driver, path, req).await
                },
                done,
                cx,
            );
        } else {
            self.submit_result(
                id,
                move |db| {
                    let page = db.browse_table(&req)?;
                    Ok((page, db.table_structure(&req.table)?, None))
                },
                done,
                cx,
            );
        }
    }

    pub(super) fn apply_backend_edits(
        &mut self,
        id: TabId,
        inner: u64,
        dry_run: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.session(id) else { return };
        let Some(b) = s.backend() else { return };
        let Some(InnerTab {
            kind: InnerTabKind::Table(t),
            ..
        }) = s.tabs.iter().find(|t| t.id == inner)
        else {
            return;
        };
        let Some(edits) = &t.backend_edits else {
            return;
        };
        if edits.count() == 0 || t.is_view {
            return;
        }
        let snapshot = edits.current.clone();
        let driver = b.driver.clone();
        self.submit_backend(
            id,
            async move {
                let batch = snapshot.batch(dry_run);
                let caps = driver.capabilities();
                anyhow::ensure!(
                    !caps.read_only
                        && (caps.inline_edit || batch.updates.is_empty())
                        && (caps.insert_row || batch.inserts.is_empty())
                        && (caps.delete_row || batch.deletes.is_empty()),
                    "sqlite.work.readonly"
                );
                Ok(driver.apply_mutations(batch).await?)
            },
            move |this, id, result, cx| {
                let Ok(outcome) = result else { return };
                let Some(t) = this.table_mut(id, inner) else {
                    return;
                };
                let Some(edits) = &mut t.backend_edits else {
                    return;
                };
                if dry_run {
                    edits.preview = outcome.preview_sql.map(Arc::from);
                    t.show_sql_preview = edits.preview.is_some();
                    return;
                }
                **edits = Default::default();
                t.show_sql_preview = false;
                this.invalidate_tables(id, cx);
                this.reload_table_tab(id, inner, cx);
                this.sessions.get_mut(&id).unwrap().status_notice = Some((
                    this.env
                        .i18n
                        .t("sqlite.edits.committed")
                        .replace("{{count}}", &outcome.rows_affected.to_string()),
                    false,
                ));
            },
            cx,
        );
    }

    pub(super) fn execute_backend_query(
        &mut self,
        id: TabId,
        inner: u64,
        sql: String,
        cursor_offset: Option<usize>,
        explain: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.session(id) else { return };
        let Some(b) = s.backend() else { return };
        let driver = b.driver.clone();
        let expired: Vec<_> = s
            .tabs
            .iter()
            .rev()
            .filter(|t| {
                t.id != inner && matches!(&t.kind, InnerTabKind::Query(q) if !q.results.is_empty())
            })
            .skip(3)
            .map(|t| t.id)
            .collect();
        for old in expired {
            self.clear_query_result(id, old, cx);
        }
        self.clear_query_result(id, inner, cx);
        let s = self.sessions.get_mut(&id).unwrap();
        s.push_query_history(&sql);
        let Some(InnerTab {
            kind: InnerTabKind::Query(q),
            ..
        }) = s.tabs.iter_mut().find(|t| t.id == inner)
        else {
            return;
        };
        q.executed_text = Some(q.editor.read(cx).buffer().text_snapshot());
        q.show_history = false;
        self.submit_backend(
            id,
            async move {
                if explain {
                    let plan = driver
                        .explain(&sql)
                        .await?
                        .into_iter()
                        .map(|r| sql::SqliteExplainRow {
                            id: r.id,
                            parent: r.parent,
                            detail: r.detail,
                        })
                        .collect::<Vec<_>>();
                    return Ok(QueryReply::Explain(plan));
                }
                let mut out = driver
                    .execute_query(DbQueryRequest {
                        sql,
                        cursor_offset,
                        max_inline_cell_bytes: DEFAULT_MAX_INLINE_CELL_BYTES,
                    })
                    .await?;
                let pages = results(std::mem::take(&mut out.results))?;
                Ok(QueryReply::Executed(out, pages))
            },
            move |this, id, result, cx| {
                let s = this.sessions.get_mut(&id).unwrap();
                let changed = matches!(&result, Ok(QueryReply::Executed(out, _)) if out.changed);
                if let Some(InnerTab {
                    kind: InnerTabKind::Query(q),
                    ..
                }) = s.tabs.iter_mut().find(|t| t.id == inner)
                    && q.executed_text.is_some()
                {
                    match result {
                        Err(msg) => q.last_error = Some(msg),
                        Ok(QueryReply::Explain(plan)) => {
                            q.explain_rows = plan;
                            q.result_mode = QueryResultViewMode::Explain;
                        }
                        Ok(QueryReply::Executed(out, (sets, pages))) => {
                            q.message = Some(if out.message.is_empty() {
                                format!(
                                    "#{} · Δ {} · {:.2} ms",
                                    out.statements_executed, out.rows_affected, out.duration_ms
                                )
                            } else {
                                out.message
                            });
                            q.last_duration_ms = Some(out.duration_ms);
                            q.results = sets;
                            q.backend_pages = pages;
                            if let Some(last) = q.results.len().checked_sub(1) {
                                this.select_result(id, inner, last, cx);
                            }
                        }
                    }
                }
                if changed {
                    this.refresh_backend(id, cx);
                }
            },
            cx,
        );
    }

    pub fn run_maintenance_action(
        &mut self,
        id: TabId,
        action_id: String,
        params: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        if !self.maintenance_allowed(id, cx) {
            return;
        }
        let Some(b) = self.session(id).and_then(SqliteTabSession::backend) else {
            return;
        };
        let caps = b.driver.capabilities();
        let Some(action) = caps.maintenance_actions.iter().find(|a| a.id == action_id) else {
            return;
        };
        if action.requires_write && caps.read_only {
            return;
        }
        let title = action.label.clone();
        let driver = b.driver.clone();
        self.sessions.get_mut(&id).unwrap().close_popovers();
        self.submit_backend(
            id,
            async move {
                let out = driver.run_maintenance_action(&action_id, params).await?;
                Ok((out.message, out.metrics, results(out.results)?))
            },
            move |this, id, result, cx| {
                let Ok((message, metrics, (sets, pages))) = result else {
                    return;
                };
                let s = this.sessions.get_mut(&id).unwrap();
                if let Connection::Backend(b) = &mut s.connection {
                    for metric in metrics {
                        if let Some(old) = b.metrics.iter_mut().find(|m| m.key == metric.key) {
                            *old = metric;
                        } else {
                            b.metrics.push(metric);
                        }
                    }
                }
                if sets.is_empty() {
                    this.open_overview_tab(id, cx);
                } else {
                    this.create_query_tab(id, Some(String::new()), cx);
                    if let Some(tab) = this.sessions.get_mut(&id).unwrap().active_tab_mut()
                        && let InnerTabKind::Query(q) = &mut tab.kind
                    {
                        tab.title = title;
                        q.results = sets;
                        q.backend_pages = pages;
                        q.message = Some(message.clone());
                        let inner = tab.id;
                        this.select_result(id, inner, 0, cx);
                    }
                }
                this.sessions.get_mut(&id).unwrap().status_notice = Some((message, false));
            },
            cx,
        );
    }
}
