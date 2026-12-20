// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_gpui_terminal::{TerminalAutosuggestCommandRecord, TerminalHistoryStore};
use oxideterm_terminal::command_completion::{
    TerminalCommandSuggestion, TerminalHistoryEntry, TerminalHistorySource,
    put_terminal_history_entry, terminal_history_suggestions,
};
use std::collections::{HashMap, HashSet};

pub fn suggestions(
    input: &str,
    allow_empty_history: bool,
    all: Option<&TerminalHistoryStore>,
    target_label: &str,
    records: impl FnOnce() -> Vec<TerminalAutosuggestCommandRecord>,
    classify_command_risk: impl Fn(&str) -> Option<&'static str>,
) -> Vec<TerminalCommandSuggestion> {
    let query = input.trim_start();
    if query.is_empty() && !allow_empty_history {
        return Vec::new();
    }

    let mut entries: HashMap<String, TerminalHistoryEntry> = HashMap::new();
    let mut origins = HashMap::new();
    let mut seen_ids = HashSet::new();
    if let Some(store) = all {
        for (_, label, history) in store.histories() {
            for (sequence, record) in history.records().into_iter().enumerate() {
                seen_ids.insert(record.command_id.clone());
                let origin = origins
                    .entry(record.command.clone())
                    .or_insert_with(|| (record.finished_at, label.clone()));
                if record.finished_at > origin.0 {
                    *origin = (record.finished_at, label.clone());
                }
                put_terminal_history_entry(
                    &mut entries,
                    record.command,
                    TerminalHistorySource::Runtime,
                    record.finished_at as i64,
                    true,
                    sequence,
                );
            }
        }
    }
    for (sequence, record) in records().into_iter().enumerate() {
        if !seen_ids.insert(record.command_id.clone()) {
            continue;
        }
        origins.insert(
            record.command.clone(),
            (record.finished_at, target_label.to_owned()),
        );
        put_terminal_history_entry(
            &mut entries,
            record.command,
            TerminalHistorySource::Runtime,
            record.finished_at as i64,
            true,
            sequence,
        );
    }

    terminal_history_suggestions(
        input,
        entries,
        all.is_some().then_some(&origins),
        classify_command_risk,
    )
}
