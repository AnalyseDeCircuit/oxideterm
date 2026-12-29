// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

mod jobs;
use crate::convert::{result_set_to_snapshot, structure_columns_snapshot};
use crate::session::*;
use anyhow::Result;
use gpui::{AppContext, ClipboardItem, Context, Entity, EventEmitter, SharedString};
use oxideterm_editor_syntax::LanguageId;
use oxideterm_gpui_datagrid::{DataGridEvent, DataGridLabels, DataGridSortDirection, DataGridView};
use oxideterm_gpui_editor::{
    EditorContextMenuLabels, EditorPresentation, TextEditorView,
    line_edit::{FieldEvent, LineField},
};
use oxideterm_i18n::I18n;
use oxideterm_sqlite::{
    ExportFormat, ExportSource, OpenedDatabase, PendingEditBatch, SqliteDatabase, SqliteOpenMode,
    SqliteSortDirection, SqliteTableBrowseRequest, SqliteValue, complete_sql,
};
use oxideterm_theme::ThemeTokens;
use oxideterm_workspace::TabId;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

pub(crate) const MAX_INLINE_HEX_EDIT_BYTES: usize = 64 * 1024;

#[derive(Clone)]
pub struct SqliteWorkspaceEnvironment {
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub mono_font: SharedString,
    pub has_background: bool,
}

#[derive(Clone)]
pub enum SqliteHostRequest {
    ExportFile {
        suggested_name: String,
        tab_id: TabId,
        table: String,
        source: ExportSource,
        format: ExportFormat,
    },
    Notify {
        message: String,
        is_error: bool,
    },
    OpenPath {
        path: PathBuf,
        display_name: Option<String>,
        mode: SqliteOpenMode,
    },
}

pub struct SqliteWorkbenchEntity {
    pub(crate) sessions: HashMap<TabId, SqliteTabSession>,
    pub(crate) env: SqliteWorkspaceEnvironment,
}

impl EventEmitter<SqliteHostRequest> for SqliteWorkbenchEntity {}

impl SqliteWorkbenchEntity {
    pub fn new(env: SqliteWorkspaceEnvironment) -> Self {
        Self {
            sessions: HashMap::new(),
            env,
        }
    }

    pub fn sync_environment(&mut self, env: SqliteWorkspaceEnvironment, cx: &mut Context<Self>) {
        let visual_changed = self.env.tokens != env.tokens
            || self.env.i18n.locale() != env.i18n.locale()
            || self.env.mono_font != env.mono_font
            || self.env.has_background != env.has_background;
        if !visual_changed {
            return;
        }
        self.env = env;
        if !visual_changed {
            cx.notify();
            return;
        }
        let tokens = self.env.tokens;
        let mono_font = self.env.mono_font.clone();
        let i18n = self.env.i18n.clone();
        let grid_labels = self.grid_labels();
        let editor_labels = Self::editor_labels(&i18n);
        let filter_placeholder = i18n.t("sqlite.tree.filter_placeholder");
        let where_placeholder = i18n.t("sqlite.table.where_placeholder");
        let edit_placeholder = i18n.t("sqlite.inspector.edit_placeholder");

        for session in self.sessions.values() {
            session.tree_filter_field.update(cx, |field, cx| {
                field.environment(tokens, filter_placeholder.clone(), cx);
            });
            session.inspector_edit_field.update(cx, |field, cx| {
                field.environment(tokens, edit_placeholder.clone(), cx);
            });
            for tab in &session.tabs {
                match &tab.kind {
                    InnerTabKind::Table(table) => {
                        table.where_field.update(cx, |field, cx| {
                            field.environment(tokens, where_placeholder.clone(), cx);
                        });
                        if let Some(draft) = &table.insert_draft {
                            for entry in &draft.fields {
                                let placeholder = insert_field_placeholder(entry);
                                entry.field.update(cx, |field, cx| {
                                    field.environment(tokens, placeholder, cx);
                                });
                            }
                        }
                        if let Some(ref result) = table.result {
                            let snap = result_set_to_snapshot(
                                result,
                                table
                                    .sort_column
                                    .as_deref()
                                    .map(|c| (c, table.sort_direction)),
                                Some(&table.pending_edits),
                                true,
                                i18n.t("sqlite.table.empty").into(),
                            );
                            table.data_grid.update(cx, |grid, cx| {
                                grid.update_definition(
                                    snap,
                                    tokens,
                                    mono_font.clone(),
                                    None,
                                    grid_labels.clone(),
                                    cx,
                                );
                            });
                        }
                        if let Some(ref structure) = table.structure {
                            let snap = structure_columns_snapshot(
                                structure,
                                i18n.t("sqlite.table.empty").into(),
                            );
                            table.structure_grid.update(cx, |grid, cx| {
                                grid.update_definition(
                                    snap,
                                    tokens,
                                    mono_font.clone(),
                                    None,
                                    grid_labels.clone(),
                                    cx,
                                );
                            });
                        }
                        table.ddl_editor.update(cx, |editor, cx| {
                            editor.set_context_menu_labels(editor_labels.clone());
                            editor.apply_runtime_settings(
                                &tokens,
                                mono_font.to_string(),
                                tokens.metrics.markdown_body_font_size
                                    * tokens.metrics.markdown_code_font_scale,
                                1.5,
                                true,
                                false,
                                cx,
                            );
                        });
                    }
                    InnerTabKind::Query(query) => {
                        query.editor.update(cx, |editor, cx| {
                            editor.set_context_menu_labels(editor_labels.clone());
                            editor.apply_runtime_settings(
                                &tokens,
                                mono_font.to_string(),
                                tokens.metrics.markdown_body_font_size
                                    * tokens.metrics.markdown_code_font_scale,
                                1.5,
                                true,
                                false,
                                cx,
                            );
                        });
                        if let Some(ref result) = query.result {
                            let snap = result_set_to_snapshot(
                                result,
                                None,
                                None,
                                false,
                                i18n.t("sqlite.table.empty").into(),
                            );
                            query.result_grid.update(cx, |grid, cx| {
                                grid.update_definition(
                                    snap,
                                    tokens,
                                    mono_font.clone(),
                                    None,
                                    grid_labels.clone(),
                                    cx,
                                );
                            });
                        }
                    }
                }
            }
        }
        cx.notify();
    }

