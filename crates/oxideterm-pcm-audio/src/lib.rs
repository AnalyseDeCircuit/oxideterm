// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

#[cfg(target_os = "macos")]
mod macos;
mod playback;
mod queue;

pub use playback::PcmS16LePlayback;
