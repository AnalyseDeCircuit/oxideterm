// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Runtime adapters for saved connection records.
//!
//! This crate owns non-UI conversion from persisted connection/settings state
//! into SSH and RDP runtime configuration. GPUI views keep form state and rendering,
//! while this boundary hydrates secrets only when a runtime session needs them.

mod auth;
pub mod login;
mod mosh;
mod proxy;
pub mod restore;
pub mod routes;
mod runtime_settings;
mod ssh;

pub use auth::{auth_method_from_saved_auth, managed_key_resolver_from_store};
pub use mosh::{auth_method_from_bootstrap_secret, runtime_mosh_config_from_saved};
pub use proxy::{
    rdp_socks_proxy_from_saved_policy, upstream_proxy_config_from_global_settings,
    upstream_proxy_config_from_saved_policy,
};
pub use runtime_settings::{
    reconnect_max_attempts_from_settings, reconnect_timing_from_settings,
    sftp_runtime_settings_from_settings, terminal_backspace_sequence_from_connection,
    terminal_delete_sequence_from_connection, terminal_encoding_from_connection,
    terminal_encoding_from_settings,
};
pub use ssh::{
    imported_proxy_command, proxy_chain_config_from_saved_connection,
    proxy_command_from_saved_connection, proxy_command_from_value, resolve_saved_connection_hop,
    ssh_config_for_saved_connection_hop, ssh_config_from_saved_connection,
    ssh_config_from_saved_connection_with_auth,
    ssh_config_from_saved_connection_with_runtime_secrets,
    ssh_config_from_standalone_sftp_endpoint_with_runtime_secrets,
    ssh_config_from_standalone_sftp_profile_with_runtime_secrets, terminal_open_identity,
};

#[cfg(test)]
mod tests;