    pub fn session(&self, tab_id: TabId) -> Option<&SqliteTabSession> {
        self.sessions.get(&tab_id)
    }

    pub fn has_unsaved_changes(&self) -> bool {
        self.sessions
            .values()
            .any(SqliteTabSession::has_unsaved_changes)
    }

    pub fn tab_has_unsaved_changes(&self, tab_id: TabId) -> bool {
        self.sessions
            .get(&tab_id)
            .is_some_and(SqliteTabSession::has_unsaved_changes)
    }

    pub fn open_tab_with_origin(
        &mut self,
        tab_id: TabId,
        path: PathBuf,
        display_name: Option<String>,
        mode: SqliteOpenMode,
        remote_source_label: Option<String>,
        opened: OpenedDatabase,
        cx: &mut Context<Self>,
    ) {
        let OpenedDatabase {
            worker,
            schema,
            pragma,
        } = opened;
        let display_name = display_name.unwrap_or_else(|| {
            path.file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("SQLite")
                .to_string()
        });

        let tokens = self.env.tokens;
        let filter_placeholder = self.env.i18n.t("sqlite.tree.filter_placeholder");
        let tree_filter_field = cx.new(|cx| LineField::new(tokens, filter_placeholder, false, cx));
        let tree_filter_sub = cx.subscribe(
            &tree_filter_field,
            move |this, field, event: &FieldEvent, cx| {
                if matches!(event, FieldEvent::Changed | FieldEvent::Submit) {
                    if !field.read(cx).text().is_empty() {
                        this.ensure_columns(tab_id, None, cx);
                    }
                    cx.notify();
                }
            },
        );

        let edit_placeholder = self.env.i18n.t("sqlite.inspector.edit_placeholder");
        let inspector_edit_field = cx.new(|cx| LineField::new(tokens, edit_placeholder, false, cx));
        let inspector_edit_sub = cx.subscribe(
            &inspector_edit_field,
            move |this, _field, event: &FieldEvent, cx| {
                if matches!(event, FieldEvent::Submit) {
                    this.stage_inspector_cell_edit(tab_id, false, cx);
                }
            },
        );

        let first_table = schema
            .tables
            .first()
            .map(|t| (t.name.clone(), false))
            .or_else(|| schema.views.first().map(|v| (v.name.clone(), true)));

        let session = SqliteTabSession {
            path,
            display_name,
            remote_source_label,
            worker,
            mode,
            transaction: false,
            busy: None,
            stopped: false,
            schema,
            columns_loaded: false,
            schema_epoch: 0,
            pending_expansions: Default::default(),
            pragma: Some(pragma),
            tree_visible: true,
            tree_filter_field,
            _tree_filter_sub: tree_filter_sub,
            expanded_groups: [true, false, false, false],
            expanded_tables: BTreeSet::new(),
            tabs: Vec::new(),
            active_inner_tab: None,
            next_inner_tab_id: 1,
            query_counter: 0,
            query_history: VecDeque::new(),
            inspector_open: false,
            inspector_format: InspectorFormat::Pretty,
            selected_cell: None,
            inspector_edit_field,
            _inspector_edit_sub: inspector_edit_sub,
            pragma_popover_open: false,
            pragma_feedback: None,
            export_menu_open: false,
            status_notice: None,
        };
        self.sessions.insert(tab_id, session);

        if let Some((name, is_view)) = first_table {
            self.open_table_tab(tab_id, name, is_view, cx);
        } else {
            self.open_query_tab(tab_id, None, cx);
        }
        cx.notify();
    }

    pub fn close_tab(&mut self, tab_id: TabId, cx: &mut Context<Self>) {
        self.sessions.remove(&tab_id);
        cx.notify();
    }

    pub fn request_open_path(
        &mut self,
        tab_id: TabId,
        path: PathBuf,
        display_name: Option<String>,
        mode: SqliteOpenMode,
        cx: &mut Context<Self>,
    ) {
        let _ = tab_id;
        cx.emit(SqliteHostRequest::OpenPath {
            path,
            display_name,
            mode,
        });
        cx.notify();
    }

    pub fn toggle_tree(&mut self, tab_id: TabId, cx: &mut Context<Self>) {
        if let Some(session) = self.sessions.get_mut(&tab_id) {
            session.tree_visible = !session.tree_visible;
            cx.notify();
        }
    }

    pub fn toggle_group(&mut self, tab_id: TabId, group_idx: usize, cx: &mut Context<Self>) {
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && let Some(slot) = session.expanded_groups.get_mut(group_idx)
        {
            *slot = !*slot;
            cx.notify();
        }
    }

    pub fn toggle_table_columns(&mut self, tab_id: TabId, table: &str, cx: &mut Context<Self>) {
        if let Some(session) = self.sessions.get_mut(&tab_id) {
            session.schema_epoch += 1;
            if session.expanded_tables.remove(table) {
                session.pending_expansions.remove(table);
            } else {
                session.expanded_tables.insert(table.to_string());
                session.pending_expansions.insert(table.to_string());
                self.load_expanded_columns(tab_id, cx);
            }
            cx.notify();
        }
    }

    pub fn toggle_pragma_popover(&mut self, tab_id: TabId, cx: &mut Context<Self>) {
        if let Some(session) = self.sessions.get_mut(&tab_id) {
            session.pragma_popover_open = !session.pragma_popover_open;
            session.export_menu_open = false;
            if session.pragma_popover_open && session.busy.is_none() {
                self.submit(
                    tab_id,
                    |db| db.pragma_info(),
                    |this, id, info, _| {
                        this.sessions.get_mut(&id).unwrap().pragma = Some(info);
                    },
                    cx,
                );
            }
            cx.notify();
        }
    }

    pub fn toggle_export_menu(&mut self, tab_id: TabId, cx: &mut Context<Self>) {
        if let Some(session) = self.sessions.get_mut(&tab_id) {
            session.export_menu_open = !session.export_menu_open;
            session.pragma_popover_open = false;
            cx.notify();
        }
    }

