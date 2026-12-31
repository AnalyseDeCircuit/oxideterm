// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Pure domain engine for OxideTerm's built-in SQLite workbench.
//!
//! Owns `rusqlite` connection lifecycle, schema introspection, paginated table
//! browsing, SQL execution, transactionally staged edits, and result export.

pub mod backend;
mod bookmarks;
mod charts;
mod codegen;
mod compare;
mod completion;
mod ddl;
mod edits;
mod engine;
mod er;
mod export;
mod import;
mod mock;
mod model;
mod query;
mod search;
mod snippets;
mod sql_tools;
mod worker;

#[cfg(test)]
mod tests;

pub use backend::SqliteDatabaseBackend;
pub use bookmarks::{
    MAX_RECENT_SQLITE_DATABASES, SqliteBookmarkEntry, SqliteLibraryData, SqliteLibraryStore,
    is_sqlite_database_filename, is_sqlite_database_path,
};
pub use charts::{
    ChartAggregation, ChartConfig, ChartPoint, ChartSeriesData, ChartType, compute_chart_data,
    compute_chart_data_until, export_chart_png, export_chart_svg, infer_chart_config_until,
    infer_default_chart_config,
};
pub use codegen::{CodegenTarget, generate_schema_code};
pub use compare::{
    DataCompareReport, DiffKind, RowDiffEntry, RowDiffKind, SchemaDiffItem, SchemaDiffReport,
    TransferSummary, compare_sqlite_schemas, compare_table_data, transfer_table_data,
};
pub use completion::{SqlCompletionItem, SqlCompletionKind, SqlCompletionResult, complete_sql};
pub use ddl::{
    ColumnDefSpec, CreateIndexSpec, CreateTableSpec, CreateTriggerSpec, CreateViewSpec,
    ForeignKeySpec, SqliteDiagnostics, TableStorageStat, build_add_column_sql,
    build_alter_table_rebuild_sql, build_create_index_sql, build_create_table_sql,
    build_create_trigger_sql, build_create_view_sql, build_drop_column_sql, build_drop_index_sql,
    build_drop_table_sql, build_drop_trigger_sql, build_drop_view_sql, build_rename_column_sql,
    build_rename_table_sql,
};
pub use edits::{GridEdits, GridReader, PendingEditBatch};
pub use engine::{
    SQLITE_HEADER_MAGIC, SqliteDatabase, SqliteOpenMode, SqlitePathValidationError,
    validate_sqlite_file_path,
};
pub use er::{ErColumnNode, ErEdge, ErGraph, ErTableNode, auto_layout_er_graph, export_er_svg};
pub use export::{
    ExportFormat, ExportSource, format_export, write_delimited_field, write_quoted_field,
};
pub use import::{
    ImportColumnMapping, ImportFormat, ImportOptions, ImportPreview, ImportProgress, ImportSummary,
    detect_import_format, preview_import_file,
};
pub use mock::{
    MockColumnRule, MockGenerationSpec, MockPreset, infer_mock_rules, preview_mock_insert_sql,
};
pub use model::{
    RowIdentity, SqliteColumnInfo, SqliteExplainRow, SqliteForeignKeyInfo, SqliteIndexInfo,
    SqliteObjectEntry, SqliteObjectKind, SqlitePragmaInfo, SqliteQueryOutcome, SqliteResultSet,
    SqliteSchemaOverview, SqliteSortDirection, SqliteTableBrowseRequest, SqliteTableStructure,
    SqliteValue, encode_hex, format_value_hex, format_value_pretty_json, looks_like_json,
};
pub use query::{current_statement, quote_sqlite_ident};
pub use search::{
    GlobalSearchHit, GlobalSearchMatchKind, identifier_contains, search_schema_objects,
};
pub use snippets::{SqlSnippet, SqlSnippetLibraryData, SqlSnippetStore};
pub use sql_tools::{
    FilterCombinator, FilterOp, ParsedSql, SqlParamKind, SqlParamSpec, SqlRiskFinding,
    SqlRiskLevel, WhereFilterRule, analyze_sql, build_where_clause, classify_sql_risk,
    extract_sql_params, format_sql, split_sql_statements, substitute_sql_params,
};
pub use worker::{DatabaseWorker, GridRead, OpenedDatabase, SnapshotDir};

fn xml(text: &str) -> String {
    let clean = text.replace(
        |c: char| {
            (c < ' ' && !matches!(c, '\t' | '\n' | '\r')) || matches!(c, '\u{fffe}' | '\u{ffff}')
        },
        "�",
    );
    quick_xml::escape::escape(&clean).into_owned()
}
