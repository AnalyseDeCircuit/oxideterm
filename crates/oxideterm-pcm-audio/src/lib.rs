// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

#[cfg(feature = "playback")]
mod capture;
mod host_routing;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(feature = "playback")]
mod playback;
#[cfg(feature = "playback")]
mod queue;

#[cfg(feature = "playback")]
pub use capture::PcmS16LeCapture;
pub use host_routing::{HostAudioRoutingArbiter, HostAudioRoutingLease};
#[cfg(feature = "playback")]
pub use playback::{HostAudioRoutingBridge, PcmS16LePlayback};