    pub fn open_table_tab(
        &mut self,
        tab_id: TabId,
        table_name: String,
        is_view: bool,
        cx: &mut Context<Self>,
    ) {
        if self.sessions.get(&tab_id).is_some_and(|s| s.busy.is_some()) {
            return;
        }
        let existing = self.sessions.get(&tab_id).and_then(|session| {
            session.tabs.iter().find_map(|tab| match &tab.kind {
                InnerTabKind::Table(table) if table.table_name == table_name => Some(tab.id),
                _ => None,
            })
        });
        if let Some(inner_id) = existing {
            self.select_inner_tab(tab_id, inner_id, cx);
            return;
        }

        let Some(inner_id) = self.sessions.get_mut(&tab_id).map(|session| {
            let id = session.next_inner_tab_id;
            session.next_inner_tab_id += 1;
            id
        }) else {
            return;
        };

        let tokens = self.env.tokens;
        let mono_font = self.env.mono_font.clone();
        let grid_labels = self.grid_labels();
        let empty_label: SharedString = self.env.i18n.t("sqlite.table.empty").into();
        let where_placeholder = self.env.i18n.t("sqlite.table.where_placeholder");
        let where_field = cx.new(|cx| LineField::new(tokens, where_placeholder, false, cx));
        let where_sub = cx.subscribe(&where_field, move |this, _field, event: &FieldEvent, cx| {
            if matches!(event, FieldEvent::Submit) {
                this.apply_table_where(tab_id, inner_id, cx);
            }
        });

        let empty_snap = Arc::new(oxideterm_gpui_datagrid::DataGridSnapshot {
            empty_label: empty_label.clone(),
            show_row_numbers: true,
            ..Default::default()
        });
        let data_grid = cx.new(|cx| {
            DataGridView::new(
                empty_snap.clone(),
                tokens,
                mono_font.clone(),
                None,
                grid_labels.clone(),
                cx,
            )
            .with_footer(false)
        });
        let data_grid_sub =
            cx.subscribe(&data_grid, move |this, _grid, event: &DataGridEvent, cx| {
                this.handle_table_grid_event(tab_id, inner_id, event, cx);
            });
        let structure_grid = cx.new(|cx| {
            DataGridView::new(empty_snap, tokens, mono_font.clone(), None, grid_labels, cx)
                .with_footer(false)
        });
        let ddl_editor = self.new_sql_editor(String::new(), true, cx);

        let inner_tab = InnerTab {
            id: inner_id,
            title: table_name.clone(),
            kind: InnerTabKind::Table(TableTabState {
                table_name,
                is_view,
                mode: TableViewMode::Data,
                structure_detail_tab: StructureDetailTab::Ddl,
                where_field,
                _where_sub: where_sub,
                applied_where: String::new(),
                sort_column: None,
                sort_direction: SqliteSortDirection::Asc,
                page_size: DEFAULT_PAGE_SIZE,
                page_index: 0,
                result: None,
                structure: None,
                data_grid,
                _data_grid_sub: data_grid_sub,
                structure_grid,
                ddl_editor,
                pending_edits: PendingEditBatch::default(),
                insert_draft: None,
                show_sql_preview: false,
                last_error: None,
            }),
        };

        if let Some(session) = self.sessions.get_mut(&tab_id) {
            session.tabs.push(inner_tab);
            session.selected_cell = None;
            session.active_inner_tab = Some(inner_id);
        }
        self.reload_table_tab(tab_id, inner_id, cx);
        cx.notify();
    }

    pub fn open_query_tab(
        &mut self,
        tab_id: TabId,
        initial_sql: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.sessions.get(&tab_id).is_some_and(|s| s.busy.is_some()) {
            return;
        }
        let Some((inner_id, title, default_sql)) = self.sessions.get_mut(&tab_id).map(|session| {
            let id = session.next_inner_tab_id;
            session.next_inner_tab_id += 1;
            session.query_counter += 1;
            let title = format!("Query {}", session.query_counter);
            let default_sql = initial_sql.unwrap_or_else(|| {
                if let Some(first) = session.schema.tables.first() {
                    format!(
                        "SELECT * FROM {} LIMIT 100;",
                        oxideterm_sqlite::quote_sqlite_ident(&first.name)
                    )
                } else {
                    "SELECT sqlite_version() AS version;".to_string()
                }
            });
            (id, title, default_sql)
        }) else {
            return;
        };

        let tokens = self.env.tokens;
        let mono_font = self.env.mono_font.clone();
        let grid_labels = self.grid_labels();
        let empty_snap = Arc::new(oxideterm_gpui_datagrid::DataGridSnapshot {
            empty_label: self.env.i18n.t("sqlite.query.empty_result").into(),
            show_row_numbers: true,
            ..Default::default()
        });
        let result_grid = cx.new(|cx| {
            DataGridView::new(empty_snap, tokens, mono_font, None, grid_labels, cx)
                .with_footer(false)
        });
        let result_grid_sub = cx.subscribe(
            &result_grid,
            move |this, _grid, event: &DataGridEvent, cx| {
                this.handle_query_grid_event(tab_id, inner_id, event, cx);
            },
        );
        let original = Arc::from(default_sql.as_str());
        let editor = self.new_sql_editor(default_sql, false, cx);
        let editor_observer = cx.observe(&editor, move |this, editor, cx| {
            if let Some(InnerTab {
                kind: InnerTabKind::Query(query),
                ..
            }) = this
                .sessions
                .get_mut(&tab_id)
                .and_then(|s| s.tabs.iter_mut().find(|t| t.id == inner_id))
            {
                let text = editor.read(cx).buffer().text_snapshot();
                let dirty = text.as_ref() != query.original.as_ref();
                let stale = query
                    .executed_text
                    .as_deref()
                    .is_some_and(|sql| sql != text.as_ref());
                if dirty != query.dirty {
                    query.dirty = dirty;
                    cx.notify();
                }
                if stale {
                    this.clear_query_result(tab_id, inner_id, cx);
                }
            }
            this.refresh_query_completion(tab_id, inner_id, false, cx);
        });

        let inner_tab = InnerTab {
            id: inner_id,
            title,
            kind: InnerTabKind::Query(QueryTabState {
                original,
                dirty: false,
                results: Vec::new(),
                result_index: 0,
                executed_text: None,
                editor,
                _editor_observer: editor_observer,
                completion: None,
                completion_index: 0,
                completion_location: None,
                result_mode: QueryResultViewMode::Result,
                result: None,
                result_grid,
                _result_grid_sub: result_grid_sub,
                explain_rows: Vec::new(),
                message: None,
                last_error: None,
                last_duration_ms: None,
                show_history: false,
            }),
        };

        if let Some(session) = self.sessions.get_mut(&tab_id) {
            session.tabs.push(inner_tab);
            session.selected_cell = None;
            session.active_inner_tab = Some(inner_id);
        }
        cx.notify();
    }

