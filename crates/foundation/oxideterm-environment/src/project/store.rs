// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::HashMap, sync::Arc};

const MAX_CACHED_DIRECTORIES: usize = 64;

use super::model::{ProjectProbeError, ProjectProbeKey, ProjectProbeOutcome, ProjectSnapshot};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProjectProbeState {
    Unknown,
    Loading,
    Ready,
    NoProject,
    CwdUnavailable,
    Error(ProjectProbeError),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectProbeEntry {
    state: ProjectProbeState,
    snapshot: Option<Arc<ProjectSnapshot>>,
    completed: bool,
    last_used: u64,
    generation: u64,
    updated_at_ms: u64,
}

impl ProjectProbeEntry {
    pub fn state(&self) -> &ProjectProbeState {
        &self.state
    }

    pub fn snapshot(&self) -> Option<&ProjectSnapshot> {
        self.snapshot.as_deref()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn updated_at_ms(&self) -> u64 {
        self.updated_at_ms
    }
}

#[derive(Default)]
pub struct ProjectStatusStore {
    entries: HashMap<ProjectProbeKey, ProjectProbeEntry>,
    next_generation: u64,
}

impl ProjectStatusStore {
    pub fn get(&self, key: &ProjectProbeKey) -> Option<&ProjectProbeEntry> {
        self.entries.get(key)
    }

    pub fn snapshot(&self, key: &ProjectProbeKey) -> Option<&ProjectSnapshot> {
        self.get(key).and_then(ProjectProbeEntry::snapshot)
    }

    pub fn shared_snapshot(&self, key: &ProjectProbeKey) -> Option<Arc<ProjectSnapshot>> {
        self.get(key)?.snapshot.clone()
    }

    pub fn touch(&mut self, key: &ProjectProbeKey) {
        if let Some(entry) = self.entries.get_mut(key) {
            self.next_generation = self.next_generation.saturating_add(1);
            entry.last_used = self.next_generation;
        }
    }

    pub fn should_probe(&self, key: &ProjectProbeKey, now_ms: u64, ttl_ms: u64) -> bool {
        match self.entries.get(key) {
            None => true,
            Some(entry) if matches!(entry.state, ProjectProbeState::Loading) => false,
            Some(entry) => now_ms.saturating_sub(entry.updated_at_ms) >= ttl_ms,
        }
    }

    pub fn mark_loading(&mut self, key: ProjectProbeKey, now_ms: u64) -> u64 {
        self.next_generation = self.next_generation.saturating_add(1);
        let generation = self.next_generation;
        self.entries
            .entry(key)
            .and_modify(|entry| {
                entry.state = ProjectProbeState::Loading;
                entry.generation = generation;
                entry.last_used = generation;
                entry.updated_at_ms = now_ms;
            })
            .or_insert(ProjectProbeEntry {
                state: ProjectProbeState::Loading,
                snapshot: None,
                completed: false,
                last_used: generation,
                generation,
                updated_at_ms: now_ms,
            });
        generation
    }

    pub fn finish_probe(
        &mut self,
        key: &ProjectProbeKey,
        generation: u64,
        outcome: ProjectProbeOutcome,
        now_ms: u64,
    ) -> bool {
        self.apply_probe(key, generation, outcome, now_ms, None)
            .is_some()
    }

    /// None rejects a stale result; Some reports whether the visible data changed.
    pub fn apply_probe(
        &mut self,
        key: &ProjectProbeKey,
        generation: u64,
        outcome: ProjectProbeOutcome,
        now_ms: u64,
        active: Option<&ProjectProbeKey>,
    ) -> Option<bool> {
        let entry = self.entries.get_mut(key)?;
        if entry.generation != generation || !matches!(entry.state, ProjectProbeState::Loading) {
            return None;
        }
        let changed = !entry.completed
            || match &outcome {
                ProjectProbeOutcome::Ready(snapshot) => entry.snapshot() != Some(snapshot),
                ProjectProbeOutcome::Error(_) => false,
                _ => entry.snapshot.is_some(),
            };
        match outcome {
            ProjectProbeOutcome::Ready(snapshot) => {
                entry.state = ProjectProbeState::Ready;
                if changed {
                    entry.snapshot = Some(Arc::new(snapshot));
                }
            }
            ProjectProbeOutcome::NoProject => {
                entry.state = ProjectProbeState::NoProject;
                entry.snapshot = None;
            }
            ProjectProbeOutcome::CwdMissing => {
                entry.state = ProjectProbeState::CwdUnavailable;
                entry.snapshot = None;
            }
            ProjectProbeOutcome::Error(error) => {
                entry.state = ProjectProbeState::Error(error);
            }
        }
        entry.updated_at_ms = now_ms;
        entry.completed = true;
        // A burst of in-flight probes can temporarily exceed the budget.
        // Never invalidate their generations or evict the currently visible key.
        if self.entries.len() > MAX_CACHED_DIRECTORIES
            && let Some(oldest) = self
                .entries
                .iter()
                .filter(|(k, v)| {
                    Some(*k) != active && !matches!(v.state, ProjectProbeState::Loading)
                })
                .min_by_key(|(_, v)| v.last_used)
                .map(|(k, _)| k.clone())
        {
            self.entries.remove(&oldest);
        }
        Some(changed)
    }

    pub fn retain_keys(&mut self, keep: impl Fn(&ProjectProbeKey) -> bool) {
        self.entries.retain(|key, _| keep(key));
    }
}

#[cfg(test)]
mod tests {
    use super::super::model::{ProjectFacet, ProjectFacetKind, ProjectProbeScope};
    use super::*;

    fn key() -> ProjectProbeKey {
        ProjectProbeKey::new(ProjectProbeScope::Local, "/repo").unwrap()
    }

    fn snapshot() -> ProjectSnapshot {
        ProjectSnapshot::new(
            "/repo",
            vec![
                ProjectFacet::new(ProjectFacetKind::Cargo, "/repo", "/repo/Cargo.toml", vec![])
                    .unwrap(),
            ],
        )
        .unwrap()
    }

    #[test]
    fn loading_keeps_previous_snapshot_and_rejects_stale_completion() {
        let key = key();
        let mut store = ProjectStatusStore::default();
        let first = store.mark_loading(key.clone(), 0);
        store.finish_probe(&key, first, ProjectProbeOutcome::Ready(snapshot()), 5);

        let second = store.mark_loading(key.clone(), 10);
        let entry = store.get(&key).unwrap();
        assert_eq!(entry.generation(), second);
        assert!(matches!(entry.state(), ProjectProbeState::Loading));
        assert_eq!(entry.snapshot().unwrap().root_path(), "/repo");
        let applied = store.finish_probe(&key, first, ProjectProbeOutcome::NoProject, 11);

        assert!(!applied);
        assert!(matches!(
            store.get(&key).unwrap().state(),
            ProjectProbeState::Loading
        ));
        assert_eq!(store.snapshot(&key).unwrap().root_path(), "/repo");

        let original = store.shared_snapshot(&key).unwrap();
        assert_eq!(
            store.apply_probe(
                &key,
                second,
                ProjectProbeOutcome::Ready(snapshot()),
                12,
                Some(&key)
            ),
            Some(false)
        );
        assert!(Arc::ptr_eq(
            &original,
            &store.shared_snapshot(&key).unwrap()
        ));
        let loading = ProjectProbeKey::new(ProjectProbeScope::Local, "/loading").unwrap();
        let pending = store.mark_loading(loading.clone(), 13);
        for i in 0..MAX_CACHED_DIRECTORIES {
            let other =
                ProjectProbeKey::new(ProjectProbeScope::Local, format!("/other/{i}")).unwrap();
            let generation = store.mark_loading(other.clone(), 14);
            store
                .apply_probe(
                    &other,
                    generation,
                    ProjectProbeOutcome::NoProject,
                    15,
                    Some(&key),
                )
                .unwrap();
        }
        assert_eq!(store.entries.len(), MAX_CACHED_DIRECTORIES);
        assert_eq!(store.snapshot(&key).unwrap().root_path(), "/repo");
        assert!(store.finish_probe(&loading, pending, ProjectProbeOutcome::NoProject, 16));
    }
}
