// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Eternal Terminal SSH bootstrap and private helper process ownership.

#[cfg(feature = "host")]
mod bootstrap;
#[cfg(feature = "host")]
mod session;
mod tunnels;
pub mod wire;

#[cfg(feature = "host")]
pub use bootstrap::{
    DEFAULT_ET_PORT, DEFAULT_ETTERMINAL_EXECUTABLE, EtBootstrapConfig, EtBootstrapContext,
    EtBootstrapError, EtBootstrapResult, EtJumphostBootstrapConfig, bootstrap_et,
};
#[cfg(feature = "host")]
pub use session::{
    EtPluginSessions, EtSessionCancellation, EtSessionClient, EtSessionCommandError,
    EtSessionConfig, EtSessionEvent, EtSessionLease, EtSessionOwner, EtSessionStartError,
    start_et_session,
};
pub use tunnels::{EtTunnelEndpoint, EtTunnelError, EtTunnelSpec};
pub use wire::{
    EtConnectionState, EtCredentialError, EtIpFamily, EtSessionCredentials, EtShutdownOutcome,
    EtTunnelState,
};
