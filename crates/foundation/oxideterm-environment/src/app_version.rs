// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Runtime host application version registry.
//!
//! Internal workspace library crates stay on a fixed crate version (`0.1.0`)
//! so bumping the release version in `[workspace.package]` does not invalidate
//! Cargo's compile cache across ~90 crates. Entrypoint crates (`oxideterm-gpui-app`,
//! `oxideterm-cli`, `oxideterm-gpui-web`) inherit `version.workspace = true` and
//! register their compiled `CARGO_PKG_VERSION` once at startup via [`init_app_version`].

use std::sync::OnceLock;

/// Fallback SemVer used only when a library crate's unit tests run without an
/// application entrypoint calling [`init_app_version`].
const UNINITIALIZED_FALLBACK_VERSION: &str = "2.5.0";

static APP_VERSION: OnceLock<&'static str> = OnceLock::new();

/// Registers the host application's compiled release version once at startup.
pub fn init_app_version(version: &'static str) {
    let _ = APP_VERSION.set(version);
}

/// Returns the registered host application version, or a valid SemVer fallback
/// in standalone library tests.
pub fn app_version() -> &'static str {
    APP_VERSION
        .get()
        .copied()
        .unwrap_or(UNINITIALIZED_FALLBACK_VERSION)
}
