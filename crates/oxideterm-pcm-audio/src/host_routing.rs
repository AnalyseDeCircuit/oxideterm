// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

type ReadyCallback = Box<dyn FnOnce() + Send + 'static>;

/// Process-wide coordinator for macOS `AVAudioRoutingArbiter` leases shared across
/// remote desktop sessions running inside the GUI host process.
pub struct HostAudioRoutingArbiter {
    next_lease_id: AtomicU64,
    state: Mutex<HostRoutingLeaseState<ReadyCallback>>,
}

impl HostAudioRoutingArbiter {
    /// Returns the process-global routing arbiter singleton.
    pub fn shared() -> &'static Self {
        static SHARED: OnceLock<HostAudioRoutingArbiter> = OnceLock::new();
        SHARED.get_or_init(|| Self {
            next_lease_id: AtomicU64::new(1),
            state: Mutex::new(HostRoutingLeaseState::new()),
        })
    }

    /// Allocates an RAII lease that automatically releases arbitration when dropped.
    pub fn lease(&'static self) -> HostAudioRoutingLease {
        let id = self.next_lease_id.fetch_add(1, Ordering::Relaxed);
        HostAudioRoutingLease {
            arbiter: self,
            id,
            active: false,
        }
    }

    fn acquire(&'static self, lease_id: u64, on_ready: ReadyCallback) {
        let decision = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.acquire(lease_id, on_ready)
        };

        // Never invoke AVFAudio or caller callbacks while holding `self.state`;
        // macOS may run completion blocks synchronously on the calling thread.
        match decision {
            AcquireDecision::BeginArbitration { generation } => {
                #[cfg(target_os = "macos")]
                crate::macos::begin_host_playback_arbitration(move || {
                    self.handle_arbitration_complete(generation);
                });
                #[cfg(not(target_os = "macos"))]
                self.handle_arbitration_complete(generation);
            }
            AcquireDecision::WaitPending => {}
            AcquireDecision::ReadyImmediately(callback) => {
                callback();
            }
        }
    }

    fn release(&'static self, lease_id: u64) {
        let decision = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.release(lease_id)
        };

        if decision == ReleaseDecision::LeaveArbitration {
            #[cfg(target_os = "macos")]
            crate::macos::leave_host_playback_arbitration();
        }
    }

    fn handle_arbitration_complete(&'static self, generation: u64) {
        let decision = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state.on_arbitration_complete(generation)
        };

        match decision {
            CompleteDecision::Ready(callbacks) => {
                for callback in callbacks {
                    callback();
                }
            }
            CompleteDecision::LeaveStale => {
                // Re-assert leave if an earlier beginArbitration finished after
                // the final lease was already released.
                #[cfg(target_os = "macos")]
                crate::macos::leave_host_playback_arbitration();
            }
            CompleteDecision::Ignore => {}
        }
    }
}

/// Session-scoped RAII handle into [`HostAudioRoutingArbiter`].
pub struct HostAudioRoutingLease {
    arbiter: &'static HostAudioRoutingArbiter,
    id: u64,
    active: bool,
}

impl HostAudioRoutingLease {
    /// Marks this session as actively playing audio and invokes `on_ready` once
    /// host routing arbitration has completed.
    pub fn acquire(&mut self, on_ready: impl FnOnce() + Send + 'static) {
        self.active = true;
        self.arbiter.acquire(self.id, Box::new(on_ready));
    }

    /// Releases this session's arbitration hold immediately if currently held.
    pub fn release(&mut self) {
        if self.active {
            self.active = false;
            self.arbiter.release(self.id);
        }
    }

    /// Reports whether this session currently holds an active routing lease.
    pub fn is_active(&self) -> bool {
        self.active
    }
}

