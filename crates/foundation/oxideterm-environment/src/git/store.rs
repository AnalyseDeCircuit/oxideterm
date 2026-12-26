// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use std::{collections::HashMap, sync::Arc};

const MAX_CACHED_DIRECTORIES: usize = 64;

use super::model::{GitProbeError, GitProbeKey, GitProbeOutcome, GitRepositorySnapshot};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum GitProbeState {
    Unknown,
    Loading,
    Ready,
    NotRepository,
    GitUnavailable,
    CwdUnavailable,
    Error(GitProbeError),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GitProbeEntry {
    state: GitProbeState,
    snapshot: Option<Arc<GitRepositorySnapshot>>,
    completed: bool,
    last_used: u64,
    generation: u64,
    updated_at_ms: u64,
}

impl GitProbeEntry {
    pub fn state(&self) -> &GitProbeState {
        &self.state
    }

    pub fn snapshot(&self) -> Option<&GitRepositorySnapshot> {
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
pub struct GitStatusStore {
    entries: HashMap<GitProbeKey, GitProbeEntry>,
    next_generation: u64,
}

impl GitStatusStore {
    pub fn get(&self, key: &GitProbeKey) -> Option<&GitProbeEntry> {
        self.entries.get(key)
    }

    pub fn snapshot(&self, key: &GitProbeKey) -> Option<&GitRepositorySnapshot> {
        self.get(key).and_then(GitProbeEntry::snapshot)
    }

    pub fn shared_snapshot(&self, key: &GitProbeKey) -> Option<Arc<GitRepositorySnapshot>> {
        self.get(key)?.snapshot.clone()
    }

    pub fn touch(&mut self, key: &GitProbeKey) {
        if let Some(entry) = self.entries.get_mut(key) {
            self.next_generation = self.next_generation.saturating_add(1);
            entry.last_used = self.next_generation;
        }
    }

    pub fn should_probe(&self, key: &GitProbeKey, now_ms: u64, ttl_ms: u64) -> bool {
        match self.entries.get(key) {
            None => true,
            Some(entry) if matches!(entry.state, GitProbeState::Loading) => false,
            Some(entry) => now_ms.saturating_sub(entry.updated_at_ms) >= ttl_ms,
        }
    }

    pub fn mark_loading(&mut self, key: GitProbeKey, now_ms: u64) -> u64 {
        self.next_generation = self.next_generation.saturating_add(1);
        let generation = self.next_generation;
        self.entries
            .entry(key)
            .and_modify(|entry| {
                entry.state = GitProbeState::Loading;
                entry.generation = generation;
                entry.last_used = generation;
                entry.updated_at_ms = now_ms;
            })
            .or_insert(GitProbeEntry {
                state: GitProbeState::Loading,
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
        key: &GitProbeKey,
        generation: u64,
        outcome: GitProbeOutcome,
        now_ms: u64,
    ) -> bool {
        self.apply_probe(key, generation, outcome, now_ms, None)
            .is_some()
    }

    /// None rejects a stale result; Some reports whether the visible data changed.
    pub fn apply_probe(
        &mut self,
        key: &GitProbeKey,
        generation: u64,
        outcome: GitProbeOutcome,
        now_ms: u64,
        active: Option<&GitProbeKey>,
    ) -> Option<bool> {
        let entry = self.entries.get_mut(key)?;
        if entry.generation != generation || !matches!(entry.state, GitProbeState::Loading) {
            return None;
        }
        let changed = !entry.completed
            || match &outcome {
                GitProbeOutcome::Ready(snapshot) => entry.snapshot() != Some(snapshot),
                GitProbeOutcome::Error(_) => entry.snapshot.is_some(),
                _ => entry.snapshot.is_some(),
            };
        match outcome {
            GitProbeOutcome::Ready(snapshot) => {
                entry.state = GitProbeState::Ready;
                if changed {
                    entry.snapshot = Some(Arc::new(snapshot));
                }
            }
            GitProbeOutcome::NotRepository => {
                entry.state = GitProbeState::NotRepository;
                entry.snapshot = None;
            }
            GitProbeOutcome::GitUnavailable => {
                entry.state = GitProbeState::GitUnavailable;
                entry.snapshot = None;
            }
            GitProbeOutcome::CwdUnavailable => {
                entry.state = GitProbeState::CwdUnavailable;
                entry.snapshot = None;
            }
            GitProbeOutcome::Error(error) => {
                entry.snapshot = None;
                entry.state = GitProbeState::Error(error);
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
                .filter(|(k, v)| Some(*k) != active && !matches!(v.state, GitProbeState::Loading))
                .min_by_key(|(_, v)| v.last_used)
                .map(|(k, _)| k.clone())
        {
            self.entries.remove(&oldest);
        }
        Some(changed)
    }

    pub fn retain_keys(&mut self, keep: impl Fn(&GitProbeKey) -> bool) {
        self.entries.retain(|key, _| keep(key));
    }
}

#[cfg(test)]
mod tests {
    use super::super::model::{GitBranchIdentity, GitProbeScope};
    use super::*;

    fn key() -> GitProbeKey {
        GitProbeKey::new(GitProbeScope::Local, "/repo").unwrap()
    }

    #[test]
    fn refresh_preserves_snapshot_rejects_stale_completion_and_obeys_ttl() {
        let key = key();
        let mut store = GitStatusStore::default();
        let first = store.mark_loading(key.clone(), 0);
        store.finish_probe(
            &key,
            first,
            GitProbeOutcome::Ready(
                GitRepositorySnapshot::new("/repo", GitBranchIdentity::Branch("main".to_string()))
                    .unwrap(),
            ),
            5,
        );

        let second = store.mark_loading(key.clone(), 10);
        let entry = store.get(&key).unwrap();
        assert_eq!(entry.generation(), second);
        assert!(matches!(entry.state(), GitProbeState::Loading));
        assert_eq!(entry.snapshot().unwrap().branch.display_text(), "main");
        let applied = store.finish_probe(&key, first, GitProbeOutcome::NotRepository, 11);

        assert!(!applied);
        assert!(matches!(
            store.get(&key).unwrap().state(),
            GitProbeState::Loading
        ));
        assert_eq!(store.snapshot(&key).unwrap().branch.display_text(), "main");
        store.finish_probe(&key, second, GitProbeOutcome::NotRepository, 100);

        assert!(!store.should_probe(&key, 150, 1000));
        assert!(store.should_probe(&key, 1200, 1000));
    }
}
