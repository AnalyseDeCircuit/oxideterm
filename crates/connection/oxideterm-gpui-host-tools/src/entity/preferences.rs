use super::*;
use oxideterm_settings::{HostToolId, HostToolOverrides, HostToolsSettings};

impl From<ContextSidebarTool> for HostToolId {
    fn from(tool: ContextSidebarTool) -> Self {
        use ContextSidebarTool::*;
        match tool {
            Monitor => Self::Monitor,
            Processes => Self::Processes,
            Gpu => Self::Gpu,
            Container => Self::Container,
            Services => Self::Services,
            Logs => Self::Logs,
            Ports => Self::Ports,
            Tmux => Self::Tmux,
            Filesystems => Self::Filesystems,
            Schedules => Self::Schedules,
            Packages => Self::Packages,
            Redis => Self::Redis,
        }
    }
}

#[derive(Default)]
pub(super) struct ToolPreferences {
    defaults: Option<HostToolsSettings>,
    pub(super) local: HostToolOverrides,
    selected: HostToolOverrides,
    owner: Option<String>,
}

impl HostToolsEntity {
    pub fn global_monitoring(&self) -> &HostToolsSettings {
        self.preferences
            .defaults
            .as_ref()
            .unwrap_or(&self.monitoring)
    }

    pub fn selected_host_config_id(&self) -> Option<String> {
        self.preferences.owner.clone()
    }

    pub fn selected_tool_overrides(&self) -> &HostToolOverrides {
        &self.preferences.selected
    }

    pub fn set_local_host_overrides(&mut self, local: &HostToolOverrides) {
        self.preferences.local.clone_from(local);
    }

    pub(crate) fn set_monitoring_defaults(
        &mut self,
        defaults: HostToolsSettings,
        cx: &mut Context<Self>,
    ) {
        if self.global_monitoring() != &defaults {
            cx.notify();
        }
        self.preferences.defaults = Some(defaults);
        #[cfg(not(target_family = "wasm"))]
        self.retire_ai_reads();
        self.resolve_preferences(cx);
    }

    pub(crate) fn connection_preferences(&self, id: &str) -> (Option<String>, HostToolOverrides) {
        if self.is_local_target(id) {
            return (None, self.preferences.local.clone());
        }
        match &self.backend {
            #[cfg(not(target_family = "wasm"))]
            HostBackend::Desktop(host) => host.preferences(id),
            HostBackend::Bridge(_) => None,
        }
        .unwrap_or_default()
    }

    pub(crate) fn resolve_preferences(&mut self, cx: &mut Context<Self>) {
        let (owner, selected) = self
            .selected_connection_id()
            .map(|id| self.connection_preferences(id))
            .unwrap_or_default();
        let mut effective = self.global_monitoring().clone();
        selected.apply_to(&mut effective);
        let changed = self.preferences.owner != owner || self.preferences.selected != selected;
        if self.preferences.owner != owner {
            self.cancel_page_prompts(cx);
        }
        self.preferences.owner = owner;
        self.preferences.selected = selected;
        if self.monitoring != effective {
            let previous = std::mem::replace(&mut self.monitoring, effective);
            // The selected page owns only the reads it was allowed to start.
            for tool in [
                ContextSidebarTool::Monitor,
                ContextSidebarTool::Processes,
                ContextSidebarTool::Gpu,
                ContextSidebarTool::Container,
                ContextSidebarTool::Services,
                ContextSidebarTool::Logs,
                ContextSidebarTool::Ports,
                ContextSidebarTool::Tmux,
                ContextSidebarTool::Filesystems,
                ContextSidebarTool::Schedules,
                ContextSidebarTool::Packages,
                ContextSidebarTool::Redis,
            ] {
                if tool.monitoring_enabled(&previous) && !tool.monitoring_enabled(&self.monitoring)
                {
                    // Redis retirement owns both the endpoint and its pending reads.
                    if tool != ContextSidebarTool::Redis {
                        self.abort_snapshot_tasks(None, Some(tool));
                        if tool != ContextSidebarTool::Container {
                            self.clear_read_slots(Some(tool), cx);
                        }
                    }
                    self.clear_tool_snapshot(tool, cx);
                    if self.active_tool() == tool {
                        self.cancel_page_prompts(cx);
                        self.resume_read = None;
                    }
                    if tool == ContextSidebarTool::Container {
                        self.retire_container_redis(cx);
                    }
                }
            }
            #[cfg(not(target_family = "wasm"))]
            self.update_snapshot_timeouts();
            cx.notify();
        } else if changed {
            cx.notify();
        }
    }

