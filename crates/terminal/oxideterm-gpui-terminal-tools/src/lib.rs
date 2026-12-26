// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

//! Native command bar, its contextual tools and their asynchronous UI state.
pub mod bar;
pub mod broadcast;
pub mod capture;
pub mod execution;
pub mod history;
pub mod launch;
mod model;
pub mod options;
pub mod privilege;
pub mod session_logs;
pub mod suggestions;
pub mod sync_groups;
pub mod targets;
pub mod terminal_cwd;
pub mod terminal_git;
mod terminal_project;
pub mod triggers;
pub mod view;

pub use model::{TerminalTools, ToolEvent};
