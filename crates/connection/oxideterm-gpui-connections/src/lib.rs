// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Connection form and authentication state shared by the connection surfaces.

#[cfg(not(target_family = "wasm"))]
pub mod active_sessions;
#[cfg(not(target_family = "wasm"))]
pub mod batch_edit;
#[cfg(not(target_family = "wasm"))]
pub mod ble;
#[cfg(not(target_family = "wasm"))]
pub mod configuration;
#[cfg(not(target_family = "wasm"))]
pub mod conversion;
#[cfg(not(target_family = "wasm"))]
pub mod desktop_flow;
#[cfg(not(target_family = "wasm"))]
pub mod diagnostic;
#[cfg(not(target_family = "wasm"))]
pub mod discovery_form;
#[cfg(not(target_family = "wasm"))]
pub mod entity;
mod form_entity;
pub mod form_model;
pub mod form_state;
pub mod icons;
mod input;
#[cfg(not(target_family = "wasm"))]
pub mod launch;
#[cfg(not(target_family = "wasm"))]
pub mod login_actions;
#[cfg(not(target_family = "wasm"))]
pub mod managed_keys;
#[cfg(not(target_family = "wasm"))]
pub mod preflight;
#[cfg(not(target_family = "wasm"))]
pub mod profiles;
#[cfg(not(target_family = "wasm"))]
pub mod progress;
#[cfg(not(target_family = "wasm"))]
pub mod prompts;
#[cfg(not(target_family = "wasm"))]
pub mod proxy_launch;
#[cfg(not(target_family = "wasm"))]
pub mod saved_auth;
pub mod session_manager;
pub mod session_sort;
#[cfg(not(target_family = "wasm"))]
pub mod standalone;
#[cfg(not(target_family = "wasm"))]
pub mod submission;
#[cfg(not(target_family = "wasm"))]
pub mod verified;
pub mod views;
pub use views::{
    NewConnectionSelect, PortableCatalogData, PortableCatalogEvent, PortableCatalogView,
};
#[cfg(not(target_family = "wasm"))]
pub mod workers;

#[cfg(not(target_family = "wasm"))]
pub use ble::BleConnectionWorkerResult;
pub use form_entity::ConnectionFormState;
pub use form_state::{
    ConnectionRouteTarget, EtIpFamily, NewConnectionField, NewConnectionForm,
    NewConnectionProxyHop, NewConnectionTransport, SavedConnectionPromptAction, SshAuthTab,
};
#[cfg(not(target_family = "wasm"))]
pub use launch::{
    EtConnectionOptions, EtJumphostConnectionOptions, SshConnectionIntent,
    SshConnectionWorkerResult, VerifiedEtTerminal,
};
#[cfg(not(target_family = "wasm"))]
pub use prompts::{HostKeyChallenge, KeyboardInteractiveChallenge};
