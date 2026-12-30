// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::{Entity, SharedString, Subscription};
use oxideterm_gpui_datagrid::DataGridView;
use oxideterm_gpui_editor::{TextEditorView, line_edit::LineField};
use oxideterm_sqlite as sql;
use oxideterm_sqlite::{
    DatabaseWorker, FilterCombinator, FilterOp, ImportColumnMapping, ImportPreview, ImportProgress,
    PendingEditBatch, RowIdentity, SqlCompletionResult, SqlParamSpec, SqlRiskFinding,
    SqliteExplainRow, SqliteOpenMode, SqlitePragmaInfo, SqliteResultSet, SqliteSchemaOverview,
    SqliteSortDirection, SqliteTableStructure, SqliteValue,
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
    Chart,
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
    pub(crate) read_request: Option<Arc<()>>,
    pub(crate) formatted: std::cell::RefCell<Option<(InspectorFormat, gpui::SharedString)>>,
    pub inner_tab_id: u64,
    pub row_index: usize,
    pub col_index: usize,
    pub identity: Option<Arc<RowIdentity>>,
    pub column_name: String,
    pub column_type: Option<String>,
    pub value: Arc<SqliteValue>,
    pub editable: bool,
}

pub struct FilterRuleDraft {
    pub column: String,
    pub op: FilterOp,
    pub value_field: Entity<LineField>,
    pub _sub: Subscription,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DdlDialogKind {
    CreateTable,
    AlterTable { original_table: String },
    RenameTable { old_name: String },
    DropTable { name: String },
    AddColumn { table: String },
    RenameColumn { table: String, old_name: String },
    DropColumn { table: String, column: String },
    CreateIndex { table: String },
    DropIndex { name: String },
    CreateView,
    DropView { name: String },
    CreateTrigger { table: String },
    DropTrigger { name: String },
}

pub struct DdlColumnDraft {
    pub original_name: Option<String>,
    pub name_field: Entity<LineField>,
    pub type_field: Entity<LineField>,
    pub default_field: Entity<LineField>,
    pub check_field: Entity<LineField>,
    pub not_null: bool,
    pub primary_key: bool,
    pub auto_increment: bool,
    pub unique: bool,
}

pub struct DdlFkDraft {
    pub column: String,
    pub ref_table: String,
    pub ref_column: String,
    pub on_delete: Option<String>,
    pub on_update: Option<String>,
}

pub struct DdlDialogState {
    pub kind: DdlDialogKind,
    pub primary_name_field: Entity<LineField>,
    pub secondary_field: Entity<LineField>,
    pub select_sql_field: Entity<TextEditorView>,
    pub columns: Vec<DdlColumnDraft>,
    pub foreign_keys: Vec<DdlFkDraft>,
    pub table_checks: Vec<Entity<LineField>>,
    pub unique_index: bool,
    pub without_rowid: bool,
    pub replace_view: bool,
    pub trigger_timing: String,
    pub trigger_event: String,
    pub selected_columns: Vec<String>,
    pub current_structure: Option<Arc<SqliteTableStructure>>,
    pub error: Option<String>,
}

impl DdlDialogState {
    pub fn preview_sql(&self, cx: &gpui::App) -> anyhow::Result<String> {
        use DdlDialogKind::*;
        let value = |f: &Entity<LineField>| f.read(cx).text().to_owned();
        let optional = |f: &Entity<LineField>| {
            let text = value(f);
            (!text.trim().is_empty()).then_some(text)
        };
        let column = |c: &DdlColumnDraft| sql::ColumnDefSpec {
            name: value(&c.name_field),
            data_type: value(&c.type_field),
            default_value: optional(&c.default_field),
            check_expr: optional(&c.check_field),
            not_null: c.not_null,
            primary_key: c.primary_key,
            auto_increment: c.auto_increment,
            unique: c.unique,
        };
        let name = value(&self.primary_name_field);
        match &self.kind {
            CreateTable | AlterTable { .. } => {
                let target = sql::CreateTableSpec {
                    name,
                    columns: self.columns.iter().map(column).collect(),
                    foreign_keys: self
                        .foreign_keys
                        .iter()
                        .map(|fk| sql::ForeignKeySpec {
                            columns: vec![fk.column.clone()],
                            ref_table: fk.ref_table.clone(),
                            ref_columns: if fk.ref_column.is_empty() {
                                vec![]
                            } else {
                                vec![fk.ref_column.clone()]
                            },
                            on_delete: fk.on_delete.clone(),
                            on_update: fk.on_update.clone(),
                        })
                        .collect(),
                    table_checks: self.table_checks.iter().map(value).collect(),
                    without_rowid: self.without_rowid,
                };
                let AlterTable { original_table } = &self.kind else {
                    return sql::build_create_table_sql(&target);
                };
                let current = self
                    .current_structure
                    .as_deref()
                    .filter(|s| s.name == *original_table)
                    .ok_or_else(|| anyhow::anyhow!("sqlite.work.conflict"))?;
                // The draft represents one column per FK/UNIQUE and no generated
                // expressions. Do not silently strip unrepresentable constraints.
                let ddl = current.ddl.to_ascii_uppercase();
                let unsupported =
                    ddl.split(|c: char| !c.is_alphanumeric() && c != '_')
                        .any(|word| {
                            matches!(
                                word,
                                "CHECK"
                                    | "COLLATE"
                                    | "STRICT"
                                    | "DEFERRABLE"
                                    | "CONFLICT"
                                    | "DESC"
                                    | "MATCH"
                            )
                        });
                let mut keys = BTreeSet::new();
                anyhow::ensure!(
                    !unsupported
                        && !current.columns.iter().any(|c| c.generated)
                        && !current
                            .indexes
                            .iter()
                            .any(|i| i.origin == "u" && i.columns.len() != 1)
                        && current.foreign_keys.iter().all(|fk| keys.insert(fk.id))
                        && current
                            .columns
                            .iter()
                            .filter(|c| c.primary_key > 0)
                            .map(|c| &c.name)
                            .eq(&current.key_columns),
                    "sqlite.ddl.unsupported"
                );
                let renames = self
                    .columns
                    .iter()
                    .zip(&target.columns)
                    .filter_map(|(draft, col)| {
                        let old = draft.original_name.as_ref()?;
                        (old != &col.name).then(|| (old.clone(), col.name.clone()))
                    })
                    .collect::<Vec<_>>();
                sql::build_alter_table_rebuild_sql(current, &target, &renames)
            }
            RenameTable { old_name } => sql::build_rename_table_sql(old_name, &name),
            DropTable { name } => sql::build_drop_table_sql(name),
            AddColumn { table } => {
                let first = self
                    .columns
                    .first()
                    .ok_or_else(|| anyhow::anyhow!("sqlite.work.empty"))?;
                sql::build_add_column_sql(table, &column(first))
            }
            RenameColumn { table, old_name } => {
                sql::build_rename_column_sql(table, old_name, &name)
            }
            DropColumn { table, column } => sql::build_drop_column_sql(table, column),
            CreateIndex { table } => sql::build_create_index_sql(&sql::CreateIndexSpec {
                name,
                table: table.clone(),
                columns: self.selected_columns.clone(),
                unique: self.unique_index,
                where_clause: optional(&self.secondary_field),
            }),
            DropIndex { name } => sql::build_drop_index_sql(name),
            CreateView => sql::build_create_view_sql(&sql::CreateViewSpec {
                name,
                select_sql: self
                    .select_sql_field
                    .read(cx)
                    .buffer()
                    .text_snapshot()
                    .to_string(),
                replace: self.replace_view,
            }),
            DropView { name } => sql::build_drop_view_sql(name),
            CreateTrigger { table } => sql::build_create_trigger_sql(&sql::CreateTriggerSpec {
                name,
                table: table.clone(),
                timing: self.trigger_timing.clone(),
                event: self.trigger_event.clone(),
                body_sql: self
                    .select_sql_field
                    .read(cx)
                    .buffer()
                    .text_snapshot()
                    .to_string(),
                replace: self.replace_view,
            }),
            DropTrigger { name } => sql::build_drop_trigger_sql(name),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlobalSearchMode {
    Objects,
    Data,
}

pub struct GlobalSearchModalState {
    pub mode: GlobalSearchMode,
    pub query_field: Entity<LineField>,
    pub _query_sub: Subscription,
    pub hits: Vec<sql::GlobalSearchHit>,
    pub searching: bool,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompareModalMode {
    SchemaDiff,
    DataCompare,
    Transfer,
}

pub struct CompareModalState {
    pub mode: CompareModalMode,
    pub target_path: Option<PathBuf>,
    pub selected_table: String,
    pub create_if_missing: bool,
    pub schema_report: Option<Arc<sql::SchemaDiffReport>>,
    pub data_report: Option<Arc<sql::DataCompareReport>>,
    pub report_list: gpui::ListState,
    pub transfer_summary: Option<sql::TransferSummary>,
    pub running: bool,
    pub error: Option<String>,
}

pub struct MockModalState {
    pub table: String,
    pub row_count_field: Entity<LineField>,
    pub _row_count_sub: Subscription,
    pub seed_field: Entity<LineField>,
    pub _seed_sub: Subscription,
    pub rules: Vec<sql::MockColumnRule>,
    pub preview_sql: Result<String, String>,
    pub running: bool,
    pub error: Option<String>,
}

pub struct CodegenModalState {
    pub target: sql::CodegenTarget,
    pub structures: Vec<Arc<SqliteTableStructure>>,
    pub output: String,
    pub loading: bool,
    pub error: Option<String>,
}

pub struct ImportModalState {
    pub path: PathBuf,
    pub preview: Arc<ImportPreview>,
    pub table_field: Entity<LineField>,
    pub create_table: bool,
    pub mappings: Vec<ImportColumnMapping>,
    pub progress: Option<ImportProgress>,
    pub running: bool,
    pub error: Option<String>,
}

pub struct RestoreProgressState {
    pub path: PathBuf,
    pub done: usize,
    pub total: usize,
    pub running: bool,
    pub error: Option<String>,
}

pub struct PendingParamPrompt {
    pub inner_id: u64,
    pub sql: String,
    pub params: Vec<(SqlParamSpec, Entity<LineField>)>,
    pub error: Option<String>,
}

pub struct PendingRiskConfirm {
    pub inner_id: u64,
    pub sql: String,
    pub findings: Vec<SqlRiskFinding>,
    pub(crate) history_sql: Option<String>,
}

pub struct TableTabState {
    pub table_name: String,
    pub is_view: bool,
    pub mode: TableViewMode,
    pub structure_detail_tab: StructureDetailTab,
    pub where_field: Entity<LineField>,
    pub _where_sub: Subscription,
    pub applied_where: String,
    pub hidden_columns: BTreeSet<SharedString>,
    pub column_picker_open: bool,
    pub filter_builder_open: bool,
    pub filter_combinator: FilterCombinator,
    pub filter_rules: Vec<FilterRuleDraft>,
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
    pub saved_path: Option<PathBuf>,
    pub dirty: bool,
    pub results: Vec<Arc<SqliteResultSet>>,
    pub result_index: usize,
    pub executed_text: Option<Arc<str>>,
    pub(crate) result_has_params: bool,
    pub editor: Entity<TextEditorView>,
    pub _editor_observer: Subscription,
    pub completion: Option<SqlCompletionResult>,
    pub completion_index: usize,
    pub(crate) completion_location: Option<(u64, usize, u64)>,
    pub(crate) dismissed_completion_version: Option<u64>,
    pub result_mode: QueryResultViewMode,
    pub chart_config: Option<sql::ChartConfig>,
    pub chart_data: Option<sql::ChartSeriesData>,
    pub chart_filter: Option<(String, String)>,
    pub chart_error: Option<String>,
    pub result: Option<Arc<SqliteResultSet>>,
    pub result_grid: Entity<DataGridView>,
    pub _result_grid_sub: Subscription,
    pub explain_rows: Vec<SqliteExplainRow>,
    pub message: Option<String>,
    pub last_error: Option<String>,
    pub last_duration_ms: Option<f64>,
    pub show_history: bool,
}

pub(crate) struct ErScene {
    pub graph: Arc<sql::ErGraph>,
    bounds: Option<(f32, f32, f32, f32)>,
    pub by_name: std::collections::HashMap<String, usize>,
    pub positions: Arc<Vec<(f32, f32)>>,
    pub endpoints: Arc<Vec<(usize, Option<usize>, usize, Option<usize>)>>,
}

impl ErScene {
    pub fn new(graph: sql::ErGraph) -> Self {
        let by_name = graph
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (n.name.clone(), i))
            .collect::<std::collections::HashMap<_, _>>();
        let positions = Arc::new(graph.nodes.iter().map(|n| (n.x, n.y)).collect());
        let anchor = |i: usize, col: &str| {
            graph.nodes[i]
                .columns
                .iter()
                .position(|c| c.name.eq_ignore_ascii_case(col))
        };
        let endpoints = Arc::new(
            graph
                .edges
                .iter()
                .filter_map(|e| {
                    let a = *by_name.get(&e.from_table)?;
                    let b = *by_name.get(&e.to_table)?;
                    Some((a, anchor(a, &e.from_column), b, anchor(b, &e.to_column)))
                })
                .collect(),
        );
        let mut scene = Self {
            graph: Arc::new(graph),
            bounds: None,
            by_name,
            positions,
            endpoints,
        };
        scene.measure_bounds();
        scene
    }

    // Freeze the anchor between layout and reset so dragging an outer card
    // doesn't move every other table under the pointer.
    pub fn measure_bounds(&mut self) {
        self.bounds = self
            .graph
            .nodes
            .iter()
            .zip(self.positions.iter())
            .map(|(node, &(x, y))| (x, y, x + node.width, y + node.height))
            .reduce(|a, b| (a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3)));
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ErCamera {
    pub pan: (f32, f32),
    pub zoom: f32,
}

pub struct ErTabState {
    pub(crate) graph: Option<ErScene>,
    pub(crate) viewport: std::rc::Rc<std::cell::Cell<(f32, f32)>>,
    pub(crate) manual_camera: Option<ErCamera>,
    pub selected_table: Option<String>,
    pub loading: bool,
    pub error: Option<String>,
}

impl ErTabState {
    pub(crate) const MIN_FIT_ZOOM: f32 = 0.45;

    pub(crate) fn camera(&self) -> ErCamera {
        if let Some(camera) = self.manual_camera {
            return camera;
        }
        let (width, height) = self.viewport.get();
        let Some((left, top, right, bottom)) = self
            .graph
            .as_ref()
            .and_then(|g| g.bounds)
            .filter(|_| width > 1. && height > 1.)
        else {
            return ErCamera {
                pan: (0., 0.),
                zoom: 1.,
            };
        };
        // Like the dashboard, fit the graph in the measured canvas. The ER
        // toolbar is outside it, so the only inset is an even card margin.
        let margin = 40_f32.min(width.min(height) * 0.1);
        let zoom = ((width - margin * 2.) / (right - left))
            .min((height - margin * 2. - 2.) / (bottom - top))
            .clamp(Self::MIN_FIT_ZOOM, 1.);
        ErCamera {
            pan: (
                (width - (left + right) * zoom) * 0.5,
                // The card's auto height includes its two 1px borders.
                (height - (top + bottom) * zoom) * 0.5 - 1.,
            ),
            zoom,
        }
    }
}

#[derive(Default)]
pub struct OverviewTabState {
    pub info: Option<sql::SqliteDiagnostics>,
    pub loading: bool,
    pub error: Option<String>,
    pub feedback: Option<(String, bool)>,
    pub viewport_width: std::rc::Rc<std::cell::Cell<f32>>,
}

pub enum InnerTabKind {
    Table(TableTabState),
    Query(QueryTabState),
    ErDiagram(ErTabState),
    Overview(OverviewTabState),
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
            InnerTabKind::ErDiagram(_) | InnerTabKind::Overview(_) => false,
        }
    }
}

#[derive(Clone, Debug)]
pub enum SqliteContextMenuTarget {
    TreeTable {
        name: String,
    },
    TreeView {
        name: String,
    },
    TreeColumn {
        table: String,
        column: String,
    },
    TreeIndex {
        name: String,
        table: Option<String>,
        ddl: Option<String>,
    },
    TreeTrigger {
        name: String,
        ddl: Option<String>,
    },
    TreeEmpty,
    GridCell {
        inner_id: u64,
        is_table: bool,
        row: usize,
        col: usize,
    },
    GridHeader {
        inner_id: u64,
        is_table: bool,
        col: usize,
    },
    InnerTab {
        inner_id: u64,
    },
    ErNode {
        table: String,
    },
    ErCanvas,
}

#[derive(Clone, Debug)]
pub struct SqliteContextMenu {
    pub x: f32,
    pub y: f32,
    pub target: SqliteContextMenuTarget,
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
    pub tools_menu_open: bool,
    pub context_menu: Option<SqliteContextMenu>,
    pub global_search_modal: Option<GlobalSearchModalState>,
    pub compare_modal: Option<CompareModalState>,
    pub mock_modal: Option<MockModalState>,
    pub codegen_modal: Option<CodegenModalState>,
    pub ddl_dialog: Option<DdlDialogState>,
    pub import_modal: Option<ImportModalState>,
    pub restore_progress: Option<RestoreProgressState>,
    pub pending_param_prompt: Option<PendingParamPrompt>,
    pub pending_risk_confirm: Option<PendingRiskConfirm>,
    pub snippets_open: bool,
    pub snippet_title_field: Entity<LineField>,
    pub status_notice: Option<(String, bool)>,
}

impl SqliteTabSession {
    pub(crate) fn close_popovers(&mut self) {
        self.tools_menu_open = false;
        self.context_menu = None;
        self.export_menu_open = false;
        self.pragma_popover_open = false;
        self.snippets_open = false;
    }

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
