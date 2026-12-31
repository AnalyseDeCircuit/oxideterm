// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use gpui::Window;
use oxideterm_sqlite::{
    ImportOptions, ImportProgress, SqliteQueryOutcome, SqliteResultSet, current_statement,
};

pub(super) fn failure(error: anyhow::Error, i18n: &I18n) -> String {
    let root = error.root_cause().to_string();
    if root.starts_with("sqlite.work.")
        || matches!(
            root.as_str(),
            "sqlite.ddl.unsupported" | "sqlite.compare.same_db_error" | "sqlite.mock.empty"
        )
    {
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
        self.submit_result(
            id,
            job,
            move |this, id, result, cx| {
                if let Ok(value) = result {
                    done(this, id, value, cx);
                }
            },
            cx,
        );
    }

    pub(super) fn submit_result<T: Send + 'static>(
        &mut self,
        id: TabId,
        job: impl FnOnce(&mut SqliteDatabase) -> Result<T> + Send + 'static,
        done: impl FnOnce(&mut Self, TabId, Result<T, String>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.sessions.get(&id).filter(|s| s.busy.is_none()) else {
            return;
        };
        let Some(worker) = session.worker() else {
            return;
        };
        self.track_job(id, worker.submit(job), done, cx);
    }

    pub(super) fn submit_backend<T: Send + 'static>(
        &mut self,
        id: TabId,
        job: impl Future<Output = Result<T>> + Send + 'static,
        done: impl FnOnce(&mut Self, TabId, Result<T, String>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self
            .sessions
            .get(&id)
            .filter(|s| s.busy.is_none() && !s.is_sqlite())
        else {
            return;
        };
        let mode = s.mode;
        let task = cx
            .background_executor()
            .spawn(async move { Ok((job.await, false, mode)) });
        self.track_job(id, task, done, cx);
    }

    fn track_job<T: Send + 'static>(
        &mut self,
        id: TabId,
        task: impl Future<Output = Result<(Result<T>, bool, SqliteOpenMode)>> + 'static,
        done: impl FnOnce(&mut Self, TabId, Result<T, String>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.sessions.get_mut(&id) else {
            return;
        };
        if session.busy.is_some() {
            return;
        }
        // The host ignores edits while a database job owns the session. Do not
        // open a new editor against rows that may be replaced before it returns.
        let edit_grid = session.active_tab().and_then(|tab| match &tab.kind {
            InnerTabKind::Table(table) => Some(table.data_grid.downgrade()),
            _ => None,
        });
        if let Some(grid) = &edit_grid {
            let _ = grid.update(cx, |grid, _| grid.set_edits_blocked(true));
        }
        let ticket = Arc::new(());
        session.busy = Some(ticket.clone());
        session.stopped = false;
        session.status_notice = None;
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
                if let Some(grid) = edit_grid {
                    let _ = grid.update(cx, |grid, _| grid.set_edits_blocked(false));
                }
                let result = reply.and_then(|(result, transaction, mode)| {
                    session.transaction = transaction;
                    session.mode = mode;
                    result
                });
                let result = result.map_err(|error| {
                    let message = if session.stopped {
                        this.env.i18n.t("sqlite.work.stopped")
                    } else {
                        failure(error, &this.env.i18n)
                    };
                    session.status_notice = Some((message.clone(), true));
                    if session.pragma_popover_open {
                        session.pragma_feedback = Some((message.clone(), true));
                    }
                    message
                });
                let success = result.is_ok();
                done(this, id, result, cx);
                if success {
                    this.load_expanded_columns(id, cx);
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
            if let Some(worker) = session.worker() {
                worker.interrupt();
            } else if let Some(b) = session
                .backend()
                .filter(|b| b.driver.capabilities().cancel_query)
            {
                let driver = b.driver.clone();
                let ticket = session.busy.clone().unwrap();
                let task = cx
                    .background_executor()
                    .spawn(async move { driver.cancel_active_query().await });
                cx.spawn(async move |owner, cx| {
                    if let Err(error) = task.await {
                        let _ = owner.update(cx, |this, cx| {
                            if let Some(s) = this.sessions.get_mut(&id)
                                && s.busy.as_ref().is_some_and(|t| Arc::ptr_eq(t, &ticket))
                            {
                                s.stopped = false;
                                s.status_notice =
                                    Some((failure(error.into(), &this.env.i18n), true));
                                cx.notify();
                            }
                        });
                    }
                })
                .detach();
            } else {
                return;
            }
            session.stopped = true;
            cx.notify();
        }
    }

    pub(super) fn maintenance_allowed(&mut self, id: TabId, cx: &mut Context<Self>) -> bool {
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

    pub(super) fn write_allowed(&mut self, id: TabId, cx: &mut Context<Self>) -> bool {
        if !self.maintenance_allowed(id, cx) {
            return false;
        }
        let s = self.sessions.get_mut(&id).unwrap();
        if s.mode != SqliteOpenMode::ReadWrite || (s.is_sqlite() && s.remote_source_label.is_some())
        {
            let msg = self.env.i18n.t("sqlite.work.readonly");
            s.status_notice = Some((msg.clone(), true));
            s.pragma_feedback = Some((msg, true));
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
        if !session.is_sqlite() || session.remote_source_label.is_some() {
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

    pub(super) fn invalidate_tables(&mut self, id: TabId, cx: &mut Context<Self>) {
        let labels = self.grid_labels();
        let session = self.sessions.get_mut(&id).unwrap();
        session.selected_cell = None;
        for tab in &mut session.tabs {
            if let InnerTabKind::Table(t) = &mut tab.kind {
                t.result = None;
                t.backend_page = None;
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
        if let Some(b) = s.backend() {
            let driver = b.driver.clone();
            let paths: Vec<_> = pending
                .iter()
                .filter_map(|n| b.paths.get(n).cloned())
                .collect();
            self.submit_backend(
                id,
                async move {
                    let mut columns = Vec::new();
                    for path in paths {
                        columns.push(backend::structure(driver.table_structure(&path).await?));
                    }
                    Ok(columns)
                },
                |this, id, result, _| {
                    let Ok(infos) = result else { return };
                    let s = this.sessions.get_mut(&id).unwrap();
                    for info in infos {
                        if let Some(t) = s.schema.tables.iter_mut().find(|t| t.name == info.name) {
                            t.columns = info.columns.clone();
                        }
                    }
                    s.schema_epoch += 1;
                },
                cx,
            );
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
            .is_some_and(|s| s.is_sqlite() && !s.columns_loaded && s.busy.is_none())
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
                if let Some((inner, explicit)) = completion
                    && let Some(InnerTab {
                        id: active,
                        kind: InnerTabKind::Query(query),
                        ..
                    }) = s.active_tab()
                    && *active == inner
                    && query.dismissed_completion_version.is_none()
                {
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
        if !s.is_sqlite() {
            self.refresh_backend(id, cx);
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
                match session.active_tab() {
                    Some(InnerTab {
                        id: inner,
                        kind: InnerTabKind::Table(_),
                        ..
                    }) => {
                        let inner = *inner;
                        this.reload_table_tab(id, inner, cx);
                    }
                    Some(InnerTab {
                        kind: InnerTabKind::Overview(_),
                        ..
                    }) => {
                        this.refresh_overview_tab(id, cx);
                    }
                    _ => {}
                }
            },
            cx,
        )
    }

    // Schema changes can affect every open tab, including views and FK targets.
    // Read their pages in one worker job so the session's busy guard never skips a tab.
    pub(super) fn refresh_after_write(&mut self, id: TabId, cx: &mut Context<Self>) {
        self.invalidate_tables(id, cx);
        let s = &self.sessions[&id];
        let expanded = s.expanded_tables.clone();
        let requests = s
            .tabs
            .iter()
            .filter_map(|t| match &t.kind {
                InnerTabKind::Table(table) => Some((t.id, table.request())),
                _ => None,
            })
            .collect::<Vec<_>>();
        self.submit(
            id,
            move |db| {
                db.invalidate();
                let mut schema = db.load_catalog()?;
                for t in &mut schema.tables {
                    if expanded.contains(&t.name) {
                        t.columns = db.table_structure(&t.name)?.columns.clone();
                    }
                }
                let mut pages = vec![];
                for (inner, req) in requests {
                    if !schema
                        .tables
                        .iter()
                        .chain(&schema.views)
                        .any(|e| e.name == req.table)
                    {
                        continue;
                    }
                    let page = db
                        .browse_table(&req)
                        .and_then(|page| Ok((page, db.table_structure(&req.table)?)));
                    pages.push((inner, page));
                }
                Ok((schema, db.pragma_info()?, pages))
            },
            |this, id, (schema, pragma, pages), cx| {
                let s = this.sessions.get_mut(&id).unwrap();
                s.columns_loaded = false;
                s.schema_epoch += 1;
                s.pragma = Some(pragma);
                s.expanded_tables
                    .retain(|name| schema.tables.iter().any(|t| &t.name == name));
                s.schema = schema;
                s.tabs.retain(|t| {
                    !matches!(t.kind, InnerTabKind::Table(_))
                        || pages.iter().any(|(inner, _)| *inner == t.id)
                });
                if !s.tabs.iter().any(|t| Some(t.id) == s.active_inner_tab) {
                    s.active_inner_tab = s.tabs.first().map(|t| t.id);
                }
                if s.tabs.is_empty() {
                    this.open_query_tab(id, None, cx);
                }
                for (inner, page) in pages {
                    match page {
                        Ok((page, info)) => this.publish_table_page(id, inner, page, info, cx),
                        Err(err) => {
                            let message = failure(err, &this.env.i18n);
                            if let Some(table) = this.table_mut(id, inner) {
                                table.last_error = Some(message);
                            }
                        }
                    }
                }
            },
            cx,
        );
    }

    pub fn execute_ddl_dialog(&mut self, id: TabId, cx: &mut Context<Self>) {
        if !self.write_allowed(id, cx) {
            return;
        }
        let Some(dialog) = self
            .sessions
            .get_mut(&id)
            .and_then(|s| s.ddl_dialog.as_mut())
        else {
            return;
        };
        let sql = match dialog.preview_sql(cx) {
            Ok(sql) => sql,
            Err(err) => {
                dialog.error = Some(failure(err, &self.env.i18n));
                cx.notify();
                return;
            }
        };
        dialog.error = None;
        let kind = dialog.kind.clone();
        let new_name = dialog.primary_name_field.read(cx).text().to_owned();
        let original = dialog.current_structure.clone();
        self.submit_result(
            id,
            move |db| {
                if let Some(original) = original {
                    anyhow::ensure!(
                        db.table_structure(&original.name)?.as_ref() == original.as_ref(),
                        "sqlite.work.conflict"
                    );
                }
                db.execute_ddl_script(&sql)
            },
            move |this, id, result, cx| {
                let s = this.sessions.get_mut(&id).unwrap();
                if let Err(message) = result {
                    if let Some(dialog) = &mut s.ddl_dialog {
                        dialog.error = Some(message);
                    }
                    return;
                }
                s.ddl_dialog = None;
                use DdlDialogKind::*;
                let affected = match &kind {
                    RenameTable { old_name }
                    | AlterTable {
                        original_table: old_name,
                    } => {
                        if s.expanded_tables.remove(old_name) {
                            s.expanded_tables.insert(new_name.clone());
                        }
                        Some(old_name)
                    }
                    RenameColumn { table, .. } | DropColumn { table, .. } => Some(table),
                    _ => None,
                };
                for tab in &mut s.tabs {
                    let InnerTabKind::Table(t) = &mut tab.kind else {
                        continue;
                    };
                    t.pending_edits.clear();
                    if affected != Some(&t.table_name) {
                        continue;
                    }
                    if matches!(kind, RenameTable { .. } | AlterTable { .. }) {
                        tab.title = new_name.clone();
                        t.table_name = new_name.clone();
                    }
                    if !matches!(kind, RenameTable { .. }) {
                        t.sort_column = None;
                        t.page_index = 0;
                        t.applied_where.clear();
                        t.where_field
                            .update(cx, |field, cx| field.sync_value("", cx));
                        t.filter_rules.clear();
                        t.hidden_columns.clear();
                        t.data_grid
                            .update(cx, |grid, cx| grid.set_hidden_columns(BTreeSet::new(), cx));
                    }
                }
                this.refresh_after_write(id, cx);
            },
            cx,
        );
    }

    pub fn request_import_file(
        &mut self,
        id: TabId,
        default_table: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self
            .session(id)
            .is_some_and(|s| s.can_transfer() && s.can_insert())
            && self.write_allowed(id, cx)
        {
            cx.emit(SqliteHostRequest::PickImportFile {
                tab_id: id,
                default_table,
            });
        }
    }

    pub fn open_import_preview(
        &mut self,
        id: TabId,
        path: PathBuf,
        default_table: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if !self
            .session(id)
            .is_some_and(|s| s.can_transfer() && s.can_insert())
            || !self.write_allowed(id, cx)
        {
            return;
        }
        let read = move || -> Result<_> {
            let preview = oxideterm_sqlite::preview_import_file(&path)?;
            Ok((path, preview))
        };
        let done = move |this: &mut Self,
                         id,
                         result: Result<(PathBuf, oxideterm_sqlite::ImportPreview), String>,
                         cx: &mut Context<Self>| {
            let Ok((path, preview)) = result else { return };
            let create_table = this.sessions[&id].is_sqlite() && default_table.is_none();
            let name = default_table
                .as_deref()
                .or_else(|| path.file_stem()?.to_str())
                .unwrap_or_default();
            let table_field = this.new_field("sqlite.ddl.table_name", name, cx);
            let mappings = preview
                .headers
                .iter()
                .enumerate()
                .map(
                    |(source_index, name)| oxideterm_sqlite::ImportColumnMapping {
                        source_index,
                        target_column: name.clone(),
                    },
                )
                .collect();
            this.sessions.get_mut(&id).unwrap().import_modal = Some(ImportModalState {
                path,
                preview: Arc::new(preview),
                table_field,
                create_table,
                mappings,
                progress: None,
                running: false,
                error: None,
            });
        };
        if self.sessions[&id].is_sqlite() {
            self.submit_result(id, move |_| read(), done, cx);
        } else {
            self.submit_backend(id, async move { read() }, done, cx);
        }
    }

    pub fn toggle_import_create_table(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(modal) = self
            .sessions
            .get_mut(&id)
            .and_then(|s| s.import_modal.as_mut())
            .filter(|m| !m.running)
        {
            modal.create_table = !modal.create_table;
            cx.notify();
        }
    }

    pub fn close_import_modal(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.sessions.get_mut(&id)
            && s.import_modal.as_ref().is_some_and(|m| !m.running)
        {
            s.import_modal = None;
            cx.notify();
        }
    }

    pub fn execute_import(&mut self, id: TabId, cx: &mut Context<Self>) {
        if !self.write_allowed(id, cx) {
            return;
        }
        let Some(m) = self
            .sessions
            .get_mut(&id)
            .and_then(|s| s.import_modal.as_mut())
        else {
            return;
        };
        let options = ImportOptions {
            table: m.table_field.read(cx).text().to_owned(),
            create_table: m.create_table,
            mappings: m.mappings.clone(),
            batch_size: 500,
        };
        let path = m.path.clone();
        let preview = m.preview.clone();
        m.running = true;
        m.error = None;
        m.progress = Some(ImportProgress {
            processed: 0,
            total: m.preview.total_rows,
        });
        let done = |this: &mut Self,
                    id,
                    result: Result<oxideterm_sqlite::ImportSummary, String>,
                    cx: &mut Context<Self>| {
            let s = this.sessions.get_mut(&id).unwrap();
            match result {
                Ok(summary) => {
                    s.import_modal = None;
                    cx.emit(SqliteHostRequest::Notify {
                        message: this
                            .env
                            .i18n
                            .t("sqlite.import.done")
                            .replace("{{inserted}}", &summary.inserted.to_string())
                            .replace("{{skipped}}", &summary.skipped.to_string()),
                        is_error: false,
                    });
                    if s.is_sqlite() {
                        this.refresh_after_write(id, cx);
                    } else {
                        this.refresh_backend(id, cx);
                    }
                }
                Err(message) => {
                    if let Some(m) = &mut s.import_modal {
                        m.running = false;
                        m.error = Some(message);
                    }
                }
            }
        };
        if let Some(b) = self.sessions[&id].backend() {
            let driver = b.driver.clone();
            let target = b.paths.get(&options.table).cloned();
            self.submit_backend(
                id,
                async move {
                    let caps = driver.capabilities();
                    anyhow::ensure!(
                        caps.insert_row && caps.import_export && !caps.read_only,
                        "sqlite.work.readonly"
                    );
                    let table = target.ok_or_else(|| anyhow::anyhow!("sqlite.work.conflict"))?;
                    let batch = backend::import_batch(&path, &preview, options, table)?;
                    let result = driver.apply_mutations(batch).await?;
                    Ok(oxideterm_sqlite::ImportSummary {
                        inserted: result.rows_affected,
                        skipped: preview.total_rows.saturating_sub(result.rows_affected),
                    })
                },
                done,
                cx,
            );
            return;
        }
        let progress = Arc::new(std::sync::Mutex::new(None));
        let sender = progress.clone();
        self.submit_result(
            id,
            move |db| {
                db.import_previewed_file(&path, &preview, &options, |p| {
                    *sender.lock().unwrap() = Some(p)
                })
            },
            done,
            cx,
        );
        self.watch_progress(id, progress, cx);
    }

    pub fn request_restore_sql(&mut self, id: TabId, cx: &mut Context<Self>) {
        if self.write_allowed(id, cx) {
            cx.emit(SqliteHostRequest::PickRestoreSqlFile { tab_id: id });
        }
    }

    pub fn run_restore_sql(&mut self, id: TabId, path: PathBuf, cx: &mut Context<Self>) {
        if !self.write_allowed(id, cx) {
            return;
        }
        let s = self.sessions.get_mut(&id).unwrap();
        s.restore_progress = Some(RestoreProgressState {
            path: path.clone(),
            done: 0,
            total: 0,
            running: true,
            error: None,
        });
        let progress = Arc::new(std::sync::Mutex::new(None));
        let sender = progress.clone();
        let last = progress.clone();
        self.submit_result(
            id,
            move |db| {
                db.restore_sql_file(&path, |processed, total| {
                    *sender.lock().unwrap() = Some(ImportProgress { processed, total });
                })
            },
            move |this, id, result, cx| {
                if let Some(p) = &mut this.sessions.get_mut(&id).unwrap().restore_progress {
                    p.running = false;
                    if let Some(latest) = *last.lock().unwrap() {
                        p.done = latest.processed;
                        p.total = latest.total;
                    }
                    match result {
                        Ok(done) => {
                            p.done = done;
                            p.total = done;
                        }
                        Err(message) => p.error = Some(message),
                    }
                }
                // A script with explicit transactions may have committed before an error.
                this.refresh_after_write(id, cx);
            },
            cx,
        );
        self.watch_progress(id, progress, cx);
    }

    pub fn dismiss_restore_progress(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.sessions.get_mut(&id)
            && s.restore_progress.as_ref().is_some_and(|p| !p.running)
        {
            s.restore_progress = None;
            cx.notify();
        }
    }

    // Coalesce statement callbacks rather than enqueueing one UI event per row.
    fn watch_progress(
        &self,
        id: TabId,
        progress: Arc<std::sync::Mutex<Option<ImportProgress>>>,
        cx: &mut Context<Self>,
    ) {
        let Some(ticket) = self.sessions[&id].busy.clone() else {
            return;
        };
        cx.spawn(async move |owner, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(80))
                    .await;
                let latest = progress.lock().unwrap().take();
                let active = owner.update(cx, |this, cx| {
                    let Some(s) = this.sessions.get_mut(&id) else {
                        return false;
                    };
                    if !s.busy.as_ref().is_some_and(|t| Arc::ptr_eq(t, &ticket)) {
                        return false;
                    }
                    if let Some(p) = latest {
                        if let Some(m) = s.import_modal.as_mut().filter(|m| m.running) {
                            m.progress = Some(p);
                        } else if let Some(r) = s.restore_progress.as_mut().filter(|r| r.running) {
                            r.done = p.processed;
                            r.total = p.total;
                        }
                        cx.notify();
                    }
                    true
                });
                if !matches!(active, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn run_integrity_check(&mut self, id: TabId, cx: &mut Context<Self>) {
        self.submit(
            id,
            |db| db.integrity_check(),
            |this, id, lines, cx| {
                let ok = lines.len() == 1 && lines[0].eq_ignore_ascii_case("ok");
                let feedback = (lines.join("; "), !ok);
                this.sessions.get_mut(&id).unwrap().pragma_feedback = Some(feedback.clone());
                this.set_overview_feedback(id, feedback, cx);
            },
            cx,
        );
    }
    pub fn run_vacuum(&mut self, id: TabId, cx: &mut Context<Self>) {
        if !self.write_allowed(id, cx) {
            return;
        }
        self.submit(
            id,
            |db| db.vacuum(),
            |this, id, _, cx| {
                let feedback = ("VACUUM ✓".into(), false);
                this.sessions.get_mut(&id).unwrap().pragma_feedback = Some(feedback.clone());
                this.set_overview_feedback(id, feedback, cx);
                this.refresh_all(id, cx);
            },
            cx,
        );
    }
    pub fn run_analyze(&mut self, id: TabId, cx: &mut Context<Self>) {
        if !self.write_allowed(id, cx) {
            return;
        }
        self.submit(
            id,
            |db| db.analyze(),
            |this, id, _, cx| {
                let feedback = ("ANALYZE ✓".into(), false);
                this.sessions.get_mut(&id).unwrap().pragma_feedback = Some(feedback.clone());
                this.set_overview_feedback(id, feedback, cx);
            },
            cx,
        );
    }

    pub fn set_table_sort_explicit(
        &mut self,
        id: TabId,
        inner: u64,
        sort: Option<(String, SqliteSortDirection)>,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self
            .sessions
            .get(&id)
            .filter(|s| s.busy.is_none() && s.active_inner_tab == Some(inner))
        else {
            return;
        };
        let Some(InnerTab {
            kind: InnerTabKind::Table(table),
            ..
        }) = session.active_tab()
        else {
            return;
        };
        let mut req = table.request();
        let (column, direction) = sort.map_or((None, SqliteSortDirection::Asc), |(key, dir)| {
            (Some(key), dir)
        });
        req.sort_column = column.clone();
        req.sort_direction = direction;
        req.offset = 0;
        let grid = table.data_grid.clone();
        let pending = column.as_ref().or(table.sort_column.as_ref()).cloned();
        grid.update(cx, |grid, cx| grid.begin_sort(pending, cx));
        // Keep the old page, sort arrow and pagination together until SQLite
        // accepts the new order. A failed or cancelled sort leaves them intact.
        self.submit_browse(
            id,
            req,
            move |this, id, result, cx| {
                grid.update(cx, |grid, cx| grid.finish_sort(result.is_ok(), cx));
                let Ok((page, info, meta)) = result else {
                    return;
                };
                let Some(table) = this.table_mut(id, inner) else {
                    return;
                };
                table.sort_column = column;
                table.sort_direction = direction;
                table.page_index = 0;
                table.backend_page = meta;
                this.clear_grid_selection(id, inner, cx);
                this.publish_table_page(id, inner, page, info, cx);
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
        t.backend_page = None;
        self.submit_browse(
            id,
            req,
            move |this, id, result, cx| {
                let Ok((page, info, meta)) = result else {
                    return;
                };
                let Some(t) = this.table_mut(id, inner) else {
                    return;
                };
                t.backend_page = meta;
                this.publish_table_page(id, inner, page, info, cx);
            },
            cx,
        );
    }

    fn publish_table_page(
        &mut self,
        id: TabId,
        inner: u64,
        page: SqliteResultSet,
        info: Arc<SqliteTableStructure>,
        cx: &mut Context<Self>,
    ) {
        let labels = self.grid_labels();
        let empty: SharedString = self.env.i18n.t("sqlite.table.empty").into();
        let session = self.sessions.get_mut(&id).unwrap();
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
        table.last_error = page.truncated.then(|| self.env.i18n.t("sqlite.work.limit"));
        if !table.hidden_columns.is_empty() {
            let columns: BTreeSet<&str> = page.columns.iter().map(String::as_str).collect();
            table
                .hidden_columns
                .retain(|key| columns.contains(key.as_ref()));
            if table.hidden_columns.len() == page.columns.len() {
                table.hidden_columns.clear();
            }
            table.data_grid.update(cx, |grid, cx| {
                grid.set_hidden_columns(table.hidden_columns.clone(), cx)
            });
        }
        if table
            .result
            .as_ref()
            .is_none_or(|old| old.columns != page.columns)
        {
            table.column_names_folded.take();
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
                    self.env.tokens,
                    self.env.mono_font.clone(),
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
        self.refresh_table_grid_snapshot(id, inner, cx);
    }

    pub fn commit_pending_edits(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        if !self.flush_grid_edit(id, inner, cx) {
            return;
        }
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
        if t.backend_edits.is_some() {
            self.apply_backend_edits(id, inner, false, cx);
            return;
        }
        if t.pending_edits.is_empty() {
            return;
        }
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
        q.result_has_params = false;
        q.result = None;
        q.results.clear();
        q.backend_pages.clear();
        q.filtered_rows = None;
        q.chart_task = None;
        q.applied_chart_filter = None;
        q.chart_filter = None;
        q.chart_data = None;
        q.chart_error = None;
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
        if s.pending_param_prompt.is_some() || s.pending_risk_confirm.is_some() {
            return;
        }
        let Some(InnerTab {
            kind: InnerTabKind::Query(q),
            ..
        }) = s.tabs.iter().find(|t| t.id == inner)
        else {
            return;
        };
        let editor = q.editor.read(cx);
        let text = editor.buffer().text_snapshot();
        let selection = editor.cursor().selection();
        let (a, b) = (selection.anchor.0, selection.head.0);
        if !s.is_sqlite() {
            if !s.can_query() || (explain && !s.can_explain()) {
                return;
            }
            let single = current || s.capabilities().is_some_and(|c| !c.multi_statement);
            let sql = if a != b {
                text[a.min(b)..a.max(b)].to_owned()
            } else if explain {
                current_statement(&text, b).to_owned()
            } else {
                text.to_string()
            };
            let cursor = (single && a == b && !explain).then_some(b);
            self.execute_backend_query(id, inner, sql, cursor, explain, cx);
            return;
        }
        let sql = if a != b {
            &text[a.min(b)..a.max(b)]
        } else if explain || current {
            current_statement(&text, b)
        } else {
            &text
        }
        .trim()
        .to_owned();
        if explain {
            self.execute_query(id, inner, sql, true, None, cx);
            return;
        }
        let (sql, findings) = oxideterm_sqlite::analyze_sql(sql);
        if !sql.params().is_empty() {
            let params = sql
                .params()
                .iter()
                .map(|_| self.new_field("sqlite.params.value", "", cx))
                .collect();
            self.sessions.get_mut(&id).unwrap().pending_param_prompt = Some(PendingParamPrompt {
                inner_id: inner,
                sql,
                params,
                error: None,
            });
            cx.notify();
            return;
        }
        self.run_or_confirm(id, inner, sql.into_source(), None, findings, cx);
    }

    pub fn submit_param_prompt(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(s) = self.sessions.get_mut(&id).filter(|s| s.busy.is_none()) else {
            return;
        };
        let Some(p) = s.pending_param_prompt.as_mut() else {
            return;
        };
        let mut values = HashMap::new();
        for (spec, field) in p.sql.params().iter().zip(&p.params) {
            let text = field.read(cx).text();
            let value = if text.eq_ignore_ascii_case("NULL") {
                SqliteValue::Null
            } else if let Some(quoted) = text.strip_prefix('\'').and_then(|v| v.strip_suffix('\''))
            {
                SqliteValue::Text(quoted.replace("''", "'"))
            } else if let Ok(n) = text.parse::<i64>() {
                SqliteValue::Integer(n)
            } else if text.contains(['.', 'e', 'E']) {
                parse_edited_value(text, Some("REAL"))
            } else {
                SqliteValue::Text(text.to_owned())
            };
            // Named sigils are distinct; bare question marks have synthetic names.
            let key = if spec.kind == oxideterm_sqlite::SqlParamKind::PositionalQuestion {
                &spec.name
            } else {
                &spec.token
            };
            if values.insert(key.clone(), value).is_some() {
                p.error = Some(self.env.i18n.t("sqlite.params.ambiguous"));
                cx.notify();
                return;
            }
        }
        match p.sql.substitute(&values) {
            Ok(sql) => {
                let prompt = s.pending_param_prompt.take().unwrap();
                let findings = oxideterm_sqlite::classify_sql_risk(&sql);
                self.run_or_confirm(
                    id,
                    prompt.inner_id,
                    sql,
                    Some(prompt.sql.into_source()),
                    findings,
                    cx,
                );
            }
            Err(err) => {
                p.error = Some(failure(err, &self.env.i18n));
                cx.notify();
            }
        }
    }

    pub fn cancel_param_prompt(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.sessions.get_mut(&id) {
            s.pending_param_prompt = None;
            cx.notify();
        }
    }

    fn run_or_confirm(
        &mut self,
        id: TabId,
        inner: u64,
        sql: String,
        history_sql: Option<String>,
        findings: Vec<oxideterm_sqlite::SqlRiskFinding>,
        cx: &mut Context<Self>,
    ) {
        if !findings.is_empty() {
            self.sessions.get_mut(&id).unwrap().pending_risk_confirm = Some(PendingRiskConfirm {
                inner_id: inner,
                sql,
                findings,
                history_sql,
            });
            cx.notify();
            return;
        }
        self.execute_query(id, inner, sql, false, history_sql, cx);
    }

    pub fn confirm_risk_execution(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(prompt) = self
            .sessions
            .get_mut(&id)
            .filter(|s| s.busy.is_none())
            .and_then(|s| s.pending_risk_confirm.take())
        {
            self.execute_query(
                id,
                prompt.inner_id,
                prompt.sql,
                false,
                prompt.history_sql,
                cx,
            );
        }
    }

    pub fn cancel_risk_execution(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.sessions.get_mut(&id) {
            s.pending_risk_confirm = None;
            cx.notify();
        }
    }

    fn execute_query(
        &mut self,
        id: TabId,
        inner: u64,
        sql: String,
        explain: bool,
        history_sql: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let s = &self.sessions[&id];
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
        q.show_history = false;
        q.executed_text = Some(q.editor.read(cx).buffer().text_snapshot());
        q.result_has_params = history_sql.is_some();
        self.submit(
            id,
            move |db| {
                if explain {
                    let plan = db.explain_query_plan(&sql)?;
                    return Ok((None, plan, sql));
                }
                let outcome = db.execute_script(&sql, pending);
                Ok((Some(outcome), Vec::new(), sql))
            },
            move |this, id, (outcome, plan, sql), cx| {
                let s = this.sessions.get_mut(&id).unwrap();
                s.push_query_history(history_sql.as_deref().unwrap_or(&sql));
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
        if index >= q.results.len() {
            return;
        }
        q.result_index = index;
        q.filtered_rows = None;
        q.result_mode = QueryResultViewMode::Result;
        q.chart_task = None;
        q.applied_chart_filter = None;
        q.chart_filter = None;
        q.chart_data = None;
        q.chart_error = None;
        q.result = Some(q.results[index].clone());
        s.selected_cell = None;
        self.update_query_grid(id, inner, cx);
    }

    pub(super) fn update_query_grid(&self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        let Some(InnerTab {
            kind: InnerTabKind::Query(q),
            ..
        }) = self
            .sessions
            .get(&id)
            .and_then(|s| s.tabs.iter().find(|t| t.id == inner))
        else {
            return;
        };
        let Some(result) = &q.result else { return };
        let snap = result_set_to_snapshot(
            result,
            None,
            None,
            false,
            None,
            false,
            self.env.i18n.t("sqlite.table.empty").into(),
        );
        q.result_grid.update(cx, |grid, cx| {
            grid.update_definition(
                snap,
                self.env.tokens,
                self.env.mono_font.clone(),
                None,
                self.grid_labels(),
                cx,
            )
        });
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
        if s.busy.is_some() || !s.can_transfer() {
            return;
        }
        let Some(active) = s.active_tab() else { return };
        let i18n = &self.env.i18n;
        let mut options = vec![];
        let name = match &active.kind {
            InnerTabKind::Table(t) if !s.is_sqlite() => {
                let Some(page) = &t.result else { return };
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
                t.table_name.clone()
            }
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
            InnerTabKind::ErDiagram(_) | InnerTabKind::Overview(_) => return,
        };
        if options.is_empty() {
            cx.emit(SqliteHostRequest::Notify {
                message: i18n.t("sqlite.work.limit"),
                is_error: true,
            });
            return;
        }
        let choices = options
            .iter()
            .map(|(label, _)| label.clone())
            .collect::<Vec<_>>();
        let dialog = oxideterm_gpui_ui::choice_dialog::ChoiceDialog {
            title: i18n.t("sqlite.work.scope"),
            description: None,
            choices,
            cancel: i18n.t("common.actions.cancel"),
            confirm: i18n.t("sqlite.codegen.export"),
        };
        let prompt =
            oxideterm_gpui_ui::choice_dialog::choice_dialog(self.env.tokens, dialog, window, cx);
        cx.spawn(async move |owner, cx| {
            if let Some(index) = prompt.await
                && let Some((_, source)) = options.into_iter().nth(index)
            {
                let _ = owner.update(cx, |this, cx| {
                    if this.sessions.contains_key(&id) {
                        let extension = match format {
                            ExportFormat::Csv => "csv",
                            ExportFormat::Json => "json",
                            ExportFormat::SqlInsert => "sql",
                            ExportFormat::Markdown => "md",
                            ExportFormat::Xlsx => "xlsx",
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
        if let Some(s) = self.session(id).filter(|s| !s.is_sqlite()) {
            if !s.can_transfer() || !matches!(source, ExportSource::Snapshot(_)) {
                return;
            }
            self.submit_backend(id, async move {
                SqliteDatabase::open_in_memory()?.export(&path, source, &table, format)
            }, |this, _, result, cx| {
                if result.is_ok() {
                    cx.emit(SqliteHostRequest::Notify {
                        message: this.env.i18n.t("sqlite.notify.exported"), is_error: false,
                    });
                }
            }, cx);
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
        // The grid indexes the filtered page; a rerun indexes the original SQL result.
        let source_row = if q.applied_chart_filter.is_some() {
            let Some(visible) = q.result.as_ref().and_then(|r| r.rows.get(row)) else {
                return;
            };
            let Some(index) = q.results[q.result_index]
                .rows
                .iter()
                .position(|r| Arc::ptr_eq(r, visible))
            else {
                return;
            };
            index
        } else {
            row
        };
        self.submit(
            id,
            move |db| db.rerun_cell(&sql, source_row, col),
            move |this, id, value, _| {
                if let Some(sel) = this
                    .sessions
                    .get_mut(&id)
                    .and_then(|s| s.selected_cell.as_mut())
                    && (sel.inner_tab_id, sel.row_index, sel.col_index) == (inner, row, col)
                {
                    sel.formatted.get_mut().take();
                    sel.value = SelectedValue::shared(Arc::new(value));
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
            if let SqliteValue::Blob(bytes) = cell.value.as_ref() {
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
        let row = cell.row_index;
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
                                key.clone(),
                                column,
                                SqliteValue::Blob(bytes),
                            );
                            s.selected_cell = None;
                            this.refresh_edited_row(id, inner, row, &key, cx);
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
            && s.is_sqlite()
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
        if !self.flush_grid_edit(id, inner, cx) {
            return;
        }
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
                gpui::PromptButton::cancel(t.t("common.actions.cancel")),
                gpui::PromptButton::new(t.t("sqlite.edits.discard")),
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
