// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::{Entity, Subscription};
use oxideterm_gpui_datagrid::DataGridView;
use oxideterm_gpui_editor::{TextEditorView, line_edit::LineField};
use oxideterm_sqlite::{
    DatabaseWorker, PendingEditBatch, RowIdentity, SqlCompletionResult, SqliteExplainRow,
    SqliteOpenMode, SqlitePragmaInfo, SqliteResultSet, SqliteSchemaOverview, SqliteSortDirection,
    SqliteTableStructure, SqliteValue,
};
use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertMode {
    Auto,
    Value,
    Null,
    Default,
}

impl InsertMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "AUTO",
            Self::Value => "TEXT",
            Self::Null => "NULL",
            Self::Default => "DEF",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::Value,
            Self::Value => Self::Null,
            Self::Null => Self::Default,
            Self::Default => Self::Auto,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructureDetailTab {
    Ddl,
    Indexes,
    ForeignKeys,
}

pub const MAX_QUERY_HISTORY: usize = 30;
pub const DEFAULT_PAGE_SIZE: usize = 200;
pub const PAGE_SIZE_OPTIONS: &[usize] = &[50, 100, 200, 500];

pub struct InsertRowField {
    pub mode: InsertMode,
    pub column_name: String,
    pub data_type: String,
    pub not_null: bool,
    pub primary_key: bool,
    pub default_value: Option<String>,
    pub field: Entity<LineField>,
}

pub struct InsertRowDraft {
    pub fields: Vec<InsertRowField>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableViewMode {
    Data,
    Structure,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryResultViewMode {
    Result,
    Messages,
    Explain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectorFormat {
    Pretty,
    Raw,
    Hex,
}

#[derive(Clone, Debug)]
pub struct SelectedCellInfo {
    pub(crate) formatted: std::cell::RefCell<Option<(InspectorFormat, gpui::SharedString)>>,
    pub inner_tab_id: u64,
    pub row_index: usize,
    pub col_index: usize,
    pub identity: Option<Arc<RowIdentity>>,
    pub column_name: String,
    pub column_type: Option<String>,
    pub value: SqliteValue,
    pub editable: bool,
}

pub struct TableTabState {
    pub table_name: String,
    pub is_view: bool,
    pub mode: TableViewMode,
    pub structure_detail_tab: StructureDetailTab,
    pub where_field: Entity<LineField>,
    pub _where_sub: Subscription,
    pub applied_where: String,
    pub sort_column: Option<String>,
    pub sort_direction: SqliteSortDirection,
    pub page_size: usize,
    pub page_index: usize,
    pub result: Option<Arc<SqliteResultSet>>,
    pub structure: Option<Arc<SqliteTableStructure>>,
    pub data_grid: Entity<DataGridView>,
    pub _data_grid_sub: Subscription,
    pub structure_grid: Entity<DataGridView>,
    pub ddl_editor: Entity<TextEditorView>,
    pub pending_edits: PendingEditBatch,
    pub insert_draft: Option<InsertRowDraft>,
    pub show_sql_preview: bool,
    pub last_error: Option<String>,
}

pub struct QueryTabState {
    pub original: Arc<str>,
    pub dirty: bool,
    pub results: Vec<Arc<SqliteResultSet>>,
    pub result_index: usize,
    pub executed_text: Option<Arc<str>>,
    pub editor: Entity<TextEditorView>,
    pub _editor_observer: Subscription,
    pub completion: Option<SqlCompletionResult>,
    pub completion_index: usize,
    pub(crate) completion_location: Option<(u64, usize, u64)>,
    pub result_mode: QueryResultViewMode,
    pub result: Option<Arc<SqliteResultSet>>,
    pub result_grid: Entity<DataGridView>,
    pub _result_grid_sub: Subscription,
    pub explain_rows: Vec<SqliteExplainRow>,
    pub message: Option<String>,
    pub last_error: Option<String>,
    pub last_duration_ms: Option<f64>,
    pub show_history: bool,
}

pub enum InnerTabKind {
    Table(TableTabState),
    Query(QueryTabState),
}

pub struct InnerTab {
    pub id: u64,
    pub title: String,
    pub kind: InnerTabKind,
}

impl InnerTab {
    pub fn dirty(&self) -> bool {
        match &self.kind {
            InnerTabKind::Table(t) => !t.pending_edits.is_empty() || t.insert_draft.is_some(),
            InnerTabKind::Query(q) => q.dirty,
        }
    }
}

pub struct SqliteTabSession {
    pub path: PathBuf,
    pub display_name: String,
    pub remote_source_label: Option<String>,
    pub worker: DatabaseWorker,
    pub mode: SqliteOpenMode,
    pub transaction: bool,
    pub busy: Option<Arc<()>>,
    pub stopped: bool,
    pub schema: SqliteSchemaOverview,
    pub columns_loaded: bool,
    pub(crate) schema_epoch: u64,
    pub(crate) pending_expansions: BTreeSet<String>,
    pub pragma: Option<SqlitePragmaInfo>,
    pub tree_visible: bool,
    pub tree_filter_field: Entity<LineField>,
    pub _tree_filter_sub: Subscription,
    pub expanded_groups: [bool; 4], // Tables, Views, Indexes, Triggers
    pub expanded_tables: BTreeSet<String>,
    pub tabs: Vec<InnerTab>,
    pub active_inner_tab: Option<u64>,
    pub next_inner_tab_id: u64,
    pub query_counter: u64,
    pub query_history: VecDeque<String>,
    pub inspector_open: bool,
    pub inspector_format: InspectorFormat,
    pub selected_cell: Option<SelectedCellInfo>,
    pub inspector_edit_field: Entity<LineField>,
    pub _inspector_edit_sub: Subscription,
    pub pragma_popover_open: bool,
    pub pragma_feedback: Option<(String, bool)>, // (message, is_error)
    pub export_menu_open: bool,
    pub status_notice: Option<(String, bool)>,
}

impl SqliteTabSession {
    pub fn mode(&self) -> SqliteOpenMode {
        self.mode
    }

    pub fn has_unsaved_changes(&self) -> bool {
        self.transaction || self.busy.is_some() || self.tabs.iter().any(InnerTab::dirty)
    }

    pub fn pending(&self) -> bool {
        self.tabs
            .iter()
            .any(|t| matches!(&t.kind, InnerTabKind::Table(_)) && t.dirty())
    }

    pub fn active_tab(&self) -> Option<&InnerTab> {
        let id = self.active_inner_tab?;
        self.tabs.iter().find(|tab| tab.id == id)
    }

    pub fn active_tab_mut(&mut self) -> Option<&mut InnerTab> {
        let id = self.active_inner_tab?;
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    pub fn push_query_history(&mut self, sql: &str) {
        let trimmed = sql.trim();
        if trimmed.is_empty() {
            return;
        }
        if self
            .query_history
            .front()
            .is_some_and(|head| head == trimmed)
        {
            return;
        }
        self.query_history.retain(|entry| entry != trimmed);
        self.query_history.push_front(trimmed.to_string());
        while self.query_history.len() > MAX_QUERY_HISTORY {
            self.query_history.pop_back();
        }
    }
}
