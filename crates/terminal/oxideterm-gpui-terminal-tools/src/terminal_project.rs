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

use oxideterm_environment::{ProjectSnapshot, ProjectTask};
use std::{collections::HashMap, sync::Arc};

pub(super) struct ProjectRows {
    snapshot: Arc<ProjectSnapshot>,
    ordered: Vec<(Arc<ProjectTask>, String)>,
    query: String,
    visible: Arc<[Arc<ProjectTask>]>,
    positions: HashMap<String, usize>,
    pub(super) scroll: gpui::ListState,
}
impl ProjectRows {
    fn new(snapshot: Arc<ProjectSnapshot>) -> Self {
        let ordered = snapshot
            .tasks()
            .into_iter()
            .map(|task| {
                let key = format!(
                    "{}\0{}\0{}",
                    task.label(),
                    task.command(),
                    task.source().display_name()
                )
                .to_ascii_lowercase();
                (Arc::new(task), key)
            })
            .collect();
        Self {
            snapshot,
            ordered,
            query: String::new(),
            visible: Default::default(),
            positions: HashMap::new(),
            scroll: crate::view::panel_list_state(0),
        }
    }
}

#[derive(Default)]
pub(crate) struct TerminalProjectPanelState {
    pub(super) open: bool,
    pub(super) query: String,
    pub(super) highlighted_task_id: Option<String>,
    pub(super) rows: std::cell::RefCell<Option<ProjectRows>>,
}

impl TerminalProjectPanelState {
    pub(super) fn tasks(&self, snapshot: Arc<ProjectSnapshot>) -> Arc<[Arc<ProjectTask>]> {
        let mut cache = self.rows.borrow_mut();
        let fresh = cache
            .as_ref()
            .is_none_or(|r| !Arc::ptr_eq(&snapshot, &r.snapshot));
        if fresh {
            *cache = Some(ProjectRows::new(snapshot));
        }
        let rows = cache.as_mut().unwrap();
        if fresh || rows.query != self.query {
            rows.query.clone_from(&self.query);
            let q = self.query.trim().to_ascii_lowercase();
            rows.visible = rows
                .ordered
                .iter()
                .filter(|(_, s)| s.contains(&q))
                .map(|(t, _)| t.clone())
                .collect();
            rows.positions.clear();
            for (i, t) in rows.visible.iter().enumerate() {
                rows.positions.entry(t.id().to_owned()).or_insert(i);
            }
            rows.scroll = crate::view::panel_list_state(rows.visible.len());
        }
        rows.visible.clone()
    }
    pub(super) fn position(&self) -> Option<usize> {
        self.rows
            .borrow()
            .as_ref()?
            .positions
            .get(self.highlighted_task_id.as_ref()?)
            .copied()
    }
    pub(super) fn close(&mut self) {
        *self = Self::default();
    }
}