    pub fn select_inner_tab(&mut self, tab_id: TabId, inner_id: u64, cx: &mut Context<Self>) {
        if self.sessions.get(&tab_id).is_some_and(|s| s.busy.is_some()) {
            return;
        }
        if let Some(session) = self.sessions.get_mut(&tab_id) {
            session.selected_cell = None;
            session.active_inner_tab = Some(inner_id);
            session.export_menu_open = false;
            session.pragma_popover_open = false;
            session.status_notice = None;
            if session
                .active_tab()
                .is_some_and(|tab| matches!(&tab.kind,InnerTabKind::Table(t) if t.result.is_none()))
            {
                self.reload_table_tab(tab_id, inner_id, cx);
            }
            cx.notify();
        }
    }

    fn close_inner_tab(&mut self, tab_id: TabId, inner_id: u64, cx: &mut Context<Self>) {
        let Some(session) = self.sessions.get_mut(&tab_id) else {
            return;
        };
        if session.tabs.len() <= 1 {
            return;
        }
        if let Some(pos) = session.tabs.iter().position(|t| t.id == inner_id) {
            session.tabs.remove(pos);
            if session.active_inner_tab == Some(inner_id) {
                let next_idx = pos.saturating_sub(1);
                session.active_inner_tab = session.tabs.get(next_idx).map(|t| t.id);
            }
            if session
                .selected_cell
                .as_ref()
                .is_some_and(|c| c.inner_tab_id == inner_id)
            {
                session.selected_cell = None;
            }
            if let Some(active) = session.active_inner_tab {
                self.select_inner_tab(tab_id, active, cx);
            }
            cx.notify();
        }
    }

    pub fn set_table_mode(
        &mut self,
        tab_id: TabId,
        inner_id: u64,
        mode: TableViewMode,
        cx: &mut Context<Self>,
    ) {
        if self.sessions.get(&tab_id).is_some_and(|s| s.busy.is_some()) {
            return;
        }
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && let Some(InnerTab {
                kind: InnerTabKind::Table(table),
                ..
            }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            session.selected_cell = None;
            table.mode = mode;
            cx.notify();
        }
    }

    pub fn set_structure_detail_tab(
        &mut self,
        tab_id: TabId,
        inner_id: u64,
        tab: StructureDetailTab,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && let Some(InnerTab {
                kind: InnerTabKind::Table(table),
                ..
            }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            table.structure_detail_tab = tab;
            cx.notify();
        }
    }

    pub fn cycle_table_page_size(&mut self, tab_id: TabId, inner_id: u64, cx: &mut Context<Self>) {
        let next_size = self
            .sessions
            .get(&tab_id)
            .and_then(|s| s.tabs.iter().find(|t| t.id == inner_id))
            .and_then(|t| match &t.kind {
                InnerTabKind::Table(table) => {
                    let pos = PAGE_SIZE_OPTIONS
                        .iter()
                        .position(|&opt| opt == table.page_size)
                        .unwrap_or(0);
                    Some(PAGE_SIZE_OPTIONS[(pos + 1) % PAGE_SIZE_OPTIONS.len()])
                }
                _ => None,
            });
        if let Some(size) = next_size {
            self.set_table_page_size(tab_id, inner_id, size, cx);
        }
    }

    pub fn apply_table_where(&mut self, tab_id: TabId, inner_id: u64, cx: &mut Context<Self>) {
        if self.sessions.get(&tab_id).is_some_and(|s| s.busy.is_some()) {
            return;
        }
        let where_text = self
            .sessions
            .get(&tab_id)
            .and_then(|s| s.tabs.iter().find(|t| t.id == inner_id))
            .and_then(|t| match &t.kind {
                InnerTabKind::Table(table) => Some(table.where_field.read(cx).text().to_string()),
                _ => None,
            });
        let Some(where_text) = where_text else {
            return;
        };
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && let Some(InnerTab {
                kind: InnerTabKind::Table(table),
                ..
            }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            table.applied_where = where_text;
            table.page_index = 0;
        }
        self.reload_table_tab(tab_id, inner_id, cx);
    }

    pub fn clear_table_where(&mut self, tab_id: TabId, inner_id: u64, cx: &mut Context<Self>) {
        if self.sessions.get(&tab_id).is_some_and(|s| s.busy.is_some()) {
            return;
        }
        let field = self
            .sessions
            .get(&tab_id)
            .and_then(|s| s.tabs.iter().find(|t| t.id == inner_id))
            .and_then(|t| match &t.kind {
                InnerTabKind::Table(table) => Some(table.where_field.clone()),
                _ => None,
            });
        if let Some(field) = field {
            field.update(cx, |f, cx| f.sync_value("", cx));
        }
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && let Some(InnerTab {
                kind: InnerTabKind::Table(table),
                ..
            }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            table.applied_where.clear();
            table.page_index = 0;
        }
        self.reload_table_tab(tab_id, inner_id, cx);
    }

    pub fn set_table_page_size(
        &mut self,
        tab_id: TabId,
        inner_id: u64,
        size: usize,
        cx: &mut Context<Self>,
    ) {
        if self.sessions.get(&tab_id).is_some_and(|s| s.busy.is_some()) {
            return;
        }
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && let Some(InnerTab {
                kind: InnerTabKind::Table(table),
                ..
            }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            table.page_size = size;
            table.page_index = 0;
        }
        self.reload_table_tab(tab_id, inner_id, cx);
    }

    pub fn step_table_page(
        &mut self,
        tab_id: TabId,
        inner_id: u64,
        delta: isize,
        cx: &mut Context<Self>,
    ) {
        if self.sessions.get(&tab_id).is_some_and(|s| s.busy.is_some()) {
            return;
        }
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && let Some(InnerTab {
                kind: InnerTabKind::Table(table),
                ..
            }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            let total = table
                .result
                .as_ref()
                .and_then(|r| r.total_rows)
                .unwrap_or(0) as usize;
            let max_page = total.saturating_sub(1) / table.page_size.max(1);
            let next = (table.page_index as isize + delta).clamp(0, max_page as isize) as usize;
            if next == table.page_index {
                return;
            }
            table.page_index = next;
        }
        self.reload_table_tab(tab_id, inner_id, cx);
    }

