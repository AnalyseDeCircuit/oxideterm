// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::sync::{Condvar, Mutex};
use std::time::Instant;

static ACTIVE: Mutex<usize> = Mutex::new(0);
static EMPTY: Condvar = Condvar::new();

/// A process-exit fence, not a cancellation token. Owners stay responsible
/// for closing their own sessions, including already detached reapers.
#[must_use]
pub struct SessionWorker(());

pub fn register() -> SessionWorker {
    *ACTIVE.lock().unwrap() += 1;
    SessionWorker(())
}

impl Drop for SessionWorker {
    fn drop(&mut self) {
        let mut count = ACTIVE.lock().unwrap();
        *count -= 1;
        if *count == 0 {
            EMPTY.notify_all();
        }
    }
}

/// Only called off the UI thread after final shutdown has closed admission.
pub fn remaining_at(deadline: Instant) -> usize {
    let (count, _) = EMPTY
        .wait_timeout_while(
            ACTIVE.lock().unwrap(),
            deadline.saturating_duration_since(Instant::now()),
            |count| *count != 0,
        )
        .unwrap();
    *count
}
