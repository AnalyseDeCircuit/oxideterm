// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Desktop SSH session ownership, connection reuse and reconnect coordination.
//! The router owns the transport; the workspace applies effects to its windows.

#![cfg(not(target_family = "wasm"))]

pub mod nodes;
pub mod runtime;
pub mod sessions;