    pub fn set_query_result_mode(
        &mut self,
        tab_id: TabId,
        inner_id: u64,
        mode: QueryResultViewMode,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && let Some(InnerTab {
                kind: InnerTabKind::Query(query),
                ..
            }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            session.selected_cell = None;
            query.result_mode = mode;
            cx.notify();
        }
    }

    pub fn toggle_query_history(&mut self, tab_id: TabId, inner_id: u64, cx: &mut Context<Self>) {
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && let Some(InnerTab {
                kind: InnerTabKind::Query(query),
                ..
            }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            query.show_history = !query.show_history;
            cx.notify();
        }
    }

    pub fn load_query_sql(
        &mut self,
        tab_id: TabId,
        inner_id: u64,
        sql: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && let Some(InnerTab {
                kind: InnerTabKind::Query(query),
                ..
            }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            query.show_history = false;
            query.completion = None;
            query.completion_index = 0;
            query.editor.update(cx, |editor, cx| {
                editor.replace_text_external(sql, cx);
            });
            cx.notify();
        }
    }

    pub fn refresh_query_completion(
        &mut self,
        tab_id: TabId,
        inner_id: u64,
        explicit: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.sessions.get_mut(&tab_id) else {
            return;
        };
        let Some(InnerTab {
            kind: InnerTabKind::Query(query),
            ..
        }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        else {
            return;
        };
        let editor = query.editor.read(cx);
        let cursor = editor.cursor().selection().head.0;
        let stamp = (editor.buffer().version(), cursor, session.schema_epoch);
        if !explicit && query.completion_location == Some(stamp) {
            return;
        }
        let text = editor.buffer().text_snapshot();
        let needs_columns = explicit
            || text
                .as_bytes()
                .get(..cursor)
                .and_then(|b| b.last())
                .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(*b, b'_' | b'.' | b'$'));
        let next = complete_sql(&text, cursor, &session.schema, explicit, 12);
        query.completion_location = Some(stamp);
        let changed = query.completion != next;
        query.completion = next;
        query.completion_index = 0;
        if changed || explicit {
            cx.notify();
        }
        if needs_columns {
            self.ensure_columns(tab_id, Some((inner_id, explicit)), cx);
        }
    }

