// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_environment::{ProjectProbeKey, ProjectProbeOutcome};
#[derive(Clone, Debug)]
pub(crate) enum TerminalProjectDelivery {
    Probe {
        key: ProjectProbeKey,
        generation: u64,
        outcome: ProjectProbeOutcome,
    },
}

#[derive(Default)]
pub(crate) struct TerminalProjectPanelState {
    pub(super) open: bool,
    pub(super) query: String,
    pub(super) highlighted_task_id: Option<String>,
}

impl TerminalProjectPanelState {
    pub(super) fn close(&mut self) {
        *self = Self::default();
    }
}
