// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Eternal Terminal v6 network engine.

mod backed;
mod client;
pub mod crypto;
mod forwarding;
pub mod proto;

pub use backed::{BackedReader, BackedWriter};
pub use client::{EtClient, EtClientError};
pub use forwarding::PortForwardManager;