impl Drop for HostAudioRoutingLease {
    fn drop(&mut self) {
        self.release();
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum HostArbiterPhase {
    Idle,
    Arbitrating { generation: u64 },
    Active { generation: u64 },
}

#[derive(Debug, Eq, PartialEq)]
enum AcquireDecision<F> {
    BeginArbitration { generation: u64 },
    WaitPending,
    ReadyImmediately(F),
}

#[derive(Debug, Eq, PartialEq)]
enum CompleteDecision<F> {
    Ready(Vec<F>),
    LeaveStale,
    Ignore,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ReleaseDecision {
    LeaveArbitration,
    Keep,
}

/// Pure lease reference-counting state machine backing [`HostAudioRoutingArbiter`].
struct HostRoutingLeaseState<F> {
    phase: HostArbiterPhase,
    next_generation: u64,
    active_leases: HashSet<u64>,
    pending_callbacks: HashMap<u64, F>,
}

impl<F> HostRoutingLeaseState<F> {
    fn new() -> Self {
        Self {
            phase: HostArbiterPhase::Idle,
            next_generation: 0,
            active_leases: HashSet::new(),
            pending_callbacks: HashMap::new(),
        }
    }

    fn acquire(&mut self, lease_id: u64, on_ready: F) -> AcquireDecision<F> {
        self.active_leases.insert(lease_id);
        match self.phase {
            HostArbiterPhase::Idle => {
                self.next_generation = self.next_generation.wrapping_add(1).max(1);
                let generation = self.next_generation;
                self.phase = HostArbiterPhase::Arbitrating { generation };
                self.pending_callbacks.insert(lease_id, on_ready);
                AcquireDecision::BeginArbitration { generation }
            }
            HostArbiterPhase::Arbitrating { .. } => {
                self.pending_callbacks.insert(lease_id, on_ready);
                AcquireDecision::WaitPending
            }
            HostArbiterPhase::Active { .. } => {
                self.pending_callbacks.remove(&lease_id);
                AcquireDecision::ReadyImmediately(on_ready)
            }
        }
    }

    fn on_arbitration_complete(&mut self, generation: u64) -> CompleteDecision<F> {
        match self.phase {
            HostArbiterPhase::Arbitrating {
                generation: expected,
            } if expected == generation => {
                if self.active_leases.is_empty() {
                    self.phase = HostArbiterPhase::Idle;
                    self.pending_callbacks.clear();
                    return CompleteDecision::LeaveStale;
                }
                self.phase = HostArbiterPhase::Active { generation };
                let callbacks = self
                    .pending_callbacks
                    .drain()
                    .map(|(_, callback)| callback)
                    .collect();
                CompleteDecision::Ready(callbacks)
            }
            HostArbiterPhase::Idle if self.active_leases.is_empty() => CompleteDecision::LeaveStale,
            _ => CompleteDecision::Ignore,
        }
    }

    fn release(&mut self, lease_id: u64) -> ReleaseDecision {
        self.pending_callbacks.remove(&lease_id);
        let removed = self.active_leases.remove(&lease_id);
        if removed && self.active_leases.is_empty() && !matches!(self.phase, HostArbiterPhase::Idle)
        {
            self.phase = HostArbiterPhase::Idle;
            ReleaseDecision::LeaveArbitration
        } else {
            ReleaseDecision::Keep
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_routing_lease_state_coordinates_shared_sessions_and_stale_completions() {
        let mut state = HostRoutingLeaseState::<&'static str>::new();

        // First active session begins arbitration; a concurrent session joins without re-triggering.
        assert_eq!(
            state.acquire(1, "session-1"),
            AcquireDecision::BeginArbitration { generation: 1 }
        );
        assert_eq!(state.acquire(2, "session-2"), AcquireDecision::WaitPending);

        // Completion wakes every waiting session and transitions to Active.
        let CompleteDecision::Ready(mut woken) = state.on_arbitration_complete(1) else {
            panic!("expected waiting sessions to wake on matching generation");
        };
        woken.sort_unstable();
        assert_eq!(woken, vec!["session-1", "session-2"]);

        // Sessions joining an already-active arbitration are notified immediately.
        assert_eq!(
            state.acquire(3, "session-3"),
            AcquireDecision::ReadyImmediately("session-3")
        );

        // Releasing while other sessions remain active keeps arbitration held; final release leaves.
        assert_eq!(state.release(1), ReleaseDecision::Keep);
        assert_eq!(state.release(2), ReleaseDecision::Keep);
        assert_eq!(state.release(3), ReleaseDecision::LeaveArbitration);
        assert_eq!(state.release(3), ReleaseDecision::Keep);

        // Releasing before completion cancels the callback and leaves; a late completion re-leaves.
        assert_eq!(
            state.acquire(1, "cancelled"),
            AcquireDecision::BeginArbitration { generation: 2 }
        );
        assert_eq!(state.release(1), ReleaseDecision::LeaveArbitration);
        assert_eq!(
            state.on_arbitration_complete(2),
            CompleteDecision::LeaveStale
        );

        // A stale completion must not disturb or prematurely wake a newer arbitration generation.
        assert_eq!(
            state.acquire(1, "old-gen"),
            AcquireDecision::BeginArbitration { generation: 3 }
        );
        assert_eq!(state.release(1), ReleaseDecision::LeaveArbitration);
        assert_eq!(
            state.acquire(1, "new-gen"),
            AcquireDecision::BeginArbitration { generation: 4 }
        );
        assert_eq!(state.on_arbitration_complete(3), CompleteDecision::Ignore);
        assert_eq!(
            state.on_arbitration_complete(4),
            CompleteDecision::Ready(vec!["new-gen"])
        );
    }
}
