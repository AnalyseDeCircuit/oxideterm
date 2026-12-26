use super::*;

use gpui::Div;
use oxideterm_gpui_ui::text_input::{TextInputView, text_input_anchor_probe};

#[derive(Clone, Copy)]
enum RowActions {
    Inspect,
    Manage { terminal_available: bool },
}

impl RowActions {
    fn terminal_access(self) -> Option<bool> {
        match self {
            Self::Inspect => None,
            Self::Manage { terminal_available } => Some(terminal_available),
        }
    }
}

impl ContextSidebarTool {
    pub fn from_preference(key: &str) -> Self {
        crate::rail::TOOLS
            .into_iter()
            .find(|tool| oxideterm_settings::HostToolId::from(*tool).as_str() == key)
            .unwrap_or(Self::Monitor)
    }

    pub fn icon(self) -> oxideterm_gpui_ui::icons::LucideIcon {
        use oxideterm_gpui_ui::icons::LucideIcon;
        match self {
            ContextSidebarTool::Monitor => LucideIcon::Activity,
            ContextSidebarTool::Gpu => LucideIcon::Gpu,
            ContextSidebarTool::Processes => LucideIcon::ListTree,
            ContextSidebarTool::Services => LucideIcon::ServerCog,
            ContextSidebarTool::Logs => LucideIcon::FileText,
            ContextSidebarTool::Tmux => LucideIcon::SplitSquareHorizontal,
            ContextSidebarTool::Container => LucideIcon::Container,
            ContextSidebarTool::Ports => LucideIcon::Network,
            ContextSidebarTool::Schedules => LucideIcon::CalendarClock,
            ContextSidebarTool::Filesystems => LucideIcon::HardDrive,
            ContextSidebarTool::Packages => LucideIcon::Package,
            ContextSidebarTool::Redis => LucideIcon::Database,
        }
    }

    pub fn label_key(self) -> &'static str {
        oxideterm_settings::HostToolId::from(self).panel_label_key()
    }
}

impl ContextSidebarTool {
    pub fn sampling_interval_presets(self) -> Option<&'static [u64]> {
        oxideterm_settings::HostToolId::from(self).interval_presets()
    }

    pub fn sampling_interval_secs(
        self,
        settings: &oxideterm_settings::HostToolsSettings,
    ) -> Option<u64> {
        Some(match self {
            Self::Monitor => settings.monitor_sampling_interval_secs,
            Self::Processes => settings.processes_sampling_interval_secs,
            Self::Gpu => settings.gpu_sampling_interval_secs,
            Self::Container => settings.container_sampling_interval_secs,
            Self::Services => settings.services_sampling_interval_secs,
            Self::Logs => settings.logs_sampling_interval_secs,
            Self::Ports => settings.ports_sampling_interval_secs,
            Self::Filesystems => settings.filesystems_sampling_interval_secs,
            Self::Tmux | Self::Schedules | Self::Packages | Self::Redis => return None,
        })
    }

    pub fn set_sampling_interval_secs(
        self,
        settings: &mut oxideterm_settings::HostToolsSettings,
        secs: u64,
    ) {
        use oxideterm_settings::{
            clamp_container_sampling_interval_secs, clamp_gpu_sampling_interval_secs,
            clamp_monitor_sampling_interval_secs, clamp_snapshot_sampling_interval_secs,
        };
        match self {
            Self::Monitor => {
                settings.monitor_sampling_interval_secs =
                    clamp_monitor_sampling_interval_secs(secs);
            }
            Self::Processes => {
                settings.processes_sampling_interval_secs =
                    clamp_monitor_sampling_interval_secs(secs);
            }
            Self::Gpu => {
                settings.gpu_sampling_interval_secs = clamp_gpu_sampling_interval_secs(secs);
            }
            Self::Container => {
                settings.container_sampling_interval_secs =
                    clamp_container_sampling_interval_secs(secs);
            }
            Self::Services => {
                settings.services_sampling_interval_secs =
                    clamp_snapshot_sampling_interval_secs(secs);
            }
            Self::Logs => {
                settings.logs_sampling_interval_secs = clamp_snapshot_sampling_interval_secs(secs);
            }
            Self::Ports => {
                settings.ports_sampling_interval_secs = clamp_snapshot_sampling_interval_secs(secs);
            }
            Self::Filesystems => {
                settings.filesystems_sampling_interval_secs =
                    clamp_snapshot_sampling_interval_secs(secs);
            }
            Self::Tmux | Self::Schedules | Self::Packages | Self::Redis => {}
        }
    }

    pub fn supports_optional_snapshot_polling(self) -> bool {
        matches!(
            self,
            Self::Services | Self::Logs | Self::Ports | Self::Filesystems
        )
    }

    pub fn monitoring_enabled(self, settings: &oxideterm_settings::HostToolsSettings) -> bool {
        match self {
            Self::Monitor => settings.monitor_enabled,
            Self::Gpu => settings.gpu_enabled,
            Self::Processes => settings.processes_enabled,
            Self::Services => settings.services_enabled,
            Self::Logs => settings.logs_enabled,
            Self::Tmux => settings.tmux_enabled,
            Self::Container => settings.docker_enabled,
            Self::Ports => settings.ports_enabled,
            Self::Schedules => settings.schedules_enabled,
            Self::Filesystems => settings.filesystems_enabled,
            Self::Packages => settings.packages_enabled,
            Self::Redis => settings.redis_enabled,
        }
    }

    pub fn set_monitoring_enabled(
        self,
        settings: &mut oxideterm_settings::HostToolsSettings,
        enabled: bool,
    ) {
        // Keep persistence mapping next to the read mapping so new Host Tools cannot drift.
        match self {
            Self::Monitor => settings.monitor_enabled = enabled,
            Self::Gpu => settings.gpu_enabled = enabled,
            Self::Processes => settings.processes_enabled = enabled,
            Self::Services => settings.services_enabled = enabled,
            Self::Logs => settings.logs_enabled = enabled,
            Self::Tmux => settings.tmux_enabled = enabled,
            Self::Container => settings.docker_enabled = enabled,
            Self::Ports => settings.ports_enabled = enabled,
            Self::Schedules => settings.schedules_enabled = enabled,
            Self::Filesystems => settings.filesystems_enabled = enabled,
            Self::Packages => settings.packages_enabled = enabled,
            Self::Redis => settings.redis_enabled = enabled,
        }
    }
}

// Each Host Tools module owns its complete UI and request lifecycle.
pub(crate) mod container;
mod filesystems;
mod gpu;
mod logs;
pub(crate) mod monitor;
mod packages;
mod ports;
pub(crate) mod process;
pub(crate) mod redis;
mod scheduled_tasks;
mod services;
pub(crate) mod snapshot;
pub(crate) mod tmux;
