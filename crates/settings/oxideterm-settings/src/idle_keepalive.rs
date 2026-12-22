use serde::{Deserialize, Serialize};
use std::{fmt, time::Duration};
use zeroize::{Zeroize, Zeroizing};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum IdleKeepaliveMethod {
    #[default]
    Enter,
    Null,
    Uptime,
    Custom,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TerminalIdleKeepalive {
    pub enabled: bool,
    pub interval_minutes: u8,
    pub method: IdleKeepaliveMethod,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub command: String,
}

impl Default for TerminalIdleKeepalive {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_minutes: 5,
            method: IdleKeepaliveMethod::Enter,
            command: String::new(),
        }
    }
}

impl fmt::Debug for TerminalIdleKeepalive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TerminalIdleKeepalive")
            .field("enabled", &self.enabled)
            .field("interval_minutes", &self.interval_minutes)
            .field("method", &self.method)
            .finish_non_exhaustive()
    }
}

impl Drop for TerminalIdleKeepalive {
    fn drop(&mut self) {
        self.command.zeroize();
    }
}

impl TerminalIdleKeepalive {
    pub const INTERVALS: [u8; 5] = [1, 5, 10, 20, 30];

    pub fn interval(&self) -> Option<Duration> {
        (self.enabled && Self::INTERVALS.contains(&self.interval_minutes))
            .then(|| Duration::from_secs(u64::from(self.interval_minutes) * 60))
    }

    pub fn command_valid(&self) -> bool {
        self.method != IdleKeepaliveMethod::Custom
            || (!self.command.trim().is_empty() && !self.command.contains(['\r', '\n', '\0']))
    }

    pub fn input(&self) -> Option<Zeroizing<String>> {
        self.interval()?;
        if !self.command_valid() {
            return None;
        }
        Some(Zeroizing::new(match self.method {
            IdleKeepaliveMethod::Enter => "\r".into(),
            IdleKeepaliveMethod::Null => "\0".into(),
            IdleKeepaliveMethod::Uptime => " uptime\r".into(),
            IdleKeepaliveMethod::Custom => format!("{}\r", self.command),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_keepalive_rejects_unsafe_intervals_and_incomplete_custom_commands() {
        let legacy = crate::sanitize_settings_value(serde_json::json!({})).unwrap();
        assert!(legacy.settings.terminal.idle_keepalive.input().is_none());
        let mut options = crate::sanitize_settings_value(serde_json::json!({
            "terminal": {"idleKeepalive": {
                "enabled": true, "method": "custom", "command": " check status"
            }}
        }))
        .unwrap()
        .settings
        .terminal
        .idle_keepalive;
        assert_eq!(options.input().unwrap().as_bytes(), b" check status\r");
        for (minutes, seconds) in [(1, 60), (5, 300), (10, 600), (20, 1200), (30, 1800)] {
            options.interval_minutes = minutes;
            assert_eq!(options.interval(), Some(Duration::from_secs(seconds)));
        }
        for minutes in [0, 2, 31] {
            options.interval_minutes = minutes;
            assert!(options.input().is_none(), "unexpected interval {minutes}");
        }
        options.interval_minutes = 1;
        assert!(!format!("{options:?}").contains("check status"));
        for command in ["", " ", "first\rsecond", "first\nsecond", "first\0second"] {
            options.command = command.into();
            assert!(options.input().is_none(), "accepted {command:?}");
        }
    }
}
