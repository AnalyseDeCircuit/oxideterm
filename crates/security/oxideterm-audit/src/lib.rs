// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Local audit persistence, independent from notification and window lifetimes.

#[cfg(not(target_family = "wasm"))]
mod export;
#[cfg(not(target_family = "wasm"))]
mod instance;
#[cfg(not(target_family = "wasm"))]
mod key;
#[cfg(not(target_family = "wasm"))]
mod model;
#[cfg(not(target_family = "wasm"))]
mod operation;
#[cfg(not(target_family = "wasm"))]
mod recording;
mod redact;
#[cfg(not(target_family = "wasm"))]
mod scope;
#[cfg(not(target_family = "wasm"))]
mod service;
#[cfg(not(target_family = "wasm"))]
mod store;

#[cfg(not(target_family = "wasm"))]
pub use export::AuditExportFormat;
#[cfg(not(target_family = "wasm"))]
pub use key::{AuditKeyProvider, PlatformAuditKeyProvider};
#[cfg(not(target_family = "wasm"))]
pub use model::*;
#[cfg(not(target_family = "wasm"))]
pub use operation::{AuditContext, AuditOperation, AuditRegistration};
#[cfg(not(target_family = "wasm"))]
pub use recording::*;
pub use redact::{redact, redact_owned};
#[cfg(not(target_family = "wasm"))]
pub use service::{AuditClient, AuditHealth, AuditService, RecordingSink};
#[cfg(not(target_family = "wasm"))]
pub use store::{AuditStore, DurableRecordingFiles, RecordingFiles};