    pub fn dismiss_query_completion(
        &mut self,
        tab_id: TabId,
        inner_id: u64,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && let Some(InnerTab {
                kind: InnerTabKind::Query(query),
                ..
            }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
            && query.completion.is_some()
        {
            query.completion = None;
            query.completion_index = 0;
            cx.notify();
        }
    }

    pub fn move_query_completion(
        &mut self,
        tab_id: TabId,
        inner_id: u64,
        delta: isize,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && let Some(InnerTab {
                kind: InnerTabKind::Query(query),
                ..
            }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
            && let Some(completion) = &query.completion
            && !completion.items.is_empty()
        {
            let len = completion.items.len() as isize;
            query.completion_index =
                (query.completion_index as isize + delta).rem_euclid(len) as usize;
            cx.notify();
        }
    }

    pub fn accept_query_completion(
        &mut self,
        tab_id: TabId,
        inner_id: u64,
        index_override: Option<usize>,
        cx: &mut Context<Self>,
    ) -> bool {
        let choice = self
            .sessions
            .get_mut(&tab_id)
            .and_then(|s| s.tabs.iter_mut().find(|t| t.id == inner_id))
            .and_then(|t| match &mut t.kind {
                InnerTabKind::Query(query) => {
                    let completion = query.completion.take()?;
                    let idx = index_override.unwrap_or(query.completion_index);
                    query.completion_index = 0;
                    let item = completion.items.get(idx)?.clone();
                    Some((
                        query.editor.clone(),
                        completion.replace_start,
                        completion.replace_end,
                        item.insert_text,
                    ))
                }
                _ => None,
            });
        let Some((editor, start, end, insert_text)) = choice else {
            return false;
        };
        editor.update(cx, |ed, cx| {
            ed.replace_range_external(start, end, insert_text, cx);
        });
        cx.notify();
        true
    }

    pub fn toggle_insert_row_form(&mut self, tab_id: TabId, inner_id: u64, cx: &mut Context<Self>) {
        if self.sessions.get(&tab_id).is_some_and(|s| s.busy.is_some()) {
            return;
        }
        let tokens = self.env.tokens;
        let columns = self
            .sessions
            .get(&tab_id)
            .filter(|s| s.mode() == SqliteOpenMode::ReadWrite)
            .and_then(|s| s.tabs.iter().find(|t| t.id == inner_id))
            .and_then(|t| match &t.kind {
                InnerTabKind::Table(table) if !table.is_view => {
                    if table.insert_draft.is_some() {
                        Some(None)
                    } else {
                        table.structure.as_ref().map(|st| Some(st.columns.clone()))
                    }
                }
                _ => None,
            });
        let Some(columns_opt) = columns else {
            return;
        };
        let draft = columns_opt.map(|cols| {
            let fields = cols
                .into_iter()
                .filter(|c| !c.generated)
                .map(|col| {
                    let entry = InsertRowField {
                        mode: InsertMode::Auto,
                        column_name: col.name,
                        data_type: col.data_type,
                        not_null: col.not_null,
                        primary_key: col.primary_key > 0,
                        default_value: col.default_value,
                        field: cx.new(|cx| LineField::new(tokens, String::new(), false, cx)),
                    };
                    let placeholder = insert_field_placeholder(&entry);
                    entry.field.update(cx, |f, cx| {
                        f.environment(tokens, placeholder, cx);
                    });
                    entry
                })
                .collect();
            InsertRowDraft { fields }
        });
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && let Some(InnerTab {
                kind: InnerTabKind::Table(table),
                ..
            }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            table.insert_draft = draft;
            cx.notify();
        }
    }

    pub fn cycle_insert_mode(&mut self, id: TabId, inner: u64, col: usize, cx: &mut Context<Self>) {
        if let Some(InnerTab {
            kind: InnerTabKind::Table(table),
            ..
        }) = self
            .sessions
            .get_mut(&id)
            .and_then(|s| s.tabs.iter_mut().find(|t| t.id == inner))
            && let Some(field) = table
                .insert_draft
                .as_mut()
                .and_then(|d| d.fields.get_mut(col))
        {
            field.mode = field.mode.next();
            cx.notify();
        }
    }

    pub fn stage_insert_row(&mut self, tab_id: TabId, inner_id: u64, cx: &mut Context<Self>) {
        if self.sessions.get(&tab_id).is_some_and(|s| s.busy.is_some()) {
            return;
        }
        let collected = self
            .sessions
            .get(&tab_id)
            .filter(|s| s.mode() == SqliteOpenMode::ReadWrite)
            .and_then(|s| s.tabs.iter().find(|t| t.id == inner_id))
            .and_then(|t| match &t.kind {
                InnerTabKind::Table(table) => table.insert_draft.as_ref().map(|draft| {
                    draft
                        .fields
                        .iter()
                        .map(|f| {
                            (
                                f.column_name.clone(),
                                f.data_type.clone(),
                                f.mode,
                                f.field.read(cx).text().to_string(),
                            )
                        })
                        .collect::<Vec<_>>()
                }),
                _ => None,
            });
        let Some(entries) = collected else {
            return;
        };

        let mut cols = Vec::new();
        let mut vals = Vec::new();
        for (name, data_type, mode, raw) in entries {
            match mode {
                InsertMode::Default => continue,
                InsertMode::Auto if raw.is_empty() => continue,
                InsertMode::Null => vals.push(SqliteValue::Null),
                _ if data_type.eq_ignore_ascii_case("blob") => {
                    let Some(bytes) = decode_hex(&raw) else {
                        if let Some(s) = self.sessions.get_mut(&tab_id) {
                            s.status_notice = Some((self.env.i18n.t("sqlite.work.hex"), true));
                        }
                        cx.notify();
                        return;
                    };
                    vals.push(SqliteValue::Blob(bytes));
                }
                _ => vals.push(parse_edited_value(&raw, Some(&data_type))),
            }
            cols.push(name);
        }
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && let Some(InnerTab {
                kind: InnerTabKind::Table(table),
                ..
            }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
            && let Some(structure) = &table.structure
        {
            table
                .pending_edits
                .stage_insert(cols, vals, structure.schema_version);
            table.insert_draft = None;
            table.last_error = None;
            cx.notify();
        }
    }

    pub fn toggle_inspector(&mut self, tab_id: TabId, cx: &mut Context<Self>) {
        if let Some(session) = self.sessions.get_mut(&tab_id) {
            session.inspector_open = !session.inspector_open;
            cx.notify();
        }
    }

    pub fn set_inspector_format(
        &mut self,
        tab_id: TabId,
        format: InspectorFormat,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.sessions.get_mut(&tab_id) {
            session.inspector_format = format;
            cx.notify();
        }
    }

    pub fn copy_inspector_value(&mut self, tab_id: TabId, cx: &mut Context<Self>) {
        let Some(session) = self.sessions.get(&tab_id) else {
            return;
        };
        let Some(sel) = &session.selected_cell else {
            return;
        };
        if matches!(sel.value, SqliteValue::Deferred { .. }) {
            cx.emit(SqliteHostRequest::Notify {
                message: self.env.i18n.t("sqlite.work.limit"),
                is_error: true,
            });
            return;
        }
        let text = match session.inspector_format {
            InspectorFormat::Pretty => oxideterm_sqlite::format_value_pretty_json(&sel.value),
            InspectorFormat::Raw => sel.value.display_raw(),
            InspectorFormat::Hex => oxideterm_sqlite::format_value_hex(&sel.value),
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        cx.emit(SqliteHostRequest::Notify {
            message: self.env.i18n.t("sqlite.notify.copied"),
            is_error: false,
        });
    }

    pub fn copy_ddl(&mut self, tab_id: TabId, inner_id: u64, cx: &mut Context<Self>) {
        let ddl = self
            .sessions
            .get(&tab_id)
            .and_then(|s| s.tabs.iter().find(|t| t.id == inner_id))
            .and_then(|t| match &t.kind {
                InnerTabKind::Table(table) => table.structure.as_ref().map(|s| s.ddl.clone()),
                _ => None,
            });
        if let Some(ddl) = ddl {
            cx.write_to_clipboard(ClipboardItem::new_string(ddl));
            cx.emit(SqliteHostRequest::Notify {
                message: self.env.i18n.t("sqlite.notify.ddl_copied"),
                is_error: false,
            });
        }
    }

    pub fn stage_inspector_cell_edit(
        &mut self,
        tab_id: TabId,
        set_null: bool,
        cx: &mut Context<Self>,
    ) {
        if self.sessions.get(&tab_id).is_some_and(|s| s.busy.is_some()) {
            return;
        }
        let edit_text = self
            .sessions
            .get(&tab_id)
            .map(|s| s.inspector_edit_field.read(cx).text().to_string())
            .unwrap_or_default();
        let Some(session) = self.sessions.get_mut(&tab_id) else {
            return;
        };
        if session.mode() != SqliteOpenMode::ReadWrite {
            return;
        }
        let Some(sel) = session.selected_cell.as_ref() else {
            return;
        };
        if !sel.editable || session.active_inner_tab != Some(sel.inner_tab_id) {
            return;
        }
        let Some(identity) = sel.identity.clone() else {
            return;
        };
        let new_value = if set_null {
            SqliteValue::Null
        } else {
            match &sel.value {
                SqliteValue::Blob(bytes) if bytes.len() > MAX_INLINE_HEX_EDIT_BYTES => return,
                SqliteValue::Blob(_) => {
                    let Some(bytes) = decode_hex(&edit_text) else {
                        session.status_notice = Some((self.env.i18n.t("sqlite.work.hex"), true));
                        cx.notify();
                        return;
                    };
                    SqliteValue::Blob(bytes)
                }
                SqliteValue::Integer(_) => parse_edited_value(&edit_text, Some("INTEGER")),
                SqliteValue::Real(_) => parse_edited_value(&edit_text, Some("REAL")),
                SqliteValue::Text(_) => SqliteValue::Text(edit_text),
                SqliteValue::Null
                    if sel
                        .column_type
                        .as_deref()
                        .is_some_and(|t| t.eq_ignore_ascii_case("blob")) =>
                {
                    let Some(bytes) = decode_hex(&edit_text) else {
                        session.status_notice = Some((self.env.i18n.t("sqlite.work.hex"), true));
                        cx.notify();
                        return;
                    };
                    SqliteValue::Blob(bytes)
                }
                SqliteValue::Null => parse_edited_value(&edit_text, sel.column_type.as_deref()),
                SqliteValue::Deferred { .. } => return,
            }
        };
        let inner_id = sel.inner_tab_id;
        if let Some(InnerTab {
            kind: InnerTabKind::Table(table),
            ..
        }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            table.pending_edits.stage_cell_update(
                identity,
                sel.column_name.clone(),
                new_value.clone(),
            );
            if let Some(sel_mut) = session.selected_cell.as_mut() {
                sel_mut.formatted.get_mut().take();
                sel_mut.value = new_value;
            }
            self.refresh_table_grid_snapshot(tab_id, inner_id, cx);
        }
    }

    pub fn toggle_delete_selected_row(
        &mut self,
        tab_id: TabId,
        inner_id: u64,
        cx: &mut Context<Self>,
    ) {
        if self.sessions.get(&tab_id).is_some_and(|s| s.busy.is_some()) {
            return;
        }
        let Some(session) = self.sessions.get_mut(&tab_id) else {
            return;
        };
        if session.mode() != SqliteOpenMode::ReadWrite {
            return;
        }
        let rowid = session
            .selected_cell
            .as_ref()
            .filter(|sel| sel.inner_tab_id == inner_id)
            .filter(|sel| sel.editable && session.active_inner_tab == Some(inner_id))
            .and_then(|sel| sel.identity.clone());
        let Some(rowid) = rowid else {
            return;
        };
        if let Some(InnerTab {
            kind: InnerTabKind::Table(table),
            ..
        }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            table.pending_edits.toggle_delete_row(rowid);
            self.refresh_table_grid_snapshot(tab_id, inner_id, cx);
        }
    }

    pub fn toggle_sql_preview(&mut self, tab_id: TabId, inner_id: u64, cx: &mut Context<Self>) {
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && let Some(InnerTab {
                kind: InnerTabKind::Table(table),
                ..
            }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            table.show_sql_preview = !table.show_sql_preview;
            cx.notify();
        }
    }

    pub fn discard_pending_edits(&mut self, tab_id: TabId, inner_id: u64, cx: &mut Context<Self>) {
        if self.sessions.get(&tab_id).is_some_and(|s| s.busy.is_some()) {
            return;
        }
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && let Some(InnerTab {
                kind: InnerTabKind::Table(table),
                ..
            }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            session.selected_cell = None;
            table.pending_edits.clear();
            table.show_sql_preview = false;
            self.refresh_table_grid_snapshot(tab_id, inner_id, cx);
        }
    }

    pub(super) fn refresh_table_grid_snapshot(
        &mut self,
        tab_id: TabId,
        inner_id: u64,
        cx: &mut Context<Self>,
    ) {
        let tokens = self.env.tokens;
        let mono_font = self.env.mono_font.clone();
        let grid_labels = self.grid_labels();
        let empty_label: SharedString = self.env.i18n.t("sqlite.table.empty").into();
        if let Some(session) = self.sessions.get(&tab_id)
            && let Some(InnerTab {
                kind: InnerTabKind::Table(table),
                ..
            }) = session.tabs.iter().find(|t| t.id == inner_id)
            && let Some(result) = &table.result
        {
            let snap = result_set_to_snapshot(
                result,
                table
                    .sort_column
                    .as_deref()
                    .map(|c| (c, table.sort_direction)),
                Some(&table.pending_edits),
                true,
                empty_label,
            );
            table.data_grid.update(cx, |grid, cx| {
                grid.update_definition(snap, tokens, mono_font, None, grid_labels, cx);
            });
        }
        cx.notify();
    }

    fn handle_table_grid_event(
        &mut self,
        tab_id: TabId,
        inner_id: u64,
        event: &DataGridEvent,
        cx: &mut Context<Self>,
    ) {
        if self.sessions.get(&tab_id).is_some_and(|s| s.busy.is_some()) {
            return;
        }
        match event {
            DataGridEvent::SortChanged(sort) => {
                if let Some(session) = self.sessions.get_mut(&tab_id)
                    && let Some(InnerTab {
                        kind: InnerTabKind::Table(table),
                        ..
                    }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
                {
                    if let Some(sort) = sort {
                        table.sort_column = Some(sort.column.to_string());
                        table.sort_direction = match sort.direction {
                            DataGridSortDirection::Asc => SqliteSortDirection::Asc,
                            DataGridSortDirection::Desc => SqliteSortDirection::Desc,
                        };
                    } else {
                        table.sort_column = None;
                    }
                    table.page_index = 0;
                }
                self.reload_table_tab(tab_id, inner_id, cx);
            }
            DataGridEvent::CellSelected { row, col } => {
                self.select_cell_from_table(tab_id, inner_id, *row, *col, false, cx);
            }
            DataGridEvent::CellActivated { row, col, .. } => {
                self.select_cell_from_table(tab_id, inner_id, *row, *col, true, cx);
            }
            DataGridEvent::RowSelected { .. } => {}
        }
    }

    fn handle_query_grid_event(
        &mut self,
        tab_id: TabId,
        inner_id: u64,
        event: &DataGridEvent,
        cx: &mut Context<Self>,
    ) {
        if self.sessions.get(&tab_id).is_some_and(|s| s.busy.is_some()) {
            return;
        }
        match event {
            DataGridEvent::CellSelected { row, col } => {
                self.select_cell_from_query(tab_id, inner_id, *row, *col, false, cx);
            }
            DataGridEvent::CellActivated { row, col, .. } => {
                self.select_cell_from_query(tab_id, inner_id, *row, *col, true, cx);
            }
            _ => {}
        }
    }

    fn select_cell_from_table(
        &mut self,
        tab_id: TabId,
        inner_id: u64,
        row: usize,
        col: usize,
        force_open: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.sessions.get_mut(&tab_id) else {
            return;
        };
        let is_rw = session.mode() == SqliteOpenMode::ReadWrite;
        let selected = session
            .tabs
            .iter()
            .find(|t| t.id == inner_id)
            .and_then(|t| match &t.kind {
                InnerTabKind::Table(table) => {
                    let result = table.result.as_ref()?;
                    let raw_value = result.rows.get(row)?.get(col)?;
                    let column_name = result.columns.get(col)?.clone();
                    let column_type = result.column_types.get(col).cloned().flatten();
                    let identity = result.identities.get(row).cloned().flatten();
                    let value = identity
                        .as_deref()
                        .and_then(|id| table.pending_edits.update_for(id, &column_name))
                        .unwrap_or(raw_value)
                        .clone();
                    let editable = is_rw
                        && !table.is_view
                        && identity
                            .as_ref()
                            .is_some_and(|key| key.editable(&column_name));
                    Some(SelectedCellInfo {
                        formatted: Default::default(),
                        inner_tab_id: inner_id,
                        row_index: row,
                        col_index: col,
                        identity,
                        column_name,
                        column_type,
                        editable,
                        value,
                    })
                }
                _ => None,
            });
        if let Some(info) = selected {
            if matches!(info.value, SqliteValue::Deferred { .. })
                && let Some(identity) = info.identity.clone()
            {
                session.selected_cell = Some(info);
                session.inspector_open = true;
                self.submit(
                    tab_id,
                    move |db| db.read_cell(&identity, col),
                    move |this, id, value, cx| {
                        let raw_text = inspector_edit_text(&value);
                        let edit_field = this.sessions.get_mut(&id).and_then(|s| {
                            let sel = s.selected_cell.as_mut()?;
                            if (sel.inner_tab_id, sel.row_index, sel.col_index)
                                == (inner_id, row, col)
                            {
                                sel.formatted.get_mut().take();
                                sel.value = value;
                                Some(s.inspector_edit_field.clone())
                            } else {
                                None
                            }
                        });
                        if let Some(field) = edit_field {
                            field.update(cx, |field, cx| field.sync_value(&raw_text, cx));
                        }
                    },
                    cx,
                );
                return;
            }
            let auto_open = force_open
                || matches!(info.value, SqliteValue::Blob(_))
                || matches!(&info.value, SqliteValue::Text(s) if s.len() > 80 || oxideterm_sqlite::looks_like_json(s));
            if auto_open {
                session.inspector_open = true;
            }
            let raw_text = inspector_edit_text(&info.value);
            let edit_field = session.inspector_edit_field.clone();
            session.selected_cell = Some(info);
            edit_field.update(cx, |field, cx| field.sync_value(&raw_text, cx));
            cx.notify();
        }
    }

    fn select_cell_from_query(
        &mut self,
        tab_id: TabId,
        inner_id: u64,
        row: usize,
        col: usize,
        force_open: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.sessions.get_mut(&tab_id) else {
            return;
        };
        let selected = session
            .tabs
            .iter()
            .find(|t| t.id == inner_id)
            .and_then(|t| match &t.kind {
                InnerTabKind::Query(query) => {
                    let result = query.result.as_ref()?;
                    let value = result.rows.get(row)?.get(col)?.clone();
                    let column_name = result.columns.get(col)?.clone();
                    let column_type = result.column_types.get(col).cloned().flatten();
                    Some(SelectedCellInfo {
                        formatted: Default::default(),
                        inner_tab_id: inner_id,
                        row_index: row,
                        col_index: col,
                        identity: None,
                        column_name,
                        column_type,
                        editable: false,
                        value,
                    })
                }
                _ => None,
            });
        if let Some(info) = selected {
            if force_open {
                session.inspector_open = true;
            }
            session.selected_cell = Some(info);
            cx.notify();
        }
    }

    fn new_sql_editor(
        &self,
        initial: String,
        read_only: bool,
        cx: &mut Context<Self>,
    ) -> Entity<TextEditorView> {
        let tokens = self.env.tokens;
        let has_background = self.env.has_background;
        let mono_font = self.env.mono_font.to_string();
        let labels = Self::editor_labels(&self.env.i18n);
        cx.new(|cx| {
            let mut editor = TextEditorView::new_verbatim(initial, &tokens, cx);
            editor.set_presentation(EditorPresentation::Document, cx);
            editor.set_border_visible(false);
            editor.set_context_menu_labels(labels);
            editor.set_read_only(read_only);
            editor.set_language(Some(LanguageId::Sql), cx);
            editor.apply_runtime_settings(
                &tokens,
                mono_font,
                tokens.metrics.markdown_body_font_size * tokens.metrics.markdown_code_font_scale,
                1.5,
                true,
                has_background,
                cx,
            );
            editor
        })
    }

    fn grid_labels(&self) -> DataGridLabels {
        DataGridLabels {
            counts: self.env.i18n.t("sqlite.grid.counts").into(),
            selected: self.env.i18n.t("sqlite.grid.selected").into(),
        }
    }

    fn editor_labels(i18n: &I18n) -> EditorContextMenuLabels {
        EditorContextMenuLabels {
            copy: i18n.t("menu.copy"),
            cut: i18n.t("fileManager.cut"),
            paste: i18n.t("menu.paste"),
            select_all: i18n.t("fileManager.selectAll"),
        }
    }
}

fn insert_field_placeholder(field: &InsertRowField) -> String {
    if field.primary_key && field.data_type.to_ascii_uppercase().contains("INT") {
        "AUTO".to_string()
    } else if let Some(default) = &field.default_value {
        format!("DEFAULT {default}")
    } else if !field.not_null {
        "NULL".to_string()
    } else if !field.data_type.is_empty() {
        field.data_type.clone()
    } else {
        "TEXT".to_string()
    }
}

fn inspector_edit_text(value: &SqliteValue) -> String {
    match value {
        SqliteValue::Blob(bytes) if bytes.len() > MAX_INLINE_HEX_EDIT_BYTES => String::new(),
        SqliteValue::Blob(bytes) => bytes.iter().map(|byte| format!("{byte:02X}")).collect(),
        SqliteValue::Null | SqliteValue::Deferred { .. } => String::new(),
        other => other.display_raw(),
    }
}

fn decode_hex(input: &str) -> Option<Vec<u8>> {
    let trimmed = input.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if !hex.is_ascii() || !hex.len().is_multiple_of(2) {
        return None;
    }
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect()
}

fn parse_edited_value(input: &str, col_type: Option<&str>) -> SqliteValue {
    let decl = col_type.unwrap_or("").to_ascii_uppercase();
    if decl.contains("INT")
        && let Ok(n) = input.trim().parse::<i64>()
    {
        return SqliteValue::Integer(n);
    }
    if (decl.contains("REAL") || decl.contains("FLOA") || decl.contains("DOUB"))
        && let Ok(f) = input.trim().parse::<f64>()
        && f.is_finite()
    {
        return SqliteValue::Real(f);
    }
    SqliteValue::Text(input.to_string())
}
