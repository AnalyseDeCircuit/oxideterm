//! Linear-first matching for user patterns, with opt-in, bounded native backtracking.

mod budget;
mod captures;
mod matching;
#[cfg(test)]
mod tests;

pub use budget::{MatchBudget, RegexProfile};
pub use captures::UserCaptures;
pub use matching::{CapturesAllOutcome, FindAllOutcome};

use std::fmt;
#[cfg(not(target_family = "wasm"))]
use std::sync::Arc;

#[derive(Copy, Clone, Debug, Eq, PartialEq, Default)]
pub struct UserRegexOptions {
    pub case_insensitive: bool,
    pub multi_line: bool,
    pub whole_word: bool,
    pub allow_advanced: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UserRegexError {
    InvalidPattern(String),
    UnsupportedFeature(String),
    PatternTooLarge,
    TooManyCaptures,
    InputTooLarge,
    BacktrackLimit,
    ResourceLimit,
    Cancelled,
    Runtime(String),
}

impl fmt::Display for UserRegexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidPattern(msg) | Self::UnsupportedFeature(msg) | Self::Runtime(msg) => msg,
            Self::PatternTooLarge => "regex pattern exceeds the size limit",
            Self::TooManyCaptures => "too many regex capture groups",
            Self::InputTooLarge => "regex input exceeds the size limit",
            Self::BacktrackLimit => "regex backtrack limit exceeded",
            Self::ResourceLimit => "regex resource limit exceeded",
            Self::Cancelled => "regex search cancelled",
        })
    }
}

impl std::error::Error for UserRegexError {}

#[cfg(not(target_family = "wasm"))]
impl From<fancy_regex::Error> for UserRegexError {
    fn from(error: fancy_regex::Error) -> Self {
        use fancy_regex::{CompileError, Error, RuntimeError};

        match &error {
            Error::RuntimeError(RuntimeError::BacktrackLimitExceeded) => Self::BacktrackLimit,
            Error::RuntimeError(RuntimeError::StackOverflow) => Self::ResourceLimit,
            Error::CompileError(
                CompileError::FeatureNotYetSupported(_) | CompileError::LookBehindNotConst,
            ) => Self::UnsupportedFeature(error.to_string()),
            // In 0.16 the delegate reports its NFA size limit through the inner error.
            Error::CompileError(CompileError::InnerError(e)) if e.size_limit().is_some() => {
                Self::PatternTooLarge
            }
            Error::ParseError(..) | Error::CompileError(_) => {
                Self::InvalidPattern(error.to_string())
            }
            _ => Self::Runtime(error.to_string()),
        }
    }
}

#[derive(Clone, Debug)]
enum Engine {
    Linear(regex::Regex),
    #[cfg(not(target_family = "wasm"))]
    Fancy(Arc<fancy_regex::Regex>),
}

#[derive(Clone, Debug)]
pub struct UserRegex {
    engine: Engine,
    profile: RegexProfile,
}

impl UserRegex {
    pub fn compile(
        pattern: &str,
        options: UserRegexOptions,
        profile: RegexProfile,
    ) -> Result<Self, UserRegexError> {
        let wrapped;
        let pattern = if options.whole_word {
            wrapped = format!(r"\b(?:{pattern})\b");
            &wrapped
        } else {
            pattern
        };

        // Keep existing linear patterns independent of the stricter VM limits.
        // In particular, a compiled-size rejection must never trigger a retry.
        let engine = match regex::RegexBuilder::new(pattern)
            .case_insensitive(options.case_insensitive)
            .multi_line(options.multi_line)
            .unicode(true)
            .size_limit(2 * 1024 * 1024)
            .build()
        {
            Ok(re) => Engine::Linear(re),
            Err(regex::Error::CompiledTooBig(_)) => return Err(UserRegexError::PatternTooLarge),
            Err(regex::Error::Syntax(msg)) => {
                if !options.allow_advanced {
                    return Err(UserRegexError::InvalidPattern(msg));
                }
                if pattern.len() > profile.max_pattern_bytes() {
                    return Err(UserRegexError::PatternTooLarge);
                }
                #[cfg(target_family = "wasm")]
                {
                    let reason = msg.lines().last().unwrap_or_default();
                    if reason.contains("look-around")
                        || reason.contains("backreferences")
                        || pattern.contains("(?P=")
                        || pattern.contains(r"\k<")
                    {
                        return Err(UserRegexError::UnsupportedFeature(msg));
                    }
                    return Err(UserRegexError::InvalidPattern(msg));
                }
                #[cfg(not(target_family = "wasm"))]
                {
                    let re = fancy_regex::RegexBuilder::new(pattern)
                        .case_insensitive(options.case_insensitive)
                        .multi_line(options.multi_line)
                        .backtrack_limit(profile.backtrack_limit())
                        .delegate_size_limit(profile.delegate_size_limit())
                        .delegate_dfa_size_limit(profile.delegate_dfa_size_limit())
                        .build()?;
                    if re.captures_len() > profile.max_captures() + 1 {
                        return Err(UserRegexError::TooManyCaptures);
                    }
                    Engine::Fancy(Arc::new(re))
                }
            }
            Err(error) => return Err(UserRegexError::InvalidPattern(error.to_string())),
        };
        Ok(Self { engine, profile })
    }

    pub fn is_advanced(&self) -> bool {
        match self.engine {
            Engine::Linear(_) => false,
            #[cfg(not(target_family = "wasm"))]
            Engine::Fancy(_) => true,
        }
    }

    pub fn profile(&self) -> RegexProfile {
        self.profile
    }

    pub fn as_linear(&self) -> Option<&regex::Regex> {
        match &self.engine {
            Engine::Linear(re) => Some(re),
            #[cfg(not(target_family = "wasm"))]
            Engine::Fancy(_) => None,
        }
    }
}
