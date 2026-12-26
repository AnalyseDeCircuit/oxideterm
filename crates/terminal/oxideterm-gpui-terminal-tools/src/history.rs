// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_gpui_terminal::{SharedTerminalCommandHistory, TerminalHistoryStore};
use oxideterm_terminal::command_completion::{
    HistorySearchRow, TerminalCommandSuggestion, TerminalHistoryEntry, TerminalHistorySource,
    ranked_history,
};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(crate) struct HistoryCache {
    sources: Vec<(SharedTerminalCommandHistory, u64, String)>,
    all: bool,
    rows: Vec<HistorySearchRow>,
}
impl crate::TerminalTools {
    pub fn release_history_search(&self) {
        let mut cache = self.history.borrow_mut();
        if !cache.sources.is_empty() {
            *cache = HistoryCache::default();
        }
    }

    pub fn history_suggestions(
        &self,
        input: &str,
        all: Option<&TerminalHistoryStore>,
        target_label: &str,
        active: Option<SharedTerminalCommandHistory>,
        classify: impl Fn(&str) -> Option<&'static str>,
    ) -> Vec<TerminalCommandSuggestion> {
        let mut sources: Vec<_> = all
            .into_iter()
            .flat_map(|s| s.histories())
            .map(|(_, label, h)| {
                let version = h.history_revision();
                (h, version, label)
            })
            .collect();
        let stored = sources.len();
        if let Some(active) = active
            && !sources.iter().any(|(h, ..)| h.same_history(&active))
        {
            let version = active.history_revision();
            sources.push((
                active,
                version,
                if all.is_some() {
                    target_label.to_owned()
                } else {
                    String::new()
                },
            ));
        }
        let mut cache = self.history.borrow_mut();
        // A stored scope may also be the active pane. Aggregate that handle only once.
        if cache.all != all.is_some()
            || sources.len() != cache.sources.len()
            || !sources
                .iter()
                .zip(&cache.sources)
                .all(|((h, v, l), (a, b, c))| h.same_history(a) && v == b && l == c)
        {
            let mut entries = HashMap::new();
            let mut seen = HashSet::new();
            for (i, (h, _, _)) in sources.iter().enumerate() {
                h.visit_history(|sequence, r| {
                    if all.is_some()
                        && sources.len() > stored
                        && !seen.insert(r.command_id.clone())
                        && i >= stored
                    {
                        return;
                    }
                    if r.command.trim().is_empty() {
                        return;
                    }
                    let key = if let Some(value) = entries.get_mut(&r.command) {
                        value
                    } else {
                        entries
                            .entry(r.command.clone())
                            .or_insert((0u64, 0usize, 0usize, i))
                    };
                    if r.finished_at > key.0 || i >= stored {
                        key.3 = i;
                    }
                    key.0 = key.0.max(r.finished_at);
                    key.1 = key.1.saturating_add(1);
                    key.2 = sequence;
                });
            }
            let rows = entries
                .into_iter()
                .map(|(command, (last, uses, sequence, index))| {
                    HistorySearchRow::new(
                        TerminalHistoryEntry {
                            command,
                            source: TerminalHistorySource::Runtime,
                            last_used_at: last as i64,
                            uses,
                            sequence,
                        },
                        all.is_some().then(|| sources[index].2.clone()),
                    )
                })
                .collect();
            *cache = HistoryCache {
                sources,
                all: all.is_some(),
                rows,
            };
        }
        ranked_history(input, &cache.rows, classify)
    }
}

#[cfg(test)]
#[gpui::test]

fn history_ranks_before_risk_checks_and_forgets_removed_commands(cx: &mut gpui::TestAppContext) {
    let tools = crate::model::tests::new_terminal_entity(cx);
    let history = SharedTerminalCommandHistory::from_commands(
        (0..12).map(|i| format!("cmd {i:02}")).collect(),
    );
    tools.read_with(cx, |tools, _| {
        let checks = std::cell::Cell::new(0);
        let get = || {
            tools.history_suggestions("CMD", None, "local", Some(history.clone()), |_| {
                checks.set(checks.get() + 1);
                None
            })
        };
        let labels = get().into_iter().map(|s| s.label).collect::<Vec<_>>();
        assert_eq!(
            labels,
            [
                "cmd 11", "cmd 10", "cmd 09", "cmd 08", "cmd 07", "cmd 06", "cmd 05", "cmd 04"
            ]
        );
        assert_eq!(checks.get(), 8);
        history.remove("cmd 11");
        assert_eq!(get()[0].label, "cmd 10");
    });
}
