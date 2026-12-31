// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Native database workbench for SQLite and external database sessions.
//!
//! Owns tab-scoped SQLite session state, object tree navigation, paginated
//! table browsing and structure inspection, SQL query execution with
//! `TextEditorView`, transactional cell editing, PRAGMA diagnostics, and
//! value inspection across both Modern and Classic shell themes.

mod backend;
mod convert;
mod session;
mod state;
mod view;

pub use session::{InspectorFormat, SqliteTabSession};
pub use state::{SqliteHostRequest, SqliteWorkbenchEntity, SqliteWorkspaceEnvironment};
pub use view::SqliteWorkbenchView;

pub type DatabaseWorkbenchEntity = SqliteWorkbenchEntity;
