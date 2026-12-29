// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Pure domain engine for OxideTerm's built-in SQLite workbench.
//!
//! Owns `rusqlite` connection lifecycle, schema introspection, paginated table
//! browsing, SQL execution, transactionally staged edits, and result export.

mod bookmarks;
mod completion;
mod edits;
mod engine;
mod export;
mod model;
mod query;

#[cfg(test)]
mod tests;

pub use bookmarks::{
    MAX_RECENT_SQLITE_DATABASES, SqliteBookmarkEntry, SqliteLibraryData, SqliteLibraryStore,
    is_sqlite_database_filename, is_sqlite_database_path,
};
pub use completion::{SqlCompletionItem, SqlCompletionKind, SqlCompletionResult, complete_sql};
pub use edits::{PendingCellUpdate, PendingEditBatch, PendingRowInsert};
pub use engine::{SqliteDatabase, SqliteOpenMode};
pub use export::{ExportFormat, format_export};
pub use model::{
    SqliteColumnInfo, SqliteExplainRow, SqliteForeignKeyInfo, SqliteIndexInfo, SqliteObjectEntry,
    SqliteObjectKind, SqlitePragmaInfo, SqliteQueryOutcome, SqliteResultSet, SqliteSchemaOverview,
    SqliteSortDirection, SqliteTableBrowseRequest, SqliteTableStructure, SqliteValue,
    format_value_hex, format_value_pretty_json, looks_like_json,
};
pub use query::{is_write_statement, quote_sqlite_ident};
