// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use gpui::Window;
use oxideterm_sqlite::{SqliteQueryOutcome, current_statement};

fn failure(error: anyhow::Error, i18n: &I18n) -> String {
    let root = error.root_cause().to_string();
    if root.starts_with("sqlite.work.") {
        i18n.t(&root)
    } else {
        format!("{error:#}")
    }
}

impl TableTabState {
    fn request(&self) -> SqliteTableBrowseRequest {
        SqliteTableBrowseRequest {
            table: self.table_name.clone(),
            where_clause: (!self.applied_where.trim().is_empty())
                .then(|| self.applied_where.clone()),
            sort_column: self.sort_column.clone(),
            sort_direction: self.sort_direction,
            limit: self.page_size,
            offset: self.page_index * self.page_size,
        }
    }
}

impl SqliteWorkbenchEntity {
    /// A session owns one connection. Only the owner of this ticket can publish the result.
    pub(super) fn submit<T: Send + 'static>(
        &mut self,
        id: TabId,
        job: impl FnOnce(&mut SqliteDatabase) -> Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, TabId, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        if session.busy.is_some() {
            return;
        }
        let ticket = Arc::new(());
        session.busy = Some(ticket.clone());
        session.stopped = false;
        session.status_notice = None;
        let task = session.worker.submit(job);
        cx.notify();
        cx.spawn(async move |owner, cx| {
            let reply = task.await;
            let _ = owner.update(cx, |this, cx| {
                let Some(session) = this.sessions.get_mut(&id) else {
                    return;
                };
                if !session
                    .busy
                    .as_ref()
                    .is_some_and(|t| Arc::ptr_eq(t, &ticket))
                {
                    return;
                }
                session.busy = None;
                let result = reply.and_then(|(result, transaction, mode)| {
                    session.transaction = transaction;
                    session.mode = mode;
                    result
                });
                match result {
                    Ok(value) => {
                        done(this, id, value, cx);
                        this.load_expanded_columns(id, cx);
                    }
                    Err(error) => {
                        let message = if session.stopped {
                            this.env.i18n.t("sqlite.work.stopped")
                        } else {
                            failure(error, &this.env.i18n)
                        };
                        session.status_notice = Some((message.clone(), true));
                        if session.pragma_popover_open {
                            session.pragma_feedback = Some((message, true));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn stop(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(session) = self.sessions.get_mut(&id)
            && session.busy.is_some()
        {
            session.stopped = true;
            session.worker.interrupt();
            cx.notify();
        }
    }

    fn maintenance_allowed(&mut self, id: TabId, cx: &mut Context<Self>) -> bool {
        let Some(session) = self.sessions.get_mut(&id) else {
            return false;
        };
        if session.busy.is_some() {
            return false;
        }
        if session.pending() || session.transaction {
            let key = if session.transaction {
                "sqlite.work.finish_tx"
            } else {
                "sqlite.work.pending"
            };
            let msg = self.env.i18n.t(key);
            session.status_notice = Some((msg.clone(), true));
            session.pragma_feedback = Some((msg, true));
            cx.notify();
            return false;
        }
        true
    }

    pub fn toggle_read_only(&mut self, id: TabId, cx: &mut Context<Self>) {
        if !self.maintenance_allowed(id, cx) {
            return;
        }
        let session = &self.sessions[&id];
        if session.remote_source_label.is_some() {
            return;
        }
        let mode = if session.mode() == SqliteOpenMode::ReadOnly {
            SqliteOpenMode::ReadWrite
        } else {
            SqliteOpenMode::ReadOnly
        };
        self.submit(
            id,
            move |db| db.reopen_mode(mode),
            move |this, id, _, cx| {
                this.refresh_all(id, cx);
            },
            cx,
        )
    }

    fn invalidate_tables(&mut self, id: TabId, cx: &mut Context<Self>) {
        let labels = self.grid_labels();
        let session = self.sessions.get_mut(&id).unwrap();
        session.selected_cell = None;
        for tab in &mut session.tabs {
            if let InnerTabKind::Table(t) = &mut tab.kind {
                t.result = None;
                t.structure = None;
                for grid in [&t.data_grid, &t.structure_grid] {
                    grid.update(cx, |grid, cx| {
                        grid.update_definition(
                            Default::default(),
                            self.env.tokens,
                            self.env.mono_font.clone(),
                            None,
                            labels.clone(),
                            cx,
                        )
                    });
                }
                t.ddl_editor.update(cx, |editor, cx| {
                    editor.set_read_only(false);
                    editor.replace_text_external(String::new(), cx);
                    editor.set_read_only(true);
                });
            }
        }
    }

    pub(super) fn load_expanded_columns(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if s.busy.is_some() || s.pending_expansions.is_empty() {
            return;
        }
        let mut pending = std::mem::take(&mut s.pending_expansions);
        if s.columns_loaded {
            return;
        }
        pending.retain(|name| {
            s.schema
                .tables
                .iter()
                .any(|t| &t.name == name && t.columns.is_empty())
        });
        if pending.is_empty() {
            return;
        }
        self.submit(
            id,
            move |db| {
                pending
                    .iter()
                    .map(|name| db.table_structure(name))
                    .collect::<Result<Vec<_>>>()
            },
            |this, id, infos, _| {
                let session = this.sessions.get_mut(&id).unwrap();
                for info in infos {
                    if let Some(t) = session
                        .schema
                        .tables
                        .iter_mut()
                        .find(|t| t.name == info.name)
                    {
                        t.columns = info.columns.clone();
                    }
                }
                session.schema_epoch += 1;
            },
            cx,
        );
    }

    pub(super) fn ensure_columns(
        &mut self,
        id: TabId,
        completion: Option<(u64, bool)>,
        cx: &mut Context<Self>,
    ) {
        if !self
            .sessions
            .get(&id)
            .is_some_and(|s| !s.columns_loaded && s.busy.is_none())
        {
            return;
        }
        self.submit(
            id,
            |db| db.load_schema(),
            move |this, id, mut schema, cx| {
                let s = this.sessions.get_mut(&id).unwrap();
                let counts: HashMap<_, _> = s
                    .schema
                    .tables
                    .iter()
                    .filter_map(|t| Some((t.name.as_str(), t.row_count?)))
                    .collect();
                for table in &mut schema.tables {
                    table.row_count = counts.get(table.name.as_str()).copied();
                }
                s.schema = schema;
                s.schema_epoch += 1;
                s.columns_loaded = true;
                if let Some((inner, explicit)) = completion {
                    this.refresh_query_completion(id, inner, explicit, cx);
                }
            },
            cx,
        );
    }

    pub fn refresh_all(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(s) = self.sessions.get(&id) else {
            return;
        };
        if s.busy.is_some() {
            return;
        }
        let columns = s.columns_loaded;
        let expanded = s.expanded_tables.clone();
        self.invalidate_tables(id, cx);
        self.submit(
            id,
            move |db| {
                db.invalidate();
                Ok((
                    if columns {
                        db.load_schema()?
                    } else {
                        let mut catalog = db.load_catalog()?;
                        for t in &mut catalog.tables {
                            if expanded.contains(&t.name) {
                                t.columns = db.table_structure(&t.name)?.columns.clone();
                            }
                        }
                        catalog
                    },
                    db.pragma_info()?,
                ))
            },
            |this, id, (schema, pragma), cx| {
                let session = this.sessions.get_mut(&id).unwrap();
                session.schema = schema;
                session.schema_epoch += 1;
                session.pragma = Some(pragma);
                if let Some(InnerTab {
                    id: inner,
                    kind: InnerTabKind::Table(_),
                    ..
                }) = session.active_tab()
                {
                    let inner = *inner;
                    this.reload_table_tab(id, inner, cx);
                }
            },
            cx,
        )
    }

    pub fn run_integrity_check(&mut self, id: TabId, cx: &mut Context<Self>) {
        self.submit(
            id,
            |db| db.integrity_check(),
            |this, id, lines, _| {
                let ok = lines.len() == 1 && lines[0].eq_ignore_ascii_case("ok");
                this.sessions.get_mut(&id).unwrap().pragma_feedback = Some((lines.join("; "), !ok));
            },
            cx,
        );
    }
    pub fn run_vacuum(&mut self, id: TabId, cx: &mut Context<Self>) {
        if !self.maintenance_allowed(id, cx) {
            return;
        }
        self.submit(
            id,
            |db| db.vacuum(),
            |this, id, _, cx| {
                this.sessions.get_mut(&id).unwrap().pragma_feedback =
                    Some(("VACUUM ✓".into(), false));
                this.refresh_all(id, cx);
            },
            cx,
        );
    }
    pub fn run_analyze(&mut self, id: TabId, cx: &mut Context<Self>) {
        if !self.maintenance_allowed(id, cx) {
            return;
        }
        self.submit(
            id,
            |db| db.analyze(),
            |this, id, _, _| {
                this.sessions.get_mut(&id).unwrap().pragma_feedback =
                    Some(("ANALYZE ✓".into(), false));
            },
            cx,
        );
    }

    pub fn reload_table_tab(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        let empty_labels = self.grid_labels();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        if s.busy.is_some() {
            return;
        }
        let Some(InnerTab {
            kind: InnerTabKind::Table(t),
            ..
        }) = s.tabs.iter_mut().find(|t| t.id == inner)
        else {
            return;
        };
        s.selected_cell = None;
        let req = t.request();
        t.last_error = None;
        t.result = None;
        t.data_grid.update(cx, |g, cx| {
            g.update_definition(
                Default::default(),
                self.env.tokens,
                self.env.mono_font.clone(),
                None,
                empty_labels,
                cx,
            )
        });
        self.submit(
            id,
            move |db| {
                let page = db.browse_table(&req)?;
                Ok((page, db.table_structure(&req.table)?))
            },
            move |this, id, (page, info), cx| {
                let labels = this.grid_labels();
                let empty: SharedString = this.env.i18n.t("sqlite.table.empty").into();
                let session = this.sessions.get_mut(&id).unwrap();
                let Some(InnerTab {
                    kind: InnerTabKind::Table(table),
                    ..
                }) = session.tabs.iter_mut().find(|t| t.id == inner)
                else {
                    return;
                };
                table.is_view = info.is_view;
                if let Some(t) = session
                    .schema
                    .tables
                    .iter_mut()
                    .find(|t| t.name == info.name)
                    && t.columns != info.columns
                {
                    t.columns = info.columns.clone();
                    session.schema_epoch += 1;
                }
                if table.applied_where.is_empty()
                    && let Some(entry) = session
                        .schema
                        .tables
                        .iter_mut()
                        .find(|entry| entry.name == info.name)
                {
                    entry.row_count = page.total_rows;
                }
                if page.truncated {
                    table.last_error = Some(this.env.i18n.t("sqlite.work.limit"));
                }
                table.result = Some(Arc::new(page));
                if !table
                    .structure
                    .as_ref()
                    .is_some_and(|old| Arc::ptr_eq(old, &info))
                {
                    let snapshot = structure_columns_snapshot(&info, empty);
                    table.structure_grid.update(cx, |grid, cx| {
                        grid.update_definition(
                            snapshot,
                            this.env.tokens,
                            this.env.mono_font.clone(),
                            None,
                            labels,
                            cx,
                        )
                    });
                    table.ddl_editor.update(cx, |editor, cx| {
                        editor.set_read_only(false);
                        editor.replace_text_external(info.ddl.clone(), cx);
                        editor.set_read_only(true);
                    });
                    table.structure = Some(info);
                }
                this.refresh_table_grid_snapshot(id, inner, cx);
            },
            cx,
        );
    }

    pub fn commit_pending_edits(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        let Some(s) = self.sessions.get(&id) else {
            return;
        };
        let Some(InnerTab {
            kind: InnerTabKind::Table(t),
            ..
        }) = s.tabs.iter().find(|t| t.id == inner)
        else {
            return;
        };
        let name = t.table_name.clone();
        let batch = t.pending_edits.clone();
        self.submit(
            id,
            move |db| db.commit_edits(&name, &batch),
            move |this, id, affected, cx| {
                let s = this.sessions.get_mut(&id).unwrap();
                if let Some(InnerTab {
                    kind: InnerTabKind::Table(t),
                    ..
                }) = s.tabs.iter_mut().find(|t| t.id == inner)
                {
                    t.pending_edits.clear();
                    t.show_sql_preview = false;
                    t.last_error = None;
                }
                this.invalidate_tables(id, cx);
                this.reload_table_tab(id, inner, cx);
                this.sessions.get_mut(&id).unwrap().status_notice = Some((
                    this.env
                        .i18n
                        .t("sqlite.edits.committed")
                        .replace("{{count}}", &affected.to_string()),
                    false,
                ));
            },
            cx,
        );
    }

    pub fn finish_transaction(&mut self, id: TabId, commit: bool, cx: &mut Context<Self>) {
        if !self.sessions.get(&id).is_some_and(|s| s.transaction) {
            return;
        }
        self.submit(
            id,
            move |db| db.execute_sql(if commit { "COMMIT" } else { "ROLLBACK" }),
            |this, id, _, cx| {
                this.refresh_all(id, cx);
            },
            cx,
        );
    }
}
impl SqliteWorkbenchEntity {
    pub fn run_query(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        self.start_query(id, inner, false, false, cx);
    }
    pub fn explain_query(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        self.start_query(id, inner, true, false, cx);
    }
    pub fn run_current(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        self.start_query(id, inner, false, true, cx);
    }
    pub(super) fn clear_query_result(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        let labels = self.grid_labels();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let Some(InnerTab {
            kind: InnerTabKind::Query(q),
            ..
        }) = s.tabs.iter_mut().find(|t| t.id == inner)
        else {
            return;
        };
        q.executed_text = None;
        q.result = None;
        q.results.clear();
        q.explain_rows.clear();
        q.message = None;
        q.last_error = None;
        q.last_duration_ms = None;
        q.result_mode = QueryResultViewMode::Messages;
        q.result_grid.update(cx, |g, cx| {
            g.update_definition(
                Default::default(),
                self.env.tokens,
                self.env.mono_font.clone(),
                None,
                labels,
                cx,
            )
        });
        if s.active_inner_tab == Some(inner) {
            s.selected_cell = None;
        }
        cx.notify();
    }

    fn start_query(
        &mut self,
        id: TabId,
        inner: u64,
        explain: bool,
        current: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.sessions.get(&id) else {
            return;
        };
        if s.busy.is_some() {
            return;
        }
        let pending = s.pending();
        // Keep up to three other result grids; never evict SQL text or staged changes.
        let expired = s
            .tabs
            .iter()
            .rev()
            .filter(|t| {
                t.id != inner && matches!(&t.kind,InnerTabKind::Query(q) if !q.results.is_empty())
            })
            .skip(3)
            .map(|t| t.id)
            .collect::<Vec<_>>();
        for old in expired {
            self.clear_query_result(id, old, cx);
        }
        self.clear_query_result(id, inner, cx);
        let s = self.sessions.get_mut(&id).unwrap();
        let Some(InnerTab {
            kind: InnerTabKind::Query(q),
            ..
        }) = s.tabs.iter_mut().find(|t| t.id == inner)
        else {
            return;
        };
        let editor = q.editor.read(cx);
        let text = editor.buffer().text_snapshot();
        let selection = editor.cursor().selection();
        let (a, b) = (selection.anchor.0, selection.head.0);
        q.show_history = false;
        q.executed_text = Some(text.clone());
        self.submit(
            id,
            move |db| {
                let sql = if a != b {
                    &text[a.min(b)..a.max(b)]
                } else if explain || current {
                    current_statement(&text, b)
                } else {
                    &text
                };
                let sql = sql.trim().to_owned();
                if explain {
                    let plan = db.explain_query_plan(&sql)?;
                    return Ok((None, plan, sql));
                }
                let outcome = db.execute_script(&sql, pending);
                Ok((Some(outcome), Vec::new(), sql))
            },
            move |this, id, (outcome, plan, sql), cx| {
                let s = this.sessions.get_mut(&id).unwrap();
                s.push_query_history(&sql);
                let Some(InnerTab {
                    kind: InnerTabKind::Query(q),
                    ..
                }) = s.tabs.iter_mut().find(|t| t.id == inner)
                else {
                    return;
                };
                if q.executed_text.is_none() {
                    if matches!(&outcome,Some(Ok(o)) if o.changed)
                        || matches!(&outcome,Some(Err(_)) if !s.pending())
                    {
                        this.refresh_all(id, cx);
                    }
                    return;
                }
                match outcome {
                    None => {
                        q.explain_rows = plan;
                        q.result_mode = QueryResultViewMode::Explain;
                    }
                    Some(Err(error)) => {
                        let message = if s.stopped {
                            this.env.i18n.t("sqlite.work.stopped")
                        } else {
                            failure(error, &this.env.i18n)
                        };
                        q.last_error = Some(message.clone());
                        s.status_notice = Some((message, true));
                        // A script can fail after previous statements committed.
                        if !s.pending() {
                            this.refresh_all(id, cx);
                        }
                    }
                    Some(Ok(SqliteQueryOutcome {
                        results,
                        rows_affected,
                        statements_executed,
                        duration_ms,
                        changed,
                        ..
                    })) => {
                        let count = results.len();
                        let limited = results.iter().any(|r| {
                            r.truncated
                                || r.rows.iter().any(|row| {
                                    row.iter()
                                        .any(|v| matches!(v, SqliteValue::Deferred { .. }))
                                })
                        });
                        let mut message = format!(
                            "#{statements_executed} · Δ {rows_affected} · {duration_ms:.2} ms"
                        );
                        if limited {
                            message.push_str(" · ");
                            message.push_str(&this.env.i18n.t("sqlite.work.limit"));
                        }
                        q.message = Some(message);
                        q.last_duration_ms = Some(duration_ms);
                        q.results = results.into_iter().map(Arc::new).collect();
                        if count > 0 {
                            this.select_result(id, inner, count - 1, cx);
                        }
                        if changed {
                            this.refresh_all(id, cx);
                        }
                    }
                }
            },
            cx,
        );
    }

    pub fn select_result(&mut self, id: TabId, inner: u64, index: usize, cx: &mut Context<Self>) {
        let labels = self.grid_labels();
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let Some(InnerTab {
            kind: InnerTabKind::Query(q),
            ..
        }) = s.tabs.iter_mut().find(|t| t.id == inner)
        else {
            return;
        };
        let Some(result) = q.results.get(index).cloned() else {
            return;
        };
        let snap = result_set_to_snapshot(
            &result,
            None,
            None,
            false,
            self.env.i18n.t("sqlite.query.empty_result").into(),
        );
        q.result_grid.update(cx, |grid, cx| {
            grid.update_definition(
                snap,
                self.env.tokens,
                self.env.mono_font.clone(),
                None,
                labels,
                cx,
            )
        });
        q.result = Some(result);
        q.result_index = index;
        q.result_mode = QueryResultViewMode::Result;
        s.selected_cell = None;
        cx.notify();
    }

    pub fn export_active_result(
        &mut self,
        id: TabId,
        format: ExportFormat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.sessions.get(&id) else {
            return;
        };
        if s.busy.is_some() {
            return;
        }
        let Some(active) = s.active_tab() else { return };
        let i18n = &self.env.i18n;
        let mut options = vec![];
        let name = match &active.kind {
            InnerTabKind::Table(t) => {
                let Some(page) = &t.result else { return };
                let source = if page
                    .rows
                    .iter()
                    .any(|r| r.iter().any(|v| matches!(v, SqliteValue::Deferred { .. })))
                {
                    ExportSource::Page(t.request())
                } else {
                    ExportSource::Snapshot(page.clone())
                };
                options.push((i18n.t("sqlite.work.page"), source));
                if !t.applied_where.is_empty() {
                    options.push((
                        i18n.t("sqlite.work.filtered"),
                        ExportSource::Table(t.request(), true),
                    ));
                }
                options.push((
                    i18n.t("sqlite.work.all"),
                    ExportSource::Table(t.request(), false),
                ));
                t.table_name.clone()
            }
            InnerTabKind::Query(q) => {
                let Some(page) = &q.result else { return };
                if !page
                    .rows
                    .iter()
                    .any(|r| r.iter().any(|v| matches!(v, SqliteValue::Deferred { .. })))
                {
                    options.push((
                        i18n.t("sqlite.work.page"),
                        ExportSource::Snapshot(page.clone()),
                    ));
                }
                if let Some(sql) = &page.rerun_sql {
                    options.push((
                        i18n.t("sqlite.work.rerun"),
                        ExportSource::Query(sql.clone()),
                    ));
                }
                "query_result".into()
            }
        };
        if options.is_empty() {
            cx.emit(SqliteHostRequest::Notify {
                message: i18n.t("sqlite.work.limit"),
                is_error: true,
            });
            return;
        }
        let mut labels = options
            .iter()
            .map(|(label, _)| label.as_str())
            .collect::<Vec<_>>();
        let cancel = i18n.t("common.actions.cancel");
        labels.push(&cancel);
        let prompt = window.prompt(
            gpui::PromptLevel::Info,
            &i18n.t("sqlite.work.scope"),
            None,
            &labels,
            cx,
        );
        cx.spawn(async move |owner, cx| {
            if let Ok(index) = prompt.await
                && let Some((_, source)) = options.into_iter().nth(index)
            {
                let _ = owner.update(cx, |this, cx| {
                    if this.sessions.contains_key(&id) {
                        let extension = match format {
                            ExportFormat::Csv => "csv",
                            ExportFormat::Json => "json",
                            ExportFormat::SqlInsert => "sql",
                        };
                        let base = name.replace(['/', '\\', ':'], "_");
                        cx.emit(SqliteHostRequest::ExportFile {
                            tab_id: id,
                            table: name,
                            source,
                            format,
                            suggested_name: format!("{base}.{extension}"),
                        });
                    }
                });
            }
        })
        .detach();
    }

    pub fn write_export(
        &mut self,
        id: TabId,
        path: PathBuf,
        table: String,
        source: ExportSource,
        format: ExportFormat,
        cx: &mut Context<Self>,
    ) {
        if self.sessions.values().any(|s| s.path == path) {
            cx.emit(SqliteHostRequest::Notify {
                message: self.env.i18n.t("sqlite.work.conflict"),
                is_error: true,
            });
            return;
        }
        self.submit(
            id,
            move |db| db.export(&path, source, &table, format),
            |this, _, _, cx| {
                cx.emit(SqliteHostRequest::Notify {
                    message: this.env.i18n.t("sqlite.notify.exported"),
                    is_error: false,
                });
            },
            cx,
        );
    }

    pub fn rerun_selected_cell(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(s) = self.sessions.get(&id) else {
            return;
        };
        let Some(cell) = s.selected_cell.as_ref() else {
            return;
        };
        let Some(InnerTab {
            kind: InnerTabKind::Query(q),
            ..
        }) = s.active_tab()
        else {
            return;
        };
        let Some(sql) = q.result.as_ref().and_then(|r| r.rerun_sql.clone()) else {
            return;
        };
        let (inner, row, col) = (cell.inner_tab_id, cell.row_index, cell.col_index);
        self.submit(
            id,
            move |db| db.rerun_cell(&sql, row, col),
            move |this, id, value, _| {
                if let Some(sel) = this
                    .sessions
                    .get_mut(&id)
                    .and_then(|s| s.selected_cell.as_mut())
                    && (sel.inner_tab_id, sel.row_index, sel.col_index) == (inner, row, col)
                {
                    sel.formatted.get_mut().take();
                    sel.value = value;
                }
            },
            cx,
        );
    }

    pub fn binary_file(&mut self, id: TabId, import: bool, cx: &mut Context<Self>) {
        let Some(s) = self.sessions.get(&id) else {
            return;
        };
        if s.busy.is_some() {
            return;
        }
        let Some(cell) = &s.selected_cell else { return };
        if !import {
            if let SqliteValue::Blob(bytes) = &cell.value {
                cx.emit(SqliteHostRequest::ExportFile {
                    tab_id: id,
                    source: ExportSource::Binary(bytes.clone()),
                    suggested_name: "value.bin".into(),
                    format: ExportFormat::SqlInsert,
                    table: String::new(),
                });
            }
            return;
        }
        if !cell.editable {
            return;
        }
        let Some(key) = cell.identity.clone() else {
            return;
        };
        let inner = cell.inner_tab_id;
        let column = cell.column_name.clone();
        let receiver = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |owner, cx| {
            let Some(Ok(Some(paths))) = receiver.await.ok() else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = owner.update(cx, |this, cx| {
                let Some(s) = this.sessions.get(&id) else {
                    return;
                };
                if !s.selected_cell.as_ref().is_some_and(|c| {
                    c.editable
                        && c.column_name == column
                        && c.identity.as_ref().is_some_and(|k| Arc::ptr_eq(k, &key))
                }) {
                    return;
                }
                this.submit(
                    id,
                    move |_| {
                        use std::io::Read;
                        const MAX_IMPORT: u64 = 16 * 1024 * 1024;
                        let file = std::fs::File::open(path)?;
                        let mut bytes = Vec::new();
                        file.take(MAX_IMPORT + 1).read_to_end(&mut bytes)?;
                        anyhow::ensure!(bytes.len() <= MAX_IMPORT as usize, "sqlite.work.limit");
                        Ok(bytes)
                    },
                    move |this, id, bytes, cx| {
                        let s = this.sessions.get_mut(&id).unwrap();
                        if let Some(InnerTab {
                            kind: InnerTabKind::Table(table),
                            ..
                        }) = s.tabs.iter_mut().find(|t| t.id == inner)
                        {
                            table.pending_edits.stage_cell_update(
                                key,
                                column,
                                SqliteValue::Blob(bytes),
                            );
                            s.selected_cell = None;
                            this.refresh_table_grid_snapshot(id, inner, cx);
                        }
                    },
                    cx,
                );
            });
        })
        .detach();
    }

    pub fn save_copy(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.sessions.get(&id)
            && s.remote_source_label.is_some()
        {
            cx.emit(SqliteHostRequest::ExportFile {
                tab_id: id,
                table: String::new(),
                source: ExportSource::RemoteCopy,
                format: ExportFormat::SqlInsert,
                suggested_name: "snapshot.db".into(),
            });
        }
    }

    pub fn request_inner_close(
        &mut self,
        id: TabId,
        inner: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.sessions.get(&id) else {
            return;
        };
        if s.busy.is_some() {
            return;
        }
        if s.transaction {
            self.maintenance_allowed(id, cx);
            return;
        }
        if !s.tabs.iter().any(|t| t.id == inner && t.dirty()) {
            self.close_inner_tab(id, inner, cx);
            return;
        }
        let t = &self.env.i18n;
        let prompt = window.prompt(
            gpui::PromptLevel::Warning,
            &t.t("sqlite.work.discard"),
            None,
            &[
                t.t("common.actions.cancel").as_str(),
                t.t("sqlite.edits.discard").as_str(),
            ],
            cx,
        );
        cx.spawn(async move |owner, cx| {
            if let Ok(1) = prompt.await {
                let _ = owner.update(cx, |this, cx| this.close_inner_tab(id, inner, cx));
            }
        })
        .detach();
    }
}
