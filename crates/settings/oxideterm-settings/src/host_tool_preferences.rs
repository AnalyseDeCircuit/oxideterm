use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

use crate::{
    CONTAINER_SAMPLING_INTERVAL_PRESETS, GPU_SAMPLING_INTERVAL_PRESETS, HostToolsSettings,
    MONITOR_SAMPLING_INTERVAL_PRESETS, SNAPSHOT_SAMPLING_INTERVAL_PRESETS,
};

/// These keys identify saved overrides across devices, independent of panel order.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostToolId {
    Monitor,
    QuickMonitor,
    Processes,
    Gpu,
    Container,
    Services,
    Logs,
    Ports,
    Tmux,
    Filesystems,
    Schedules,
    Packages,
    Redis,
}

impl HostToolId {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Monitor => "monitor",
            Self::QuickMonitor => "quick_monitor",
            Self::Processes => "processes",
            Self::Gpu => "gpu",
            Self::Container => "container",
            Self::Services => "services",
            Self::Logs => "logs",
            Self::Ports => "ports",
            Self::Tmux => "tmux",
            Self::Filesystems => "filesystems",
            Self::Schedules => "schedules",
            Self::Packages => "packages",
            Self::Redis => "redis",
        }
    }

    pub fn panel_label_key(self) -> &'static str {
        match self {
            Self::Monitor => "sidebar.panels.host_monitor",
            Self::QuickMonitor => "settings_view.connections.host_tools.quick_monitor",
            Self::Gpu => "sidebar.panels.gpu",
            Self::Processes => "sidebar.panels.processes",
            Self::Services => "sidebar.panels.services",
            Self::Logs => "sidebar.panels.logs",
            Self::Tmux => "sidebar.panels.tmux",
            Self::Container => "sidebar.panels.container",
            Self::Ports => "sidebar.panels.ports",
            Self::Schedules => "sidebar.panels.schedules",
            Self::Filesystems => "sidebar.panels.filesystems",
            Self::Packages => "sidebar.panels.packages",
            Self::Redis => "sidebar.panels.redis",
        }
    }

    pub fn interval_presets(self) -> Option<&'static [u64]> {
        match self {
            Self::Monitor | Self::Processes => Some(&MONITOR_SAMPLING_INTERVAL_PRESETS),
            Self::Gpu => Some(&GPU_SAMPLING_INTERVAL_PRESETS),
            Self::Container => Some(&CONTAINER_SAMPLING_INTERVAL_PRESETS),
            Self::Services | Self::Logs | Self::Ports | Self::Filesystems => {
                Some(&SNAPSHOT_SAMPLING_INTERVAL_PRESETS)
            }
            Self::QuickMonitor | Self::Tmux | Self::Schedules | Self::Packages | Self::Redis => {
                None
            }
        }
    }

    fn fields(self, settings: &mut HostToolsSettings) -> (&mut bool, Option<&mut u64>) {
        match self {
            Self::QuickMonitor => (&mut settings.quick_monitor_enabled, None),
            Self::Monitor => (
                &mut settings.monitor_enabled,
                Some(&mut settings.monitor_sampling_interval_secs),
            ),
            Self::Processes => (
                &mut settings.processes_enabled,
                Some(&mut settings.processes_sampling_interval_secs),
            ),
            Self::Gpu => (
                &mut settings.gpu_enabled,
                Some(&mut settings.gpu_sampling_interval_secs),
            ),
            Self::Container => (
                &mut settings.docker_enabled,
                Some(&mut settings.container_sampling_interval_secs),
            ),
            Self::Services => (
                &mut settings.services_enabled,
                Some(&mut settings.services_sampling_interval_secs),
            ),
            Self::Logs => (
                &mut settings.logs_enabled,
                Some(&mut settings.logs_sampling_interval_secs),
            ),
            Self::Ports => (
                &mut settings.ports_enabled,
                Some(&mut settings.ports_sampling_interval_secs),
            ),
            Self::Filesystems => (
                &mut settings.filesystems_enabled,
                Some(&mut settings.filesystems_sampling_interval_secs),
            ),
            Self::Tmux => (&mut settings.tmux_enabled, None),
            Self::Schedules => (&mut settings.schedules_enabled, None),
            Self::Packages => (&mut settings.packages_enabled, None),
            Self::Redis => (&mut settings.redis_enabled, None),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostToolChange {
    Enabled(Option<bool>),
    IntervalSecs(Option<u64>),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostToolOverride {
    #[serde(
        default,
        deserialize_with = "explicit",
        skip_serializing_if = "Option::is_none"
    )]
    pub enabled: Option<bool>,
    #[serde(
        default,
        deserialize_with = "explicit",
        skip_serializing_if = "Option::is_none"
    )]
    pub interval_secs: Option<u64>,
}

// Inheritance is an omitted field. A malformed null must never clear an override.
fn explicit<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "BTreeMap<HostToolId, HostToolOverride>")]
pub struct HostToolOverrides(BTreeMap<HostToolId, HostToolOverride>);

impl TryFrom<BTreeMap<HostToolId, HostToolOverride>> for HostToolOverrides {
    type Error = anyhow::Error;

    fn try_from(values: BTreeMap<HostToolId, HostToolOverride>) -> anyhow::Result<Self> {
        let mut overrides = Self::default();
        for (tool, value) in values {
            if let Some(enabled) = value.enabled {
                overrides.set(tool, HostToolChange::Enabled(Some(enabled)))?;
            }
            if let Some(secs) = value.interval_secs {
                overrides.set(tool, HostToolChange::IntervalSecs(Some(secs)))?;
            }
        }
        Ok(overrides)
    }
}

impl HostToolOverrides {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, tool: HostToolId) -> HostToolOverride {
        self.0.get(&tool).copied().unwrap_or_default()
    }

    pub fn iter(&self) -> impl Iterator<Item = (HostToolId, HostToolOverride)> + '_ {
        self.0.iter().map(|(&tool, &value)| (tool, value))
    }

    pub fn set(&mut self, tool: HostToolId, change: HostToolChange) -> anyhow::Result<bool> {
        let previous = self.get(tool);
        let mut value = previous;
        match change {
            HostToolChange::Enabled(enabled) => value.enabled = enabled,
            HostToolChange::IntervalSecs(secs) => {
                anyhow::ensure!(
                    tool.interval_presets()
                        .is_some_and(|presets| secs.is_none_or(|s| presets.contains(&s))),
                    "Invalid host tool interval"
                );
                value.interval_secs = secs;
            }
        }
        if value == previous {
            return Ok(false);
        }
        if value == HostToolOverride::default() {
            self.0.remove(&tool);
        } else {
            self.0.insert(tool, value);
        }
        Ok(true)
    }

    pub fn apply_to(&self, settings: &mut HostToolsSettings) {
        for (tool, value) in self.iter() {
            let (enabled, interval) = tool.fields(settings);
            if let Some(flag) = value.enabled {
                *enabled = flag;
            }
            if let (Some(secs), Some(field)) = (value.interval_secs, interval) {
                *field = secs;
            }
        }
    }
}
