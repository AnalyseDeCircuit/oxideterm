use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use web_time::{Duration, Instant};

use crate::UserRegexError;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum RegexProfile {
    LoginPrevious,
    TerminalSearch,
    EditorSearch,
}

impl RegexProfile {
    pub const fn max_pattern_bytes(self) -> usize {
        match self {
            Self::LoginPrevious => 1_024,
            Self::TerminalSearch => 2_048,
            Self::EditorSearch => 4_096,
        }
    }

    pub const fn max_captures(self) -> usize {
        match self {
            Self::LoginPrevious | Self::TerminalSearch => 32,
            Self::EditorSearch => 64,
        }
    }

    pub const fn backtrack_limit(self) -> usize {
        match self {
            Self::LoginPrevious => 10_000,
            Self::TerminalSearch => 25_000,
            Self::EditorSearch => 100_000,
        }
    }

    pub const fn delegate_size_limit(self) -> usize {
        match self {
            Self::LoginPrevious => 256 * 1024,
            Self::TerminalSearch => 512 * 1024,
            Self::EditorSearch => 1024 * 1024,
        }
    }

    pub const fn delegate_dfa_size_limit(self) -> usize {
        self.delegate_size_limit()
    }

    pub const fn max_haystack_bytes(self) -> usize {
        match self {
            Self::LoginPrevious => 32 * 1024,
            Self::TerminalSearch => 16 * 1024,
            Self::EditorSearch => 1024 * 1024,
        }
    }

    pub const fn max_hits(self) -> usize {
        match self {
            Self::LoginPrevious => 1,
            Self::TerminalSearch | Self::EditorSearch => 10_000,
        }
    }

    pub const fn max_evals(self) -> usize {
        match self {
            Self::LoginPrevious => self.max_haystack_bytes() + 1,
            // Terminal searches scan many short logical lines under one shared budget.
            Self::TerminalSearch => 250_000,
            Self::EditorSearch => self.max_haystack_bytes() + 1,
        }
    }

    pub const fn soft_deadline(self) -> Duration {
        match self {
            Self::LoginPrevious => Duration::from_millis(250),
            Self::TerminalSearch | Self::EditorSearch => Duration::from_millis(1_000),
        }
    }
}

#[derive(Debug)]
enum CancelSource {
    Flag(Arc<AtomicBool>),
    Generation {
        token: Arc<AtomicU64>,
        expected: u64,
    },
}

impl CancelSource {
    fn is_cancelled(&self) -> bool {
        match self {
            Self::Flag(flag) => flag.load(Ordering::Relaxed),
            Self::Generation { token, expected } => token.load(Ordering::Acquire) != *expected,
        }
    }
}

/// Share one budget across a search. Cancellation and elapsed time are checked
/// between calls; the VM's own backtrack limit bounds a single invocation.
#[derive(Debug)]
pub struct MatchBudget {
    start: Instant,
    soft_deadline: Duration,
    max_evals: usize,
    evals: usize,
    cancel: Option<CancelSource>,
}

impl MatchBudget {
    pub fn for_profile(profile: RegexProfile) -> Self {
        Self {
            start: Instant::now(),
            soft_deadline: profile.soft_deadline(),
            max_evals: profile.max_evals(),
            evals: 0,
            cancel: None,
        }
    }

    pub fn with_cancel(profile: RegexProfile, cancel: Arc<AtomicBool>) -> Self {
        Self {
            cancel: Some(CancelSource::Flag(cancel)),
            ..Self::for_profile(profile)
        }
    }

    pub fn with_generation(profile: RegexProfile, token: Arc<AtomicU64>, expected: u64) -> Self {
        Self {
            cancel: Some(CancelSource::Generation { token, expected }),
            ..Self::for_profile(profile)
        }
    }

    pub fn check(&mut self) -> Result<(), UserRegexError> {
        if self.cancel.as_ref().is_some_and(CancelSource::is_cancelled) {
            return Err(UserRegexError::Cancelled);
        }
        if self.evals >= self.max_evals || self.start.elapsed() >= self.soft_deadline {
            return Err(UserRegexError::ResourceLimit);
        }
        self.evals += 1;
        Ok(())
    }
}