    pub(crate) fn cancel_page_prompts(&mut self, cx: &mut Context<Self>) {
        self.dismiss_process_confirm(cx);
        self.dismiss_container_confirm(cx);
        self.dismiss_container_input_dialog(cx);
        self.invalidate_container_text_dialog(cx);
        self.dismiss_service_confirm(cx);
        self.dismiss_tmux_input_dialog(cx);
        self.dismiss_tmux_confirm(cx);
        self.dismiss_mux_confirm(cx);
        self.dismiss_mux_input_dialog(cx);
        self.dismiss_mux_read_dialog(cx);
        self.dismiss_mux_sudo_dialog(cx);
        self.dismiss_schedule_confirm(cx);
        self.dismiss_redis_prompts(cx);
        self.ui.host_redis_password = Default::default();
    }

    fn clear_tool_snapshot(&mut self, tool: ContextSidebarTool, cx: &mut Context<Self>) {
        use ContextSidebarTool::*;
        #[cfg(not(target_family = "wasm"))]
        if let HostBackend::Desktop(host) = &mut self.backend {
            host.snapshot_shells.get_mut().remove(&tool);
        }
        match tool {
            Monitor => self.paused_monitor = None,
            Processes => self.ui.host_process_expanded_pid = None,
            Services => {
                self.ui.host_service_expanded_id = None;
                self.host_services.snapshot = None;
                self.host_services.snapshot_connection_id = None;
            }
            Logs => {
                self.host_logs.expanded_index = None;
                self.host_logs.snapshot = None;
                self.host_logs.view = Default::default();
                self.host_logs.snapshot_connection_id = None;
            }
            Ports => {
                self.host_ports.details = Default::default();
                self.host_ports.expanded_index = None;
                self.host_ports.snapshot = None;
                self.host_ports.view = Default::default();
                self.host_ports.snapshot_connection_id = None;
            }
            Schedules => {
                self.host_schedules.details = Default::default();
                self.host_schedules.expanded_index = None;
                self.host_schedules.snapshot = None;
                self.host_schedules.filter_options =
                    oxideterm_connection_monitor::scheduled_task_filter_options(&[]);
                self.host_schedules.view = Default::default();
                self.host_schedules.snapshot_connection_id = None;
            }
            Packages => {
                self.host_packages.details = Default::default();
                self.host_packages.expanded_index = None;
                self.host_packages.snapshot = None;
                self.host_packages.view = Default::default();
                self.host_packages.snapshot_connection_id = None;
            }
            Tmux => {
                self.ui.host_tmux_expanded_window_id = None;
                self.ui.host_tmux_expanded_session_id = None;
                self.host_tmux.snapshot_connection_id = None;
                self.host_tmux.snapshot_target_user = None;
                self.host_tmux.snapshot = None;
                self.host_tmux.mux.clear_host();
            }
            Filesystems => self.host_filesystems = Default::default(),
            Redis => {
                if self.active_tool() == Redis {
                    self.ui.clear_input_focus();
                }
                self.clear_redis_host(cx);
            }
            Gpu => {
                self.host_gpu.snapshot = None;
                self.host_gpu.snapshot_connection_id = None;
                self.host_gpu.expanded_uuid = None;
            }
            Container => self.reset_container_connection_state(cx),
        }
    }

    pub(crate) fn discard_host_snapshots(&mut self, cx: &mut Context<Self>) {
        use ContextSidebarTool::*;
        for tool in [
            Monitor,
            Processes,
            Services,
            Logs,
            Ports,
            Schedules,
            Packages,
            Tmux,
            Filesystems,
            Redis,
            Gpu,
            Container,
        ] {
            self.clear_tool_snapshot(tool, cx);
        }
    }
}
