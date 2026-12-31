// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Versioned trigger rules and bounded scanning for decoded terminal output.

mod compiler;
mod error;
mod model;
mod previous;
pub use previous::{
    DEFAULT_HISTORY_LINES, LoginPattern, MAX_HISTORY_LINES, OutputHistory, OutputPattern,
    PreviousMatch, compile_login_previous_pattern, login_previous_variable_names, variable_names,
};
mod scanner;
mod store;
mod template;

pub use compiler::{
    CommandVersions, CompiledTriggerSet, TriggerRuleCache, compile_active, compile_login_prompt,
    compile_output_pattern, validate_snapshot,
};
pub use error::TerminalTriggerError;
pub use model::{
    LocalProcessSpec, SavedConnectionKind, SavedConnectionRef, TERMINAL_TRIGGERS_SCHEMA_VERSION,
    TerminalTrigger, TerminalTriggerAction, TerminalTriggerDispatch, TerminalTriggerMatch,
    TerminalTriggerMatchMode, TerminalTriggerMenuItem, TerminalTriggerScope, TerminalTriggerTiming,
    TerminalTriggersSnapshot,
};
pub use scanner::{
    InteractionLine, MAX_LOGICAL_LINE_BYTES, MatchValidity, TerminalTriggerStream, TriggerMatched,
};
pub use store::{
    default_snapshot, load_snapshot, new_trigger_id, now_ms, save_snapshot, terminal_triggers_path,
};
pub use template::{
    ExpandedLocalProcessSpec, ExpandedTriggerAction, expand_command_body, expand_template,
};
