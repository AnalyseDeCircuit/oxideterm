// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Shared request and snapshot shapes. The browser supplies its own transport-free rule types.
use std::collections::HashMap;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ForwardingQuickAction {
    Jupyter,
    Tensorboard,
    Vscode,
}

#[derive(Debug)]
pub enum ForwardingRuntimeOperation<ForwardRule, ForwardUpdate> {
    Save {
        rule: ForwardRule,
    },
    Create {
        rule: ForwardRule,
        check_health: bool,
    },
    Update {
        forward_id: String,
        update: ForwardUpdate,
    },
    Delete {
        forward_id: String,
    },
    Stop {
        forward_id: String,
    },
    Restart {
        forward_id: String,
    },
    Quick {
        action: ForwardingQuickAction,
        port: u16,
    },
}

#[derive(Clone, Eq, PartialEq)]
pub struct ForwardingRuntimeSnapshot<ForwardRule, ForwardStats> {
    pub rules: Vec<ForwardRule>,
    pub names: HashMap<String, String>,
    pub stats_by_forward_id: HashMap<String, ForwardStats>,
}
impl<R, S> Default for ForwardingRuntimeSnapshot<R, S> {
    fn default() -> Self {
        Self {
            rules: Vec::new(),
            names: HashMap::new(),
            stats_by_forward_id: HashMap::new(),
        }
    }
}
