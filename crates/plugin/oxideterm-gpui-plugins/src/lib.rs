// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Native plugin tasks, managed installations, and GPUI control state.
pub mod database_backend;
pub mod plugin_connections;
pub mod plugin_entity;
pub mod plugin_manager;
pub mod plugin_ui;
pub mod preview;
pub mod terminal_hooks;
#[cfg(test)]
mod tests;
pub mod tool;
pub mod ui_helpers;
use oxideterm_plugin_host_api::runtime as plugin_runtime;
use oxideterm_plugin_registry as plugin_host;
use oxideterm_workspace::delivery;
