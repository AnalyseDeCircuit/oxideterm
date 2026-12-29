// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Plugin-facing host API projections that do not own GPUI workspace state.

pub mod ai;
pub mod app;
pub mod backend;
pub mod ble;
pub mod bridge;
pub mod capabilities;
pub mod catalog;
pub mod forwarding;
pub mod host_tools;
pub mod ide;
pub mod profiler;
pub mod readonly;
pub mod runtime;
pub mod scp;
pub mod secrets;
pub mod settings;
pub mod sftp;
pub mod ssh_stream;
pub mod sync;
pub mod terminal;
pub mod transfers;
pub mod workspace;

// Both version tests share the process-wide host registration, even when run in parallel.
#[cfg(test)]
const TEST_HOST_VERSION: &str = "9.8.7-test.1";
