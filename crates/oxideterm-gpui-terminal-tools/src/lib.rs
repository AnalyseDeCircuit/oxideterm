// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

//! Native command bar, its contextual tools and their asynchronous UI state.
pub mod bar;
mod model;
pub mod options;
pub mod suggestions;
pub mod terminal_cwd;
pub mod terminal_git;
mod terminal_project;
pub mod view;

pub use model::{TerminalTools, ToolEvent};
