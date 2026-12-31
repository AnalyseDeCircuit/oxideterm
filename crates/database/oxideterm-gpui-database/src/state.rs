// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

mod backend_jobs;
mod dba;
mod grid_copy;
mod jobs;
use crate::backend::{self, BackendSession, Connection};
use crate::convert::{foreign_key_target, result_set_to_snapshot, structure_columns_snapshot};
use crate::session::*;
use anyhow::Result;
use gpui::{
    AppContext, ClipboardItem, Context, Entity, EventEmitter, Focusable, Pixels, Point,
    SharedString, Window,
};
use oxideterm_editor_syntax::LanguageId;
use oxideterm_gpui_datagrid::{DataGridEvent, DataGridLabels, DataGridSortDirection, DataGridView};
use oxideterm_gpui_editor::{
    EditorContextMenuLabels, EditorPresentation, TextEditorView,
    line_edit::{FieldEvent, LineField},
};
use oxideterm_i18n::I18n;
use oxideterm_sqlite::{
    ExportFormat, ExportSource, FilterCombinator, FilterOp, OpenedDatabase, PendingEditBatch,
    SqlSnippet, SqlSnippetStore, SqliteDatabase, SqliteOpenMode, SqliteSortDirection,
    SqliteTableBrowseRequest, SqliteTableStructure, SqliteValue, WhereFilterRule, complete_sql,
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
    PickCompareDbFile {
        tab_id: TabId,
    },
    SaveTextFile {
        tab_id: TabId,
        suggested_name: String,
        content: String,
    },
    SaveQueryFile {
        tab_id: TabId,
        inner_id: u64,
        path: Option<PathBuf>,
        suggested_name: String,
        content: String,
    },
    OpenQueryFile {
        tab_id: TabId,
    },
    ExportChartPng {
        tab_id: TabId,
        suggested_name: String,
        data: oxideterm_sqlite::ChartSeriesData,
        config: oxideterm_sqlite::ChartConfig,
    },
    PickImportFile {
        tab_id: TabId,
        default_table: Option<String>,
    },
    PickRestoreSqlFile {
        tab_id: TabId,
    },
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

#[derive(Clone, Copy)]
pub(crate) enum Popover {
    Tools,
    Pragma,
    Snippets,
    Columns(u64),
    History(u64),
    Completion(u64),
}

pub struct SqliteWorkbenchEntity {
    pub(crate) snippet_store: SqlSnippetStore,
    pub(crate) sessions: HashMap<TabId, SqliteTabSession>,
    pub(crate) env: SqliteWorkspaceEnvironment,
}

impl EventEmitter<SqliteHostRequest> for SqliteWorkbenchEntity {}

impl SqliteWorkbenchEntity {
    pub fn new(env: SqliteWorkspaceEnvironment) -> Self {
        Self {
            sessions: HashMap::new(),
            snippet_store: SqlSnippetStore::in_memory(),
            env,
        }
    }

    pub fn with_snippet_store(mut self, store: SqlSnippetStore) -> Self {
        self.snippet_store = store;
        self
    }

    pub fn snippets(&self) -> &[SqlSnippet] {
        self.snippet_store.entries()
    }

    fn new_field(&self, key: &str, value: &str, cx: &mut Context<Self>) -> Entity<LineField> {
        cx.new(|cx| {
            let mut field = LineField::new(self.env.tokens, self.env.i18n.t(key), false, cx);
            field.sync_value(value, cx);
            field
        })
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
        let tokens = self.env.tokens;
        let mono_font = self.env.mono_font.clone();
        let i18n = self.env.i18n.clone();
        let grid_labels = self.grid_labels();
        let editor_labels = Self::editor_labels(&i18n);
        let filter_placeholder = i18n.t("sqlite.tree.filter_placeholder");
        let where_placeholder = i18n.t("sqlite.table.where_placeholder");
        let edit_placeholder = i18n.t("sqlite.inspector.edit_placeholder");

        for session in self.sessions.values_mut() {
            let can_edit = session.can_edit();
            let mut sync = |field: &Entity<LineField>, key: &str| {
                field.update(cx, |f, cx| f.environment(tokens, i18n.t(key), cx));
            };
            sync(&session.snippet_title_field, "sqlite.snippets.name");
            if let Some(search) = &session.global_search_modal {
                sync(&search.query_field, "sqlite.search.placeholder");
            }
            if let Some(mock) = &session.mock_modal {
                sync(&mock.row_count_field, "sqlite.mock.rows");
                sync(&mock.seed_field, "sqlite.mock.seed");
            }
            if let Some(import) = &session.import_modal {
                sync(&import.table_field, "sqlite.ddl.table_name");
            }
            if let Some(prompt) = &session.pending_param_prompt {
                for field in &prompt.params {
                    sync(field, "sqlite.params.value");
                }
            }
            if let Some(d) = &session.ddl_dialog {
                sync(&d.primary_name_field, d.kind.name_key());
                sync(&d.secondary_field, "sqlite.table.where_placeholder");
                for col in &d.columns {
                    sync(&col.name_field, "sqlite.ddl.column_name");
                    sync(&col.type_field, "sqlite.ddl.type");
                    sync(&col.default_field, "sqlite.ddl.default");
                    sync(&col.check_field, "sqlite.ddl.check");
                }
                for check in &d.table_checks {
                    sync(check, "sqlite.ddl.check");
                }
                d.select_sql_field.update(cx, |editor, cx| {
                    editor.set_context_menu_labels(editor_labels.clone());
                    editor.apply_runtime_settings(
                        &tokens,
                        mono_font.to_string(),
                        tokens.metrics.markdown_body_font_size
                            * tokens.metrics.markdown_code_font_scale,
                        1.5,
                        true,
                        self.env.has_background,
                        cx,
                    );
                });
            }
            session.tree_filter_field.update(cx, |field, cx| {
                field.environment(tokens, filter_placeholder.clone(), cx);
            });
            session.inspector_edit_field.update(cx, |field, cx| {
                field.environment(tokens, edit_placeholder.clone(), cx);
            });
            for tab in &mut session.tabs {
                match &tab.kind {
                    InnerTabKind::ErDiagram(_) => tab.title = i18n.t("sqlite.er.title"),
                    InnerTabKind::Overview(_) => tab.title = i18n.t("sqlite.overview.title"),
                    InnerTabKind::Table(table) => {
                        for rule in &table.filter_rules {
                            rule.value_field.update(cx, |f, cx| {
                                f.environment(tokens, i18n.t("sqlite.filter.value"), cx)
                            });
                        }
                        table.column_search.update(cx, |f, cx| {
                            f.environment(tokens, i18n.t("sqlite.grid.search_columns"), cx)
                        });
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
                                Some(table),
                                true,
                                table.structure.as_deref(),
                                can_edit && !table.is_view,
                                i18n.t("sqlite.table.empty").into(),
                            );
                            table.data_grid.update(cx, |grid, cx| {
                                grid.refresh_rows(
                                    snap,
                                    tokens,
                                    mono_font.clone(),
                                    grid_labels.clone(),
                                    cx,
                                );
                            });
                        } else {
                            let empty_snap = Arc::new(oxideterm_gpui_datagrid::DataGridSnapshot {
                                empty_label: i18n.t("sqlite.table.empty").into(),
                                show_row_numbers: true,
                                ..Default::default()
                            });
                            table.data_grid.update(cx, |grid, cx| {
                                grid.refresh_rows(
                                    empty_snap,
                                    tokens,
                                    mono_font.clone(),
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
                                grid.refresh_rows(
                                    snap,
                                    tokens,
                                    mono_font.clone(),
                                    grid_labels.clone(),
                                    cx,
                                );
                            });
                        } else {
                            let empty_snap = Arc::new(oxideterm_gpui_datagrid::DataGridSnapshot {
                                empty_label: i18n.t("sqlite.table.empty").into(),
                                show_row_numbers: true,
                                ..Default::default()
                            });
                            table.structure_grid.update(cx, |grid, cx| {
                                grid.refresh_rows(
                                    empty_snap,
                                    tokens,
                                    mono_font.clone(),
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
                                None,
                                false,
                                i18n.t("sqlite.table.empty").into(),
                            );
                            query.result_grid.update(cx, |grid, cx| {
                                grid.refresh_rows(
                                    snap,
                                    tokens,
                                    mono_font.clone(),
                                    grid_labels.clone(),
                                    cx,
                                );
                            });
                        } else {
                            let empty_snap = Arc::new(oxideterm_gpui_datagrid::DataGridSnapshot {
                                empty_label: i18n.t("sqlite.query.empty_result").into(),
                                show_row_numbers: true,
                                ..Default::default()
                            });
                            query.result_grid.update(cx, |grid, cx| {
                                grid.refresh_rows(
                                    empty_snap,
                                    tokens,
                                    mono_font.clone(),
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

        self.init_session(
            tab_id,
            path,
            display_name,
            mode,
            remote_source_label,
            Connection::Sqlite(worker),
            schema,
            Some(pragma),
            cx,
        );
    }

    /// Transfers ownership of one connected driver to the tab.
    pub fn open_backend_session(
        &mut self,
        tab_id: TabId,
        title: String,
        source_badge: Option<String>,
        backend: Arc<dyn oxideterm_db_core::DatabaseBackend>,
        cx: &mut Context<Self>,
    ) {
        let mode = if backend.capabilities().read_only {
            SqliteOpenMode::ReadOnly
        } else {
            SqliteOpenMode::ReadWrite
        };
        let connection = Connection::Backend(Box::new(BackendSession {
            driver: backend,
            executor: cx.background_executor().clone(),
            paths: Default::default(),
            metrics: Vec::new(),
            folders: Vec::new(),
            expanded: Default::default(),
        }));
        self.init_session(
            tab_id,
            PathBuf::new(),
            title,
            mode,
            source_badge,
            connection,
            Default::default(),
            None,
            cx,
        );
        self.refresh_backend(tab_id, cx);
    }

    fn init_session(
        &mut self,
        tab_id: TabId,
        path: PathBuf,
        display_name: String,
        mode: SqliteOpenMode,
        remote_source_label: Option<String>,
        connection: Connection,
        schema: oxideterm_sqlite::SqliteSchemaOverview,
        pragma: Option<oxideterm_sqlite::SqlitePragmaInfo>,
        cx: &mut Context<Self>,
    ) {
        let tokens = self.env.tokens;
        let filter_placeholder = self.env.i18n.t("sqlite.tree.filter_placeholder");
        let tree_filter_field = cx.new(|cx| LineField::new(tokens, filter_placeholder, true, cx));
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
        let inspector_edit_field =
            cx.new(|cx| LineField::new(tokens, edit_placeholder, false, cx).preserve_line_breaks());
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
            connection,
            mode,
            transaction: false,
            busy: None,
            stopped: false,
            schema,
            columns_loaded: false,
            schema_epoch: 0,
            pending_expansions: Default::default(),
            pragma,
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
            tools_menu_open: false,
            context_menu: None,
            active_dropdown: None,
            pagination_popover: None,
            global_search_modal: None,
            compare_modal: None,
            mock_modal: None,
            codegen_modal: None,
            ddl_dialog: None,
            import_modal: None,
            restore_progress: None,
            pending_param_prompt: None,
            pending_risk_confirm: None,
            snippets_open: false,
            snippet_title_field: self.new_field("sqlite.snippets.name", "", cx),
            status_notice: None,
        };
        self.sessions.insert(tab_id, session);

        if let Some((name, is_view)) = first_table {
            self.open_table_tab(tab_id, name, is_view, cx);
        } else if self.sessions[&tab_id].is_sqlite() {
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

    pub(crate) fn dismiss_popover(&mut self, id: TabId, popover: Popover, cx: &mut Context<Self>) {
        let Some(s) = self.sessions.get_mut(&id) else {
            return;
        };
        let open = match popover {
            Popover::Tools => &mut s.tools_menu_open,
            Popover::Pragma => &mut s.pragma_popover_open,
            Popover::Snippets => &mut s.snippets_open,
            Popover::Columns(inner) => {
                let Some(table) = self.table_mut(id, inner) else {
                    return;
                };
                &mut table.column_picker_open
            }
            Popover::History(inner) => {
                let Some(InnerTab {
                    kind: InnerTabKind::Query(query),
                    ..
                }) = s.tabs.iter_mut().find(|t| t.id == inner)
                else {
                    return;
                };
                &mut query.show_history
            }
            Popover::Completion(inner) => return self.dismiss_query_completion(id, inner, cx),
        };
        if std::mem::take(open) {
            cx.notify();
        }
    }

    pub fn toggle_pragma_popover(&mut self, tab_id: TabId, cx: &mut Context<Self>) {
        if let Some(session) = self.sessions.get_mut(&tab_id).filter(|s| s.is_sqlite()) {
            let open = !session.pragma_popover_open;
            session.close_popovers();
            session.pragma_popover_open = open;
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
            let open = !session.export_menu_open;
            session.close_popovers();
            session.export_menu_open = open;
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
        self.open_table_filtered(tab_id, table_name, is_view, None, cx);
    }

    fn open_table_filtered(
        &mut self,
        tab_id: TabId,
        table_name: String,
        is_view: bool,
        filter: Option<String>,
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
            if let Some(filter) = filter {
                let session = self.sessions.get_mut(&tab_id).unwrap();
                session.active_inner_tab = Some(inner_id);
                session.close_popovers();
                if let Some(table) = self.table_mut(tab_id, inner_id) {
                    table.mode = TableViewMode::Data;
                    table
                        .where_field
                        .update(cx, |f, cx| f.sync_value(&filter, cx));
                    self.apply_table_where(tab_id, inner_id, cx);
                }
                return;
            }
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
        let column_search = self.new_field("sqlite.grid.search_columns", "", cx);
        let column_search_sub = cx.subscribe(&column_search, |_, _, event: &FieldEvent, cx| {
            if matches!(event, FieldEvent::Changed) {
                cx.notify();
            }
        });
        let where_field = cx.new(|cx| LineField::new(tokens, where_placeholder, false, cx));
        let applied_where = filter.unwrap_or_default();
        where_field.update(cx, |f, cx| f.sync_value(&applied_where, cx));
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
            .with_history()
            .with_context_menu()
            .with_host_copy()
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
        let structure_grid_sub =
            cx.subscribe(&structure_grid, |_, _, event: &DataGridEvent, cx| {
                if matches!(
                    event,
                    DataGridEvent::CellSelected { .. } | DataGridEvent::SelectionCleared
                ) {
                    cx.notify();
                }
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
                applied_where,
                hidden_columns: BTreeSet::new(),
                column_names_folded: Default::default(),
                column_search,
                _column_search_sub: column_search_sub,
                column_picker_open: false,
                filter_builder_open: false,
                filter_combinator: FilterCombinator::And,
                filter_rules: Vec::new(),
                sort_column: None,
                sort_direction: SqliteSortDirection::Asc,
                page_size: DEFAULT_PAGE_SIZE,
                page_index: 0,
                result: None,
                structure: None,
                data_grid,
                _data_grid_sub: data_grid_sub,
                structure_grid,
                _structure_grid_sub: structure_grid_sub,
                ddl_editor,
                pending_edits: PendingEditBatch::default(),
                backend_page: None,
                backend_edits: self.sessions[&tab_id].backend().map(|_| Default::default()),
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
        if !self
            .sessions
            .get(&tab_id)
            .is_some_and(SqliteTabSession::can_query)
        {
            return;
        }
        self.create_query_tab(tab_id, initial_sql, cx);
    }

    fn create_query_tab(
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
                if !session.is_sqlite() {
                    return String::new();
                }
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
                .with_context_menu()
                .with_host_copy()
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
                backend_pages: Vec::new(),
                filtered_rows: None,
                original,
                saved_path: None,
                dirty: false,
                results: Vec::new(),
                result_index: 0,
                executed_text: None,
                result_has_params: false,
                editor,
                _editor_observer: editor_observer,
                completion: None,
                completion_index: 0,
                completion_location: None,
                dismissed_completion_version: None,
                result_mode: QueryResultViewMode::Result,
                chart_task: None,
                applied_chart_filter: None,
                chart_config: None,
                chart_data: None,
                chart_filter: None,
                chart_error: None,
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
        if let Some(active) = self.sessions.get(&tab_id).and_then(|s| s.active_inner_tab)
            && !self.flush_grid_edit(tab_id, active, cx)
        {
            return;
        }
        if let Some(session) = self.sessions.get_mut(&tab_id) {
            session.selected_cell = None;
            session.active_inner_tab = Some(inner_id);
            session.close_popovers();
            if let Some(tab) = session.active_tab() {
                let grid = match &tab.kind {
                    InnerTabKind::Table(table) => Some(&table.data_grid),
                    InnerTabKind::Query(query) => Some(&query.result_grid),
                    _ => None,
                };
                if let Some(grid) = grid {
                    grid.update(cx, |g, cx| g.clear_selection(cx));
                }
            }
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
        if let Some(pos) = session.tabs.iter().position(|t| t.id == inner_id) {
            if session
                .pending_param_prompt
                .as_ref()
                .is_some_and(|p| p.inner_id == inner_id)
            {
                session.pending_param_prompt = None;
            }
            if session
                .pending_risk_confirm
                .as_ref()
                .is_some_and(|p| p.inner_id == inner_id)
            {
                session.pending_risk_confirm = None;
            }
            if session
                .pagination_popover
                .as_ref()
                .is_some_and(|p| p.inner_id == inner_id)
            {
                session.pagination_popover = None;
            }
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
        let clamped = size.clamp(MIN_PAGE_SIZE, MAX_PAGE_SIZE);
        let mut changed = false;
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && let Some(InnerTab {
                kind: InnerTabKind::Table(table),
                ..
            }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            if table.page_size == clamped && table.page_index == 0 {
                return;
            }
            table.page_size = clamped;
            table.page_index = 0;
            changed = true;
        }
        if changed {
            self.reload_table_tab(tab_id, inner_id, cx);
        }
    }

    pub fn jump_to_table_page(
        &mut self,
        tab_id: TabId,
        inner_id: u64,
        page_1_based: usize,
        cx: &mut Context<Self>,
    ) {
        if self.sessions.get(&tab_id).is_some_and(|s| s.busy.is_some()) {
            return;
        }
        let mut changed = false;
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && let Some(InnerTab {
                kind: InnerTabKind::Table(table),
                ..
            }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            let total_pages = table.page_bound();
            let target = page_1_based.clamp(1, total_pages).saturating_sub(1);
            if target == table.page_index {
                return;
            }
            table.page_index = target;
            changed = true;
        }
        if changed {
            self.reload_table_tab(tab_id, inner_id, cx);
        }
    }

    pub fn open_pagination_popover(
        &mut self,
        tab_id: TabId,
        inner_id: u64,
        kind: PaginationPopoverKind,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let already_same = self
            .sessions
            .get(&tab_id)
            .and_then(|s| s.pagination_popover.as_ref())
            .is_some_and(|p| p.inner_id == inner_id && p.kind == kind);
        if already_same {
            self.close_pagination_popover(tab_id, cx);
            return;
        }
        let initial = self
            .sessions
            .get(&tab_id)
            .and_then(|s| s.tabs.iter().find(|t| t.id == inner_id))
            .and_then(|t| match &t.kind {
                InnerTabKind::Table(table) => Some(match kind {
                    PaginationPopoverKind::PageSize => table.page_size.to_string(),
                    PaginationPopoverKind::JumpPage => (table.page_index + 1).to_string(),
                }),
                _ => None,
            });
        let Some(initial) = initial else {
            return;
        };
        let placeholder_key = match kind {
            PaginationPopoverKind::PageSize => "sqlite.pagination.rows_per_page",
            PaginationPopoverKind::JumpPage => "sqlite.pagination.jump_to_page",
        };
        let field = self.new_field(placeholder_key, &initial, cx);
        let sub = cx.subscribe(&field, move |this, _, event: &FieldEvent, cx| {
            if matches!(event, FieldEvent::Submit) {
                this.apply_pagination_popover(tab_id, cx);
            }
        });
        field.focus_handle(cx).focus(window, cx);
        if let Some(session) = self.sessions.get_mut(&tab_id) {
            session.close_popovers();
            session.pagination_popover = Some(PaginationPopoverState {
                inner_id,
                kind,
                x: f32::from(position.x),
                y: f32::from(position.y),
                field,
                _sub: sub,
            });
            cx.notify();
        }
    }

    pub fn apply_pagination_popover(&mut self, tab_id: TabId, cx: &mut Context<Self>) {
        let Some(popover) = self
            .sessions
            .get_mut(&tab_id)
            .and_then(|s| s.pagination_popover.take())
        else {
            return;
        };
        let raw = popover.field.read(cx).text().trim().to_owned();
        cx.notify();
        let Ok(value) = raw.parse::<usize>() else {
            return;
        };
        match popover.kind {
            PaginationPopoverKind::PageSize => {
                self.set_table_page_size(tab_id, popover.inner_id, value, cx);
            }
            PaginationPopoverKind::JumpPage => {
                self.jump_to_table_page(tab_id, popover.inner_id, value, cx);
            }
        }
    }

    pub fn close_pagination_popover(&mut self, tab_id: TabId, cx: &mut Context<Self>) {
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && session.pagination_popover.take().is_some()
        {
            cx.notify();
        }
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
            let max_page = table.page_bound() - 1;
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
            && (mode != QueryResultViewMode::Explain || session.can_explain())
            && let Some(InnerTab {
                kind: InnerTabKind::Query(query),
                ..
            }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            session.selected_cell = None;
            query.result_mode = mode;
            query.result_grid.update(cx, |g, cx| g.clear_selection(cx));
            if mode == QueryResultViewMode::Chart
                && query.chart_task.is_none()
                && query.chart_data.is_none()
                && query.chart_error.is_none()
            {
                dba::recompute_query_chart(query, tab_id, inner_id, cx);
            }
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

    fn query_sql(&self, id: TabId, inner: u64, cx: &gpui::App) -> Option<Arc<str>> {
        let tab = self
            .sessions
            .get(&id)?
            .tabs
            .iter()
            .find(|t| t.id == inner)?;
        let InnerTabKind::Query(q) = &tab.kind else {
            return None;
        };
        Some(q.editor.read(cx).buffer().text_snapshot())
    }

    pub fn format_query_sql(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        if let Some(sql) = self.query_sql(id, inner, cx) {
            self.load_query_sql(id, inner, oxideterm_sqlite::format_sql(&sql), cx);
        }
    }

    pub fn toggle_snippets_drawer(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.sessions.get_mut(&id) {
            let open = !s.snippets_open;
            s.close_popovers();
            s.snippets_open = open;
            cx.notify();
        }
    }

    pub fn save_query_snippet(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        let Some(sql) = self.query_sql(id, inner, cx) else {
            return;
        };
        let s = self.sessions.get_mut(&id).unwrap();
        let title = s.snippet_title_field.read(cx).text().trim().to_owned();
        if title.is_empty() || sql.trim().is_empty() {
            s.status_notice = Some((self.env.i18n.t("sqlite.snippets.required"), true));
            cx.notify();
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let snippet = SqlSnippet {
            id: now.as_nanos().to_string(),
            title,
            sql: sql.to_string(),
            folder: None,
            updated_at: now.as_millis() as i64,
        };
        match self.snippet_store.upsert(snippet) {
            Ok(()) => {
                s.snippet_title_field
                    .update(cx, |field, cx| field.sync_value("", cx));
                s.status_notice = None;
            }
            Err(error) => s.status_notice = Some((error.to_string(), true)),
        }
        cx.notify();
    }

    pub fn load_snippet_into_query(
        &mut self,
        id: TabId,
        inner: u64,
        snippet_id: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(entry) = self.snippets().iter().find(|s| s.id == snippet_id) {
            self.load_query_sql(id, inner, entry.sql.clone(), cx);
            if let Some(s) = self.sessions.get_mut(&id) {
                s.snippets_open = false;
            }
        }
    }

    pub fn delete_snippet(&mut self, id: TabId, snippet_id: &str, cx: &mut Context<Self>) {
        if let Some(s) = self.sessions.get_mut(&id) {
            if let Err(error) = self.snippet_store.delete(snippet_id) {
                s.status_notice = Some((error.to_string(), true));
            }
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
        if !explicit
            && (query.completion_location == Some(stamp)
                || query.dismissed_completion_version == Some(stamp.0))
        {
            return;
        }
        query.dismissed_completion_version = None;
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
            && query.completion.take().is_some()
        {
            // Moving the caret or finishing a pending schema read must not
            // reopen a dismissed list. Typing and explicit completion still can.
            query.dismissed_completion_version = Some(query.editor.read(cx).buffer().version());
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
            .filter(|s| s.can_insert())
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
            .filter(|s| s.can_insert())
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
            if let Some(edits) = &mut table.backend_edits {
                let Connection::Backend(b) = &session.connection else {
                    return;
                };
                let Some(path) = b.paths.get(&table.table_name) else {
                    return;
                };
                if let Err(err) = edits.insert(path.clone(), structure, cols, vals) {
                    session.status_notice = Some((jobs::failure(err, &self.env.i18n), true));
                    cx.notify();
                    return;
                }
                table.show_sql_preview = false;
            } else {
                table
                    .pending_edits
                    .stage_insert(cols, vals, structure.schema_version);
            }
            table.insert_draft = None;
            table.last_error = None;
            cx.notify();
        }
    }

    pub fn toggle_inspector(&mut self, tab_id: TabId, cx: &mut Context<Self>) {
        if let Some(session) = self.sessions.get_mut(&tab_id) {
            session.inspector_open = !session.inspector_open;
            if session.inspector_open
                && let Some(sel) = &session.selected_cell
                && (sel.identity.is_some() || !session.is_sqlite())
            {
                let (inner, row, col) = (sel.inner_tab_id, sel.row_index, sel.col_index);
                if matches!(
                    session.active_tab().map(|t| &t.kind),
                    Some(InnerTabKind::Query(_))
                ) {
                    self.select_cell_from_query(tab_id, inner, row, col, true, cx);
                } else {
                    self.select_cell_from_table(tab_id, inner, row, col, true, cx);
                }
            }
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
        if matches!(sel.value.as_ref(), SqliteValue::Deferred { .. }) {
            cx.emit(SqliteHostRequest::Notify {
                message: self.env.i18n.t("sqlite.work.limit"),
                is_error: true,
            });
            return;
        }
        let text = sel.clipboard_text(session.inspector_format);
        oxideterm_gpui_datagrid::GridCopyTicket::begin(cx);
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
            oxideterm_gpui_datagrid::GridCopyTicket::begin(cx);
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
        self.stage_selected_edit(tab_id, edit_text, set_null, cx);
    }

    fn stage_selected_edit(
        &mut self,
        tab_id: TabId,
        edit_text: String,
        set_null: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(session) = self.sessions.get_mut(&tab_id) else {
            return false;
        };
        if !session.can_edit() || session.busy.is_some() {
            return false;
        }
        let Some(sel) = session.selected_cell.as_ref() else {
            return false;
        };
        if !sel.editable || session.active_inner_tab != Some(sel.inner_tab_id) {
            return false;
        }
        let identity = sel.identity.clone();
        let new_value = if set_null {
            SqliteValue::Null
        } else {
            match sel.value.as_ref() {
                SqliteValue::Blob(bytes) if bytes.len() > MAX_INLINE_HEX_EDIT_BYTES => {
                    return false;
                }
                SqliteValue::Blob(_) => {
                    let Some(bytes) = decode_hex(&edit_text) else {
                        session.status_notice = Some((self.env.i18n.t("sqlite.work.hex"), true));
                        cx.notify();
                        return false;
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
                        return false;
                    };
                    SqliteValue::Blob(bytes)
                }
                SqliteValue::Null => parse_edited_value(&edit_text, sel.column_type.as_deref()),
                SqliteValue::Deferred { .. } => return false,
            }
        };
        let inner_id = sel.inner_tab_id;
        let row_index = sel.row_index;
        if let Some(InnerTab {
            kind: InnerTabKind::Table(table),
            ..
        }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            if table.delete_target(row_index) != Some(false)
                || (set_null
                    && table.structure.as_deref().is_some_and(|info| {
                        crate::convert::column_requires_value(info, &sel.column_name)
                    }))
            {
                return false;
            }
            let new_value = Arc::new(new_value);
            if let Some(identity) = &identity {
                table.pending_edits.stage_cell_update(
                    identity.clone(),
                    sel.column_name.clone(),
                    new_value.clone(),
                );
            } else if let (Some(page), Some(edits)) =
                (&table.backend_page, &mut table.backend_edits)
            {
                let update = (
                    sel.col_index,
                    sel.column_name.clone(),
                    new_value.clone(),
                    sel.column_type.as_deref().unwrap_or_default(),
                );
                if let Err(err) = edits.change(page, row_index, Some(update)) {
                    session.status_notice = Some((jobs::failure(err, &self.env.i18n), true));
                    cx.notify();
                    return false;
                }
                table.show_sql_preview = false;
            } else {
                return false;
            }
            if let Some(sel_mut) = session.selected_cell.as_mut() {
                sel_mut.formatted.get_mut().take();
                sel_mut.read_request = None;
                sel_mut.value = SelectedValue::shared(new_value);
                if session.inspector_open {
                    let raw = inspector_edit_text(&sel_mut.value);
                    session
                        .inspector_edit_field
                        .update(cx, |field, cx| field.sync_value(&raw, cx));
                }
            }
            if let Some(identity) = identity {
                self.refresh_edited_row(tab_id, inner_id, row_index, &identity, cx);
            } else {
                self.refresh_table_grid_snapshot(tab_id, inner_id, cx);
            }
            return true;
        }
        false
    }

    pub fn toggle_delete_row(
        &mut self,
        tab_id: TabId,
        inner_id: u64,
        row_index: usize,
        cx: &mut Context<Self>,
    ) {
        if self.sessions.get(&tab_id).is_some_and(|s| s.busy.is_some()) {
            return;
        }
        let Some(session) = self.sessions.get_mut(&tab_id) else {
            return;
        };
        if !session.can_delete() {
            return;
        }
        if session.active_inner_tab != Some(inner_id) {
            return;
        }
        if let Some(InnerTab {
            kind: InnerTabKind::Table(table),
            ..
        }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            if let (Some(page), Some(edits)) = (&table.backend_page, &mut table.backend_edits) {
                if table.is_view || !page.identified(row_index) {
                    return;
                }
                if let Err(err) = edits.change(page, row_index, None) {
                    session.status_notice = Some((jobs::failure(err, &self.env.i18n), true));
                    cx.notify();
                    return;
                }
                table.show_sql_preview = false;
                let selected = session
                    .selected_cell
                    .as_ref()
                    .filter(|s| s.row_index == row_index && s.inner_tab_id == inner_id)
                    .map(|s| s.col_index);
                self.refresh_table_grid_snapshot(tab_id, inner_id, cx);
                if let Some(col) = selected {
                    self.select_cell_from_table(tab_id, inner_id, row_index, col, false, cx);
                }
                return;
            }
            let Some(rowid) = table
                .result
                .as_ref()
                .and_then(|page| page.identities.get(row_index))
                .cloned()
                .flatten()
                .filter(|_| !table.is_view)
            else {
                return;
            };
            table.pending_edits.toggle_delete_row(rowid.clone());
            if let Some(sel) = session
                .selected_cell
                .as_mut()
                .filter(|sel| sel.inner_tab_id == inner_id && sel.row_index == row_index)
            {
                sel.editable =
                    !table.pending_edits.deleted(&rowid) && rowid.editable(&sel.column_name);
            }
            self.refresh_edited_row(tab_id, inner_id, row_index, &rowid, cx);
        }
    }

    fn refresh_edited_row(
        &mut self,
        id: TabId,
        inner: u64,
        row: usize,
        expected: &Arc<oxideterm_sqlite::RowIdentity>,
        cx: &mut Context<Self>,
    ) {
        if let Some(table) = self.table_mut(id, inner)
            && let Some(result) = &table.result
            && let Some(Some(key)) = result.identities.get(row)
            && Arc::ptr_eq(key, expected)
        {
            let source = Arc::new(crate::convert::SqliteCells {
                page: result.clone(),
                edits: table.pending_edits.grid_lookup(),
                backend: None,
            });
            if table
                .data_grid
                .update(cx, |grid, cx| grid.refresh_source(source, |i| i == row, cx))
            {
                cx.notify();
                return;
            }
        }
        self.refresh_table_grid_snapshot(id, inner, cx);
    }

    pub fn toggle_sql_preview(&mut self, tab_id: TabId, inner_id: u64, cx: &mut Context<Self>) {
        if let Some(session) = self.sessions.get_mut(&tab_id)
            && let Some(InnerTab {
                kind: InnerTabKind::Table(table),
                ..
            }) = session.tabs.iter_mut().find(|t| t.id == inner_id)
        {
            if table.backend_edits.is_some() && !table.show_sql_preview {
                self.apply_backend_edits(tab_id, inner_id, true, cx);
                return;
            }
            table.show_sql_preview = !table.show_sql_preview;
            cx.notify();
        }
    }

    pub fn request_discard_edits(
        &mut self,
        id: TabId,
        inner: u64,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.sessions.get(&id).is_none_or(|s| s.busy.is_some())
            || !self.flush_grid_edit(id, inner, cx)
        {
            return;
        }
        let Some(count) = self
            .table_mut(id, inner)
            .map(|table| table.change_count())
            .filter(|&n| n > 0)
        else {
            return;
        };
        let t = &self.env.i18n;
        let prompt = window.prompt(
            gpui::PromptLevel::Warning,
            &t.t("sqlite.grid.discard_confirm")
                .replace("{{count}}", &count.to_string()),
            None,
            &[
                gpui::PromptButton::cancel(t.t("common.actions.cancel")),
                gpui::PromptButton::new(t.t("sqlite.edits.discard")),
            ],
            cx,
        );
        cx.spawn(async move |owner, cx| {
            if let Ok(1) = prompt.await {
                let _ = owner.update(cx, |this, cx| this.discard_pending_edits(id, inner, cx));
            }
        })
        .detach();
    }

    fn discard_pending_edits(&mut self, tab_id: TabId, inner_id: u64, cx: &mut Context<Self>) {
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
            if let Some(edits) = &mut table.backend_edits {
                **edits = Default::default();
            }
            table.show_sql_preview = false;
            table
                .data_grid
                .update(cx, |grid, cx| grid.clear_selection(cx));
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
                Some(table),
                true,
                table.structure.as_deref(),
                session.can_edit() && !table.is_view,
                empty_label,
            );
            table.data_grid.update(cx, |grid, cx| {
                grid.refresh_rows(snap, tokens, mono_font, grid_labels, cx);
            });
        }
        cx.notify();
    }

    fn table_mut(&mut self, id: TabId, inner: u64) -> Option<&mut TableTabState> {
        let session = self.sessions.get_mut(&id)?;
        let InnerTabKind::Table(table) = &mut session.tabs.iter_mut().find(|t| t.id == inner)?.kind
        else {
            return None;
        };
        Some(table)
    }

    pub fn flush_grid_edit(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) -> bool {
        let Some(grid) = self.table_mut(id, inner).map(|t| t.data_grid.clone()) else {
            return true;
        };
        if !grid.read(cx).is_editing() {
            return true;
        }
        let session = &self.sessions[&id];
        if session.busy.is_some() || session.active_inner_tab != Some(inner) || !session.can_edit()
        {
            return false;
        }
        let event = grid.update(cx, |grid, cx| grid.take_inline_edit(false, cx));
        if let Some(DataGridEvent::CellEdited { row, col, value }) = event {
            return self.stage_inline_cell_edit(id, inner, row, col, value.as_deref(), cx);
        }
        !grid.read(cx).is_editing()
    }

    pub fn stage_inline_cell_edit(
        &mut self,
        id: TabId,
        inner: u64,
        row: usize,
        col: usize,
        value: Option<&str>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self
            .sessions
            .get(&id)
            .is_some_and(|s| s.busy.is_none() && s.can_edit() && s.active_inner_tab == Some(inner))
        {
            return false;
        }
        self.select_cell_from_table(id, inner, row, col, false, cx);
        let session = &self.sessions[&id];
        if session.busy.is_none()
            && session.selected_cell.as_ref().is_some_and(|s| {
                (s.inner_tab_id, s.row_index, s.col_index) == (inner, row, col) && s.editable
            })
        {
            return self.stage_selected_edit(
                id,
                value.unwrap_or_default().to_owned(),
                value.is_none(),
                cx,
            );
        }
        false
    }

    pub fn jump_to_foreign_key(
        &mut self,
        id: TabId,
        inner: u64,
        row: usize,
        col: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.sessions.get(&id).filter(|s| s.busy.is_none()) else {
            return;
        };
        let Some(InnerTab {
            kind: InnerTabKind::Table(table),
            ..
        }) = session.tabs.iter().find(|t| t.id == inner)
        else {
            return;
        };
        let (Some(page), Some(info)) = (&table.result, &table.structure) else {
            return;
        };
        let (Some(name), Some(raw)) = (
            page.columns.get(col),
            page.rows.get(row).and_then(|r| r.get(col)),
        ) else {
            return;
        };
        let Some(fk) = foreign_key_target(info, name) else {
            return;
        };
        let value = page
            .identities
            .get(row)
            .and_then(Option::as_deref)
            .and_then(|key| table.pending_edits.update_for(key, name))
            .or_else(|| table.backend_value(row, name).map(Arc::as_ref))
            .unwrap_or(raw);
        if matches!(value, SqliteValue::Null | SqliteValue::Deferred { .. }) {
            return;
        }
        let target = session
            .schema
            .tables
            .iter()
            .find(|t| {
                t.name == fk.to_table
                    || (session.is_sqlite() && t.name.eq_ignore_ascii_case(&fk.to_table))
            })
            .map_or(&fk.to_table, |t| &t.name)
            .clone();
        let literal = value.predicate_literal();
        let column = fk.to_column.clone();
        let parent = target.clone();
        let open = move |this: &mut Self, id, column: String, cx: &mut Context<Self>| {
            let filter = format!(
                "{} = {literal}",
                oxideterm_sqlite::quote_sqlite_ident(&column)
            );
            this.open_table_filtered(id, target, false, Some(filter), cx);
        };
        if column.is_empty() {
            if let Some(b) = session.backend() {
                let Some(path) = b.paths.get(&parent).cloned() else {
                    return;
                };
                let driver = b.driver.clone();
                self.submit_backend(
                    id,
                    async move {
                        let info = driver.table_structure(&path).await?;
                        anyhow::ensure!(info.key_columns.len() == 1, "sqlite.work.conflict");
                        Ok(info.key_columns[0].clone())
                    },
                    move |this, id, result, cx| {
                        if let Ok(column) = result {
                            open(this, id, column, cx);
                        }
                    },
                    cx,
                );
                return;
            }
            self.submit(
                id,
                move |db| {
                    let info = db.table_structure(&parent)?;
                    anyhow::ensure!(info.key_columns.len() == 1, "sqlite.work.conflict");
                    Ok(info.key_columns[0].clone())
                },
                open,
                cx,
            );
        } else {
            open(self, id, column, cx);
        }
    }

    pub fn undo_pending_edits(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        self.move_edit_history(id, inner, false, cx);
    }

    pub fn redo_pending_edits(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        self.move_edit_history(id, inner, true, cx);
    }

    fn move_edit_history(&mut self, id: TabId, inner: u64, redo: bool, cx: &mut Context<Self>) {
        let Some(session) = self
            .sessions
            .get(&id)
            .filter(|s| s.busy.is_none() && s.mode == SqliteOpenMode::ReadWrite)
        else {
            return;
        };
        let selected = session
            .selected_cell
            .as_ref()
            .filter(|c| c.inner_tab_id == inner)
            .map(|c| (c.row_index, c.col_index));
        if let Some(table) = self.table_mut(id, inner) {
            if let Some(edits) = &mut table.backend_edits {
                edits.step(redo);
                table.show_sql_preview = false;
                self.sessions.get_mut(&id).unwrap().selected_cell = None;
                self.refresh_table_grid_snapshot(id, inner, cx);
                if let Some((row, col)) = selected {
                    self.select_cell_from_table(id, inner, row, col, false, cx);
                }
                return;
            }
            let step = if redo {
                PendingEditBatch::redo
            } else {
                PendingEditBatch::undo
            };
            let before = table.pending_edits.grid_lookup();
            if !step(&mut table.pending_edits) {
                return;
            }
            let updated = table.result.as_ref().is_some_and(|page| {
                let source = Arc::new(crate::convert::SqliteCells {
                    page: page.clone(),
                    edits: table.pending_edits.grid_lookup(),
                    backend: None,
                });
                table.data_grid.update(cx, |grid, cx| {
                    grid.refresh_source(
                        source.clone(),
                        |row| {
                            page.identities
                                .get(row)
                                .and_then(Option::as_deref)
                                .is_some_and(|key| source.edits.changed(&before, key))
                        },
                        cx,
                    )
                })
            });
            if !updated {
                self.refresh_table_grid_snapshot(id, inner, cx);
            }
            cx.notify();
            if let Some((row, col)) = selected {
                self.select_cell_from_table(id, inner, row, col, false, cx);
            }
        }
    }

    pub fn toggle_column_picker(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        if let Some(t) = self.table_mut(id, inner) {
            t.column_search.update(cx, |f, cx| f.sync_value("", cx));
            t.column_picker_open = !t.column_picker_open;
            cx.notify();
        }
    }

    pub fn toggle_column_visibility(
        &mut self,
        id: TabId,
        inner: u64,
        key: impl AsRef<str>,
        cx: &mut Context<Self>,
    ) {
        if let Some(t) = self.table_mut(id, inner) {
            let key: SharedString = key.as_ref().to_owned().into();
            if !t.hidden_columns.remove(&key) {
                if !t.result.as_ref().is_some_and(|page| {
                    page.columns.iter().any(|name| {
                        name.as_str() != key.as_ref() && !t.hidden_columns.contains(name.as_str())
                    })
                }) {
                    return;
                }
                t.hidden_columns.insert(key);
            }
            t.data_grid.update(cx, |grid, cx| {
                grid.set_hidden_columns(t.hidden_columns.clone(), cx)
            });
            cx.notify();
        }
    }

    pub fn reset_columns(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        if let Some(t) = self.table_mut(id, inner) {
            t.column_search.update(cx, |f, cx| f.sync_value("", cx));
            t.data_grid.update(cx, |grid, cx| grid.reset_widths(cx));
        }
        self.show_all_columns(id, inner, cx);
    }

    pub fn show_all_columns(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        if let Some(t) = self.table_mut(id, inner) {
            t.hidden_columns.clear();
            t.data_grid
                .update(cx, |grid, cx| grid.set_hidden_columns(BTreeSet::new(), cx));
            cx.notify();
        }
    }

    pub fn toggle_filter_builder(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        if let Some(t) = self.table_mut(id, inner) {
            t.filter_builder_open = !t.filter_builder_open;
            if t.filter_builder_open && t.filter_rules.is_empty() {
                self.add_filter_rule(id, inner, cx);
            }
            cx.notify();
        }
    }

    pub fn add_filter_rule(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        let Some(column) = self.table_mut(id, inner).and_then(|t| {
            t.structure
                .as_ref()?
                .columns
                .first()
                .map(|c| c.name.clone())
        }) else {
            return;
        };
        let value_field = self.new_field("sqlite.filter.value", "", cx);
        let sub = cx.subscribe(&value_field, move |this, _, event: &FieldEvent, cx| {
            if matches!(event, FieldEvent::Submit) {
                this.apply_filter_builder(id, inner, cx);
            }
        });
        if let Some(t) = self.table_mut(id, inner) {
            t.filter_rules.push(FilterRuleDraft {
                column,
                op: FilterOp::Eq,
                value_field,
                _sub: sub,
            });
            cx.notify();
        }
    }

    pub fn remove_filter_rule(
        &mut self,
        id: TabId,
        inner: u64,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(t) = self.table_mut(id, inner)
            && index < t.filter_rules.len()
        {
            t.filter_rules.remove(index);
            cx.notify();
        }
    }

    pub fn cycle_filter_rule_column(
        &mut self,
        id: TabId,
        inner: u64,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        if let Some(t) = self.table_mut(id, inner)
            && let Some(rule) = t.filter_rules.get_mut(index)
            && let Some(info) = &t.structure
        {
            cycle_name(
                &mut rule.column,
                info.columns.iter().map(|c| c.name.as_str()),
            );
            cx.notify();
        }
    }

    pub fn cycle_filter_rule_op(
        &mut self,
        id: TabId,
        inner: u64,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        use FilterOp::*;
        if let Some(rule) = self
            .table_mut(id, inner)
            .and_then(|t| t.filter_rules.get_mut(index))
        {
            rule.op = match rule.op {
                Eq => Ne,
                Ne => Gt,
                Gt => Gte,
                Gte => Lt,
                Lt => Lte,
                Lte => Like,
                Like => NotLike,
                NotLike => In,
                In => IsNull,
                IsNull => IsNotNull,
                IsNotNull => Eq,
            };
            cx.notify();
        }
    }

    pub fn toggle_filter_combinator(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        if let Some(t) = self.table_mut(id, inner) {
            t.filter_combinator = match t.filter_combinator {
                FilterCombinator::And => FilterCombinator::Or,
                FilterCombinator::Or => FilterCombinator::And,
            };
            cx.notify();
        }
    }

    pub fn set_filter_combinator(
        &mut self,
        id: TabId,
        inner: u64,
        combinator: FilterCombinator,
        cx: &mut Context<Self>,
    ) {
        if let Some(t) = self.table_mut(id, inner)
            && t.filter_combinator != combinator
        {
            t.filter_combinator = combinator;
            cx.notify();
        }
    }

    pub fn apply_filter_builder(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        if self.sessions.get(&id).is_some_and(|s| s.busy.is_some()) {
            return;
        }
        if let Some(t) = self.table_mut(id, inner) {
            let rules = t
                .filter_rules
                .iter()
                .map(|r| WhereFilterRule {
                    column: r.column.clone(),
                    op: r.op,
                    value: r.value_field.read(cx).text().to_string(),
                })
                .collect::<Vec<_>>();
            let clause = oxideterm_sqlite::build_where_clause(&rules, t.filter_combinator);
            t.where_field.update(cx, |f, cx| f.sync_value(&clause, cx));
            self.apply_table_where(id, inner, cx);
        }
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
            DataGridEvent::CopyRequested { rows, columns } => {
                self.copy_grid_selection(tab_id, inner_id, true, rows.clone(), columns.clone(), cx)
            }
            DataGridEvent::SelectionCleared => self.clear_grid_selection(tab_id, inner_id, cx),
            DataGridEvent::SortChanged(sort) => {
                let sort = sort.as_ref().map(|sort| {
                    let direction = match sort.direction {
                        DataGridSortDirection::Asc => SqliteSortDirection::Asc,
                        DataGridSortDirection::Desc => SqliteSortDirection::Desc,
                    };
                    (sort.column.to_string(), direction)
                });
                self.set_table_sort_explicit(tab_id, inner_id, sort, cx);
            }
            DataGridEvent::CellSelected { row, col } => {
                self.select_cell_from_table(tab_id, inner_id, *row, *col, false, cx);
            }
            DataGridEvent::CellActivated { row, col, .. } => {
                self.select_cell_from_table(tab_id, inner_id, *row, *col, true, cx);
            }
            DataGridEvent::RowSelected { .. } => {}
            DataGridEvent::CellEdited { row, col, value } => {
                self.stage_inline_cell_edit(tab_id, inner_id, *row, *col, value.as_deref(), cx);
            }
            DataGridEvent::EditValidityChanged => cx.notify(),
            DataGridEvent::ForeignKeyJump { row, col, .. } => {
                self.jump_to_foreign_key(tab_id, inner_id, *row, *col, cx)
            }
            DataGridEvent::CellContextMenu { row, col, position } => {
                self.open_context_menu(
                    tab_id,
                    *position,
                    SqliteContextMenuTarget::GridCell {
                        inner_id,
                        is_table: true,
                        row: *row,
                        col: *col,
                    },
                    cx,
                );
            }
            DataGridEvent::HeaderContextMenu { col, position } => {
                self.open_context_menu(
                    tab_id,
                    *position,
                    SqliteContextMenuTarget::GridHeader {
                        inner_id,
                        is_table: true,
                        col: *col,
                    },
                    cx,
                );
            }
            DataGridEvent::UndoRequested => self.undo_pending_edits(tab_id, inner_id, cx),
            DataGridEvent::RedoRequested => self.redo_pending_edits(tab_id, inner_id, cx),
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
            DataGridEvent::CopyRequested { rows, columns } => {
                self.copy_grid_selection(tab_id, inner_id, false, rows.clone(), columns.clone(), cx)
            }
            DataGridEvent::SelectionCleared => self.clear_grid_selection(tab_id, inner_id, cx),
            DataGridEvent::CellSelected { row, col } => {
                self.select_cell_from_query(tab_id, inner_id, *row, *col, false, cx);
            }
            DataGridEvent::CellActivated { row, col, .. } => {
                self.select_cell_from_query(tab_id, inner_id, *row, *col, true, cx);
            }
            DataGridEvent::CellContextMenu { row, col, position } => {
                self.open_context_menu(
                    tab_id,
                    *position,
                    SqliteContextMenuTarget::GridCell {
                        inner_id,
                        is_table: false,
                        row: *row,
                        col: *col,
                    },
                    cx,
                );
            }
            DataGridEvent::HeaderContextMenu { col, position } => {
                self.open_context_menu(
                    tab_id,
                    *position,
                    SqliteContextMenuTarget::GridHeader {
                        inner_id,
                        is_table: false,
                        col: *col,
                    },
                    cx,
                );
            }
            _ => {}
        }
    }

    fn clear_grid_selection(&mut self, id: TabId, inner: u64, cx: &mut Context<Self>) {
        if let Some(session) = self.sessions.get_mut(&id)
            && session
                .selected_cell
                .as_ref()
                .is_some_and(|sel| sel.inner_tab_id == inner)
        {
            session.selected_cell = None;
            cx.notify();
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
        let is_rw = session.can_edit();
        let selected = session
            .tabs
            .iter()
            .find(|t| t.id == inner_id)
            .and_then(|t| match &t.kind {
                InnerTabKind::Table(table) => {
                    let result = table.result.as_ref()?;
                    let raw_value = SelectedValue::from_page(result.rows.get(row)?, col)?;
                    let column_name = result.columns.get(col)?.clone();
                    let column_type = result.column_types.get(col).cloned().flatten();
                    let identity = result.identities.get(row).cloned().flatten();
                    let edits = table.pending_edits.grid_lookup();
                    let edit = identity.as_deref().and_then(|key| edits.get(key));
                    let value = edit
                        .and_then(|(_, changes)| changes.get(&column_name))
                        .or_else(|| table.backend_value(row, &column_name))
                        .cloned()
                        .map(SelectedValue::shared)
                        .unwrap_or(raw_value);
                    let editable = is_rw
                        && !table.is_view
                        && if let Some(key) = &identity {
                            !edit.is_some_and(|(deleted, _)| deleted) && key.editable(&column_name)
                        } else {
                            table.delete_target(row) == Some(false)
                                && table.structure.as_ref().is_some_and(|st| {
                                    st.columns
                                        .iter()
                                        .any(|c| c.name == column_name && !c.generated)
                                })
                        };
                    let info = SelectedCellInfo {
                        read_request: None,
                        formatted: Default::default(),
                        inner_tab_id: inner_id,
                        row_index: row,
                        col_index: col,
                        identity,
                        column_name,
                        column_type,
                        editable,
                        value,
                    };
                    info.reuse_grid_type(table.data_grid.read(cx));
                    Some(info)
                }
                _ => None,
            });
        if let Some(info) = selected {
            if force_open {
                session.inspector_open = true;
            }
            if !session.inspector_open {
                session.selected_cell = Some(info);
                cx.notify();
                return;
            }
            if matches!(info.value.as_ref(), SqliteValue::Deferred { .. })
                && let Some(identity) = info.identity.clone()
            {
                if session.selected_cell.as_ref().is_some_and(|old| {
                    old.read_request.is_some()
                        && old.col_index == col
                        && old
                            .identity
                            .as_ref()
                            .is_some_and(|key| Arc::ptr_eq(key, &identity))
                        && old.editable == info.editable
                }) {
                    session.inspector_open = true;
                    cx.notify();
                    return;
                }
                let Some(worker) = session.worker() else {
                    return;
                };
                let task = worker.grid_read(oxideterm_sqlite::GridRead::Inspector, move |db| {
                    db.read_cell(&identity, col)
                });
                self.read_inspector(tab_id, info, task, cx);
                return;
            }
            if !session.is_sqlite() && matches!(info.value.as_ref(), SqliteValue::Deferred { .. }) {
                self.inspect_backend_cell(tab_id, info, cx);
                return;
            }
            let raw_text = inspector_edit_text(&info.value);
            session
                .inspector_edit_field
                .update(cx, |field, cx| field.sync_value(&raw_text, cx));
            session.selected_cell = Some(info);
            cx.notify();
        }
    }

    fn inspect_backend_cell(
        &mut self,
        tab_id: TabId,
        info: SelectedCellInfo,
        cx: &mut Context<Self>,
    ) {
        let session = &self.sessions[&tab_id];
        let Some(b) = session.backend() else { return };
        let (row, col) = (info.row_index, info.col_index);
        if session.selected_cell.as_ref().is_some_and(|old| {
            old.inner_tab_id == info.inner_tab_id
                && (old.row_index, old.col_index) == (row, col)
                && old.editable == info.editable
                && (old.read_request.is_some()
                    || !matches!(old.value.as_ref(), SqliteValue::Deferred { .. }))
        }) {
            cx.notify();
            return;
        }
        let page = session.active_tab().and_then(|t| match &t.kind {
            InnerTabKind::Table(t) => Some((t.backend_page.clone()?, row)),
            InnerTabKind::Query(q) => Some((
                q.backend_pages.get(q.result_index)?.clone(),
                q.filtered_rows.as_ref().map_or(row, |rows| rows[row]),
            )),
            _ => None,
        });
        let Some((page, row)) = page else { return };
        let driver = b.driver.clone();
        let name = info.column_name.clone();
        let task = cx
            .background_executor()
            .spawn(async move { page.read(&driver, row, col, &name).await });
        self.read_inspector(tab_id, info, task, cx);
    }

    fn read_inspector(
        &mut self,
        tab_id: TabId,
        info: SelectedCellInfo,
        task: impl Future<Output = Result<SqliteValue>> + 'static,
        cx: &mut Context<Self>,
    ) {
        let inner_id = info.inner_tab_id;
        let session = self.sessions.get_mut(&tab_id).unwrap();
        let mut info = info;
        let request = Arc::new(());
        info.read_request = Some(request.clone());
        session.selected_cell = Some(info);
        session.inspector_open = true;
        session
            .inspector_edit_field
            .update(cx, |field, cx| field.sync_value("", cx));
        cx.notify();
        cx.spawn(async move |owner, cx| {
            let result = task.await;
            let _ = owner.update(cx, |this, cx| {
                let Some(s) = this
                    .sessions
                    .get_mut(&tab_id)
                    .filter(|s| s.active_inner_tab == Some(inner_id))
                else {
                    return;
                };
                let Some(sel) = s.selected_cell.as_mut().filter(|sel| {
                    sel.read_request
                        .as_ref()
                        .is_some_and(|active| Arc::ptr_eq(active, &request))
                        && matches!(sel.value.as_ref(), SqliteValue::Deferred { .. })
                }) else {
                    return;
                };
                sel.read_request = None;
                match result {
                    Ok(value) => {
                        sel.formatted.get_mut().take();
                        sel.value = SelectedValue::shared(Arc::new(value));
                        let text = inspector_edit_text(&sel.value);
                        s.inspector_edit_field
                            .update(cx, |field, cx| field.sync_value(&text, cx));
                    }
                    Err(err) => s.status_notice = Some((jobs::failure(err, &this.env.i18n), true)),
                }
                cx.notify();
            });
        })
        .detach();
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
                    let value = SelectedValue::from_page(result.rows.get(row)?, col)?;
                    let column_name = result.columns.get(col)?.clone();
                    let column_type = result.column_types.get(col).cloned().flatten();
                    let info = SelectedCellInfo {
                        read_request: None,
                        formatted: Default::default(),
                        inner_tab_id: inner_id,
                        row_index: row,
                        col_index: col,
                        identity: None,
                        column_name,
                        column_type,
                        editable: false,
                        value,
                    };
                    info.reuse_grid_type(query.result_grid.read(cx));
                    Some(info)
                }
                _ => None,
            });
        if let Some(info) = selected {
            if force_open {
                session.inspector_open = true;
            }
            if !session.is_sqlite()
                && session.inspector_open
                && matches!(info.value.as_ref(), SqliteValue::Deferred { .. })
            {
                self.inspect_backend_cell(tab_id, info, cx);
                return;
            }
            // Re-selecting the same query cell must not discard an explicit
            // rerun when the display snapshot still holds the placeholder.
            if !matches!(info.value.as_ref(), SqliteValue::Deferred { .. })
                || !session.selected_cell.as_ref().is_some_and(|old| {
                    (old.inner_tab_id, old.row_index, old.col_index) == (inner_id, row, col)
                })
            {
                session.selected_cell = Some(info);
            }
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

fn cycle_name<'a>(value: &mut String, options: impl Iterator<Item = &'a str>) {
    let mut options = options.peekable();
    let Some(&first) = options.peek() else { return };
    let _ = options.find(|name| *name == value.as_str());
    *value = options.next().unwrap_or(first).to_owned();
}

impl DdlDialogKind {
    pub(crate) fn title_key(&self) -> &'static str {
        match self {
            Self::CreateTable => "sqlite.ddl.create_table",
            Self::AlterTable { .. } => "sqlite.ddl.alter_table",
            Self::RenameTable { .. } => "sqlite.ddl.rename_table",
            Self::DropTable { .. } => "sqlite.ddl.drop_table",
            Self::AddColumn { .. } => "sqlite.ddl.add_column",
            Self::RenameColumn { .. } => "sqlite.ddl.rename_column",
            Self::DropColumn { .. } => "sqlite.ddl.drop_column",
            Self::CreateIndex { .. } => "sqlite.ddl.create_index",
            Self::DropIndex { .. } => "sqlite.ddl.drop_index",
            Self::CreateView => "sqlite.ddl.create_view",
            Self::DropView { .. } => "sqlite.ddl.drop_view",
            Self::CreateTrigger { .. } => "sqlite.ddl.create_trigger",
            Self::DropTrigger { .. } => "sqlite.ddl.drop_trigger",
        }
    }

    pub(crate) fn name_key(&self) -> &'static str {
        match self {
            Self::CreateTrigger { .. } | Self::DropTrigger { .. } => "sqlite.ddl.trigger_name",
            Self::CreateView | Self::DropView { .. } => "sqlite.ddl.view_name",
            Self::CreateIndex { .. } | Self::DropIndex { .. } => "sqlite.ddl.index_name",
            Self::RenameColumn { .. } | Self::DropColumn { .. } | Self::AddColumn { .. } => {
                "sqlite.ddl.column_name"
            }
            _ => "sqlite.ddl.table_name",
        }
    }
}

impl SqliteWorkbenchEntity {
    fn ddl_field(&self, key: &str, text: &str, cx: &mut Context<Self>) -> Entity<LineField> {
        let field = self.new_field(key, text, cx);
        // The preview belongs to the workbench, not the line editor.
        cx.subscribe(&field, |_, _, event: &FieldEvent, cx| {
            if matches!(event, FieldEvent::Changed) {
                cx.notify();
            }
        })
        .detach();
        field
    }

    fn ddl_column(
        &self,
        existing: Option<&oxideterm_sqlite::SqliteColumnInfo>,
        cx: &mut Context<Self>,
    ) -> DdlColumnDraft {
        DdlColumnDraft {
            original_name: existing.map(|c| c.name.clone()),
            name_field: self.ddl_field(
                "sqlite.ddl.column_name",
                existing.map_or("", |c| &c.name),
                cx,
            ),
            type_field: self.ddl_field(
                "sqlite.ddl.type",
                existing.map_or("TEXT", |c| &c.data_type),
                cx,
            ),
            default_field: self.ddl_field(
                "sqlite.ddl.default",
                existing
                    .and_then(|c| c.default_value.as_deref())
                    .unwrap_or_default(),
                cx,
            ),
            check_field: self.ddl_field("sqlite.ddl.check", "", cx),
            not_null: existing.is_some_and(|c| c.not_null),
            primary_key: existing.is_some_and(|c| c.primary_key > 0),
            auto_increment: false,
            unique: false,
        }
    }

    fn open_ddl(&mut self, id: TabId, kind: DdlDialogKind, cx: &mut Context<Self>) {
        if !self.session(id).is_some_and(SqliteTabSession::is_sqlite) || !self.write_allowed(id, cx)
        {
            return;
        }
        match &kind {
            DdlDialogKind::AlterTable {
                original_table: table,
            }
            | DdlDialogKind::CreateIndex { table } => {
                let table = table.clone();
                self.submit(
                    id,
                    move |db| db.table_structure(&table),
                    move |this, id, info, cx| {
                        this.show_ddl(id, kind, Some(info), cx);
                    },
                    cx,
                );
            }
            _ => self.show_ddl(id, kind, None, cx),
        }
    }

    fn show_ddl(
        &mut self,
        id: TabId,
        kind: DdlDialogKind,
        current_structure: Option<Arc<SqliteTableStructure>>,
        cx: &mut Context<Self>,
    ) {
        use DdlDialogKind::*;
        let name = match &kind {
            AlterTable { original_table } => original_table.as_str(),
            RenameTable { old_name } | RenameColumn { old_name, .. } => old_name,
            _ => "",
        };
        let primary_name_field = self.ddl_field(kind.name_key(), name, cx);
        let select_sql_field = self.new_sql_editor(String::new(), false, cx);
        if matches!(kind, CreateView | CreateTrigger { .. }) {
            cx.observe(&select_sql_field, |_, _, cx| cx.notify())
                .detach();
        }
        let mut dialog = DdlDialogState {
            kind,
            primary_name_field,
            secondary_field: self.ddl_field("sqlite.table.where_placeholder", "", cx),
            select_sql_field,
            columns: vec![],
            foreign_keys: vec![],
            table_checks: vec![],
            unique_index: false,
            without_rowid: false,
            replace_view: false,
            trigger_timing: "AFTER".into(),
            trigger_event: "INSERT".into(),
            selected_columns: vec![],
            current_structure,
            error: None,
        };
        match &dialog.kind {
            CreateTable | AddColumn { .. } => dialog.columns.push(self.ddl_column(None, cx)),
            AlterTable { .. } => {
                let Some(info) = &dialog.current_structure else {
                    return;
                };
                let ddl = info.ddl.to_ascii_uppercase();
                dialog.without_rowid = info.rowid_alias.is_none()
                    && ddl.split_whitespace().any(|word| word.ends_with("WITHOUT"));
                let auto = ddl
                    .split(|c: char| !c.is_alphanumeric() && c != '_')
                    .any(|word| word == "AUTOINCREMENT");
                for c in &info.columns {
                    let mut draft = self.ddl_column(Some(c), cx);
                    draft.auto_increment = auto && draft.primary_key;
                    draft.unique = info
                        .indexes
                        .iter()
                        .any(|i| i.origin == "u" && i.columns.len() == 1 && i.columns[0] == c.name);
                    dialog.columns.push(draft);
                }
                dialog.foreign_keys = info
                    .foreign_keys
                    .iter()
                    .map(|fk| DdlFkDraft {
                        column: fk.from_column.clone(),
                        ref_table: fk.to_table.clone(),
                        ref_column: fk.to_column.clone(),
                        on_delete: Some(fk.on_delete.clone()),
                        on_update: Some(fk.on_update.clone()),
                    })
                    .collect();
            }
            _ => {}
        }
        if let Some(s) = self.sessions.get_mut(&id) {
            s.close_popovers();
            s.ddl_dialog = Some(dialog);
            cx.notify();
        }
    }

    pub fn open_create_table_dialog(&mut self, id: TabId, cx: &mut Context<Self>) {
        self.open_ddl(id, DdlDialogKind::CreateTable, cx);
    }

    pub fn open_alter_table_dialog(
        &mut self,
        id: TabId,
        original_table: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.open_ddl(
            id,
            DdlDialogKind::AlterTable {
                original_table: original_table.into(),
            },
            cx,
        );
    }

    pub fn open_rename_table_dialog(
        &mut self,
        id: TabId,
        old_name: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.open_ddl(
            id,
            DdlDialogKind::RenameTable {
                old_name: old_name.into(),
            },
            cx,
        );
    }

    pub fn open_add_column_dialog(
        &mut self,
        id: TabId,
        table: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.open_ddl(
            id,
            DdlDialogKind::AddColumn {
                table: table.into(),
            },
            cx,
        );
    }

    pub fn open_rename_column_dialog(
        &mut self,
        id: TabId,
        table: impl Into<String>,
        old_name: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.open_ddl(
            id,
            DdlDialogKind::RenameColumn {
                table: table.into(),
                old_name: old_name.into(),
            },
            cx,
        );
    }

    pub fn open_drop_column_dialog(
        &mut self,
        id: TabId,
        table: impl Into<String>,
        column: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.open_ddl(
            id,
            DdlDialogKind::DropColumn {
                table: table.into(),
                column: column.into(),
            },
            cx,
        );
    }

    pub fn open_create_index_dialog(
        &mut self,
        id: TabId,
        table: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.open_ddl(
            id,
            DdlDialogKind::CreateIndex {
                table: table.into(),
            },
            cx,
        );
    }

    pub fn open_drop_index_dialog(
        &mut self,
        id: TabId,
        name: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.open_ddl(id, DdlDialogKind::DropIndex { name: name.into() }, cx);
    }

    pub fn open_create_view_dialog(&mut self, id: TabId, cx: &mut Context<Self>) {
        self.open_ddl(id, DdlDialogKind::CreateView, cx);
    }

    pub fn open_drop_view_dialog(
        &mut self,
        id: TabId,
        name: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        self.open_ddl(id, DdlDialogKind::DropView { name: name.into() }, cx);
    }

    pub fn close_ddl_dialog(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(s) = self.sessions.get_mut(&id).filter(|s| s.busy.is_none()) {
            s.ddl_dialog = None;
            cx.notify();
        }
    }

    fn ddl_mut(&mut self, id: TabId) -> Option<&mut DdlDialogState> {
        self.sessions
            .get_mut(&id)
            .filter(|s| s.busy.is_none())?
            .ddl_dialog
            .as_mut()
    }

    pub fn ddl_add_column(&mut self, id: TabId, cx: &mut Context<Self>) {
        let column = self.ddl_column(None, cx);
        if let Some(d) = self.ddl_mut(id) {
            d.columns.push(column);
            cx.notify();
        }
    }

    pub fn ddl_toggle_column_flag(
        &mut self,
        id: TabId,
        index: usize,
        flag: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some(c) = self.ddl_mut(id).and_then(|d| d.columns.get_mut(index)) {
            match flag {
                "pk" => c.primary_key = !c.primary_key,
                "not_null" => c.not_null = !c.not_null,
                "unique" => c.unique = !c.unique,
                "auto_increment" => c.auto_increment = !c.auto_increment,
                _ => return,
            }
            cx.notify();
        }
    }

    pub fn ddl_add_fk(&mut self, id: TabId, cx: &mut Context<Self>) {
        let Some(s) = self.sessions.get_mut(&id).filter(|s| s.busy.is_none()) else {
            return;
        };
        let Some(d) = s.ddl_dialog.as_mut() else {
            return;
        };
        let column = d
            .columns
            .first()
            .map(|c| c.name_field.read(cx).text().to_owned())
            .unwrap_or_default();
        let ref_table = s
            .schema
            .tables
            .first()
            .map(|t| t.name.clone())
            .unwrap_or_default();
        d.foreign_keys.push(DdlFkDraft {
            column,
            ref_table,
            ref_column: String::new(),
            on_delete: None,
            on_update: None,
        });
        cx.notify();
    }

    pub fn ddl_cycle_fk_field(
        &mut self,
        id: TabId,
        index: usize,
        field: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.sessions.get_mut(&id).filter(|s| s.busy.is_none()) else {
            return;
        };
        let Some(d) = s.ddl_dialog.as_mut() else {
            return;
        };
        let Some(fk) = d.foreign_keys.get_mut(index) else {
            return;
        };
        match field {
            "column" => {
                let app: &gpui::App = cx;
                cycle_name(
                    &mut fk.column,
                    d.columns.iter().map(|c| c.name_field.read(app).text()),
                );
            }
            "ref_table" => {
                cycle_name(
                    &mut fk.ref_table,
                    s.schema.tables.iter().map(|t| t.name.as_str()),
                );
                fk.ref_column.clear();
            }
            "ref_column" => {
                if let Some(t) = s
                    .schema
                    .tables
                    .iter()
                    .find(|t| t.name.eq_ignore_ascii_case(&fk.ref_table))
                {
                    if t.columns.is_empty() {
                        let table = t.name.clone();
                        self.submit(
                            id,
                            move |db| db.table_structure(&table),
                            move |this, id, info, cx| {
                                if !info.columns.is_empty()
                                    && let Some(s) = this.sessions.get_mut(&id)
                                    && let Some(t) =
                                        s.schema.tables.iter_mut().find(|t| t.name == info.name)
                                {
                                    t.columns = info.columns.clone();
                                    s.schema_epoch += 1;
                                    this.ddl_cycle_fk_field(id, index, "ref_column", cx);
                                }
                            },
                            cx,
                        );
                        return;
                    }
                    cycle_name(
                        &mut fk.ref_column,
                        std::iter::once("").chain(t.columns.iter().map(|c| c.name.as_str())),
                    );
                }
            }
            "on_delete" | "on_update" => {
                let action = if field == "on_delete" {
                    &mut fk.on_delete
                } else {
                    &mut fk.on_update
                };
                *action = match action.as_deref() {
                    None => Some("NO ACTION"),
                    Some("NO ACTION") => Some("RESTRICT"),
                    Some("RESTRICT") => Some("CASCADE"),
                    Some("CASCADE") => Some("SET NULL"),
                    Some("SET NULL") => Some("SET DEFAULT"),
                    _ => None,
                }
                .map(str::to_owned);
            }
            _ => return,
        }
        cx.notify();
    }

    pub fn ddl_add_check(&mut self, id: TabId, cx: &mut Context<Self>) {
        let check = self.ddl_field("sqlite.ddl.check", "", cx);
        if let Some(d) = self.ddl_mut(id) {
            d.table_checks.push(check);
            cx.notify();
        }
    }

    pub fn ddl_remove_column(&mut self, id: TabId, index: usize, cx: &mut Context<Self>) {
        if let Some(d) = self.ddl_mut(id)
            && index < d.columns.len()
        {
            d.columns.remove(index);
            cx.notify();
        }
    }

    pub fn ddl_remove_fk(&mut self, id: TabId, index: usize, cx: &mut Context<Self>) {
        if let Some(d) = self.ddl_mut(id)
            && index < d.foreign_keys.len()
        {
            d.foreign_keys.remove(index);
            cx.notify();
        }
    }

    pub fn ddl_remove_check(&mut self, id: TabId, index: usize, cx: &mut Context<Self>) {
        if let Some(d) = self.ddl_mut(id)
            && index < d.table_checks.len()
        {
            d.table_checks.remove(index);
            cx.notify();
        }
    }

    pub fn ddl_toggle_unique_index(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(d) = self.ddl_mut(id) {
            d.unique_index = !d.unique_index;
            cx.notify();
        }
    }

    pub fn ddl_toggle_without_rowid(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(d) = self.ddl_mut(id) {
            d.without_rowid = !d.without_rowid;
            cx.notify();
        }
    }

    pub fn ddl_toggle_replace_view(&mut self, id: TabId, cx: &mut Context<Self>) {
        if let Some(d) = self.ddl_mut(id) {
            d.replace_view = !d.replace_view;
            cx.notify();
        }
    }

    pub fn ddl_toggle_index_column(
        &mut self,
        id: TabId,
        name: impl Into<String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(d) = self.ddl_mut(id) {
            let name = name.into();
            if let Some(index) = d.selected_columns.iter().position(|c| *c == name) {
                d.selected_columns.remove(index);
            } else {
                d.selected_columns.push(name);
            }
            cx.notify();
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

fn inspector_edit_text(value: &SqliteValue) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    match value {
        SqliteValue::Text(text) => Cow::Borrowed(text),
        SqliteValue::Blob(bytes) if bytes.len() > MAX_INLINE_HEX_EDIT_BYTES => Cow::Borrowed(""),
        SqliteValue::Blob(bytes) => Cow::Owned(oxideterm_sqlite::encode_hex(bytes)),
        SqliteValue::Null | SqliteValue::Deferred { .. } => Cow::Borrowed(""),
        other => Cow::Owned(other.display_raw()),
    }
}

fn hex_digits(input: &str) -> Option<&[u8]> {
    let trimmed = input.trim();
    let hex = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    hex.len().is_multiple_of(2).then_some(hex.as_bytes())
}

pub(crate) fn valid_hex(input: &str) -> bool {
    hex_digits(input).is_some_and(|bytes| hex_simd::check(bytes).is_ok())
}

fn decode_hex(input: &str) -> Option<Vec<u8>> {
    hex_simd::decode_to_vec(hex_digits(input)?).ok()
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
