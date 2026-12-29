// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::rows::ActiveSessionSidebarRow;
use oxideterm_ssh::NodeId;
use oxideterm_workspace::ActiveSessionStatus;
use std::collections::HashSet;

/// A multi-select batch-delete target. Only rows that own a Remove action can
/// join; synthetic host/user group rows and local rows never participate, so
/// batch deletes stay confined to inactive session records.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum ActiveSessionSelectionTarget {
    Node(NodeId),
    Standalone(String),
    Plugin(String),
}

/// How a click combines with the current row selection. Plain clicks select a
/// single row; modifier clicks mirror the Session Manager semantics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActiveSessionSelectionMode {
    Single,
    Toggle,
    Range,
}

/// Contiguous removable rows between `anchor` and `target` in render order,
/// both endpoints included, or `None` when either endpoint is not part of the
/// visible list (hidden by a collapsed group or the search filter).
pub(super) fn active_session_selection_range(
    visible: &[ActiveSessionSelectionTarget],
    anchor: &ActiveSessionSelectionTarget,
    target: &ActiveSessionSelectionTarget,
) -> Option<Vec<ActiveSessionSelectionTarget>> {
    let anchor_index = visible.iter().position(|candidate| candidate == anchor)?;
    let target_index = visible.iter().position(|candidate| candidate == target)?;
    let (start, end) = if anchor_index <= target_index {
        (anchor_index, target_index)
    } else {
        (target_index, anchor_index)
    };
    Some(visible[start..=end].to_vec())
}

/// Rows that can carry the selection rail: session records in any status plus
/// local rows. Synthetic group rows never participate; in Host view a folded
/// single-member user row rides on its member node instead.
pub(super) fn active_session_row_selection_target(
    row: &ActiveSessionSidebarRow,
) -> Option<ActiveSessionSelectionTarget> {
    if row.group.is_some() {
        return None;
    }
    if let Some(session) = &row.standalone_session {
        return Some(ActiveSessionSelectionTarget::Standalone(
            session.connection_id.clone(),
        ));
    }
    if let Some(session) = &row.plugin_session {
        return Some(ActiveSessionSelectionTarget::Plugin(
            session.instance_id.clone(),
        ));
    }
    Some(ActiveSessionSelectionTarget::Node(row.node_id.clone()))
}

/// Selection targets a batch delete may actually execute. Local rows are
/// workspaces rather than session records, and live sessions must return to
/// Idle/Error before their record can be removed.
pub fn active_session_row_removal_target(
    row: &ActiveSessionSidebarRow,
) -> Option<ActiveSessionSelectionTarget> {
    if row.terminal_group.is_some()
        || !matches!(
            row.node_view.status(),
            ActiveSessionStatus::Idle | ActiveSessionStatus::Error
        )
    {
        return None;
    }
    active_session_row_selection_target(row)
}

/// Execution order for a batch delete: the selection filtered to rows that are
/// still present and still removable, in render order. A target whose row is
/// gone (removed alongside an earlier subtree sibling, or closed elsewhere) or
/// whose session turned active is skipped instead of deleted.
pub(super) fn planned_active_session_removals(
    rows: &[ActiveSessionSidebarRow],
    selection: &HashSet<ActiveSessionSelectionTarget>,
) -> Vec<ActiveSessionSelectionTarget> {
    rows.iter()
        .filter_map(|row| {
            active_session_row_removal_target(row).filter(|target| selection.contains(target))
        })
        .collect()
}
/// Footer feedback for one batch removal: how many targets were deleted and
/// how many selected targets were not (live rows, local rows, or targets that
/// vanished before execution).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ActiveSessionRemovalOutcome {
    pub removed: usize,
    pub skipped: usize,
}

impl ActiveSessionSelectionMode {
    pub fn from_modifiers(modifiers: gpui::Modifiers) -> Self {
        if modifiers.control {
            Self::Toggle
        } else if modifiers.shift {
            Self::Range
        } else {
            Self::Single
        }
    }
}

#[derive(Default)]
pub struct SessionSelection {
    pub selected: HashSet<ActiveSessionSelectionTarget>,
    pub anchor: Option<ActiveSessionSelectionTarget>,
    pub summary: Option<ActiveSessionRemovalOutcome>,
}
impl SessionSelection {
    pub fn apply(
        &mut self,
        target: ActiveSessionSelectionTarget,
        mode: ActiveSessionSelectionMode,
        visible: &[ActiveSessionSelectionTarget],
    ) {
        self.summary = None;
        match mode {
            ActiveSessionSelectionMode::Single => {
                self.selected.clear();
                self.selected.insert(target.clone());
            }
            ActiveSessionSelectionMode::Toggle => {
                if !self.selected.remove(&target) {
                    self.selected.insert(target.clone());
                }
            }
            ActiveSessionSelectionMode::Range => {
                let range = self
                    .anchor
                    .as_ref()
                    .and_then(|anchor| active_session_selection_range(visible, anchor, &target))
                    .unwrap_or_else(|| vec![target.clone()]);
                self.selected.clear();
                self.selected.extend(range);
            }
        }
        self.anchor = Some(target);
    }
    pub fn clear(&mut self) -> bool {
        if self.selected.is_empty() && self.anchor.is_none() && self.summary.is_none() {
            return false;
        }
        self.selected.clear();
        self.anchor = None;
        self.summary = None;
        true
    }
    pub fn prune(&mut self, rows: &[ActiveSessionSidebarRow]) -> bool {
        if self.selected.is_empty() && self.anchor.is_none() {
            return false;
        }
        // Filtering and folding hide live owners; only the unfiltered rows can retire a selection.
        let live: HashSet<_> = rows
            .iter()
            .filter_map(active_session_row_selection_target)
            .collect();
        let before = self.selected.len();
        self.selected.retain(|t| live.contains(t));
        let lost = self.anchor.as_ref().is_some_and(|a| !live.contains(a));
        if lost {
            self.anchor = None;
        }
        lost || self.selected.len() != before
    }
    pub fn plan_removals(
        &self,
        rows: &[ActiveSessionSidebarRow],
    ) -> Vec<ActiveSessionSelectionTarget> {
        planned_active_session_removals(rows, &self.selected)
    }
    pub fn finish_removal(
        &mut self,
        selected: usize,
        removed: usize,
        covered: &HashSet<ActiveSessionSelectionTarget>,
    ) {
        let covered_selected = covered
            .iter()
            .filter(|target| self.selected.contains(target))
            .count();
        let skipped = selected.saturating_sub(removed + covered_selected);
        self.selected.clear();
        self.anchor = None;

        if removed > 0 || skipped > 0 {
            self.summary = Some(ActiveSessionRemovalOutcome { removed, skipped });
        }
    }
}
