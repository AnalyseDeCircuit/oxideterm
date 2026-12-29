// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Built-in SQLite workbench tab for OxideTerm.
//!
//! Owns tab-scoped SQLite session state, object tree navigation, paginated
//! table browsing and structure inspection, SQL query execution with
//! `TextEditorView`, transactional cell editing, PRAGMA diagnostics, and
//! value inspection across both Modern and Classic shell themes.

mod convert;
mod session;
mod state;
mod view;

pub use session::{InspectorFormat, SqliteTabSession};
pub use state::{SqliteHostRequest, SqliteWorkbenchEntity, SqliteWorkspaceEnvironment};
pub use view::SqliteWorkbenchView;
