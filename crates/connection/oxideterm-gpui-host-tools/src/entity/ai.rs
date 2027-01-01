use super::*;

#[cfg(not(target_family = "wasm"))]
mod inspection;
#[cfg(not(target_family = "wasm"))]
pub(super) use inspection::AiRead;

impl HostToolsEntity {
    fn ai_tool_allowed(&self, id: &str, resource: &str) -> bool {
        #[cfg(not(target_family = "wasm"))]
        if let HostBackend::Desktop(host) = &self.backend
            && !host.connection_allows_host_tools(id)
        {
            return false;
        }
        if self.selected_connection_id() == Some(id) {
            return resource_enabled(&self.monitoring, resource);
        }
        let mut settings = self.global_monitoring().clone();
        self.connection_preferences(id).1.apply_to(&mut settings);
        resource_enabled(&settings, resource)
    }

    pub fn execute_ai_action(
        &mut self,
        #[cfg(not(target_family = "wasm"))] node: &NodeId,
        connection_id: String,
        resource: &str,
        action: &str,
        entity_id: &str,
        value: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        // Pooled profiles share a transport, but the sidebar cannot grant or
        // revoke the resource permissions of the node authorized for this action.
        #[cfg(not(target_family = "wasm"))]
        let binding = if let HostBackend::Desktop(host) = &self.backend
            && let Some(handle) = host.registry.get(&connection_id)
        {
            host.router_for_node(node, &connection_id)
                .filter(|_| !handle.requires_dedicated_consumers())
                .and_then(|router| router.runtime_store().host_tool_settings(node))
                .filter(|settings| resource_enabled(settings, resource))
                .ok_or("The requested Host Tool is disabled")?;
            Some(
                host.node_action_target(node, &connection_id)
                    .ok_or("The Host Tools connection is unavailable.")?,
            )
        } else {
            None
        };
        #[cfg(not(target_family = "wasm"))]
        let route = binding.as_ref().map(|(target, _)| target);
        #[cfg(target_family = "wasm")]
        let route = None;
        if route.is_none() && !self.ai_tool_allowed(&connection_id, resource) {
            return Err("The requested Host Tool is disabled".into());
        }
        let runtime = self
            .lifecycle_runtime
            .clone()
            .ok_or_else(|| "The Host Tools runtime is unavailable.".to_string())?;
        let notices = match resource {
            "process" => {
                let signal = value.unwrap_or("term").trim().to_ascii_lowercase();
                let action = match (action, signal.as_str()) {
                    ("signal", "term") => ProcessActionKind::Term,
                    ("signal", "kill") => ProcessActionKind::Kill,
                    ("signal", "stop") => ProcessActionKind::Stop,
                    ("signal", "cont") => ProcessActionKind::Cont,
                    _ => return Err("The requested process signal is unsupported.".to_string()),
                };
                self.start_process_action(
                    HostProcessActionRun {
                        connection_id,
                        pid: entity_id.to_string(),
                        action,
                    },
                    route,
                    runtime,
                    cx,
                )
            }
            "docker" => {
                let action = match action {
                    "start" => DockerActionKind::Start,
                    "stop" => DockerActionKind::Stop,
                    "restart" => DockerActionKind::Restart,
                    _ => return Err("The requested Docker action is unsupported.".to_string()),
                };
                self.start_docker_action(
                    HostDockerActionRequest {
                        connection_id,
                        container_id: entity_id.trim().to_string(),
                        container_name: entity_id.trim().to_string(),
                        action,
                    },
                    route,
                    runtime,
                    cx,
                )
            }
            "service" => {
                let action = match action {
                    "start" => ServiceActionKind::Start,
                    "stop" => ServiceActionKind::Stop,
                    "restart" => ServiceActionKind::Restart,
                    "enable" => ServiceActionKind::Enable,
                    "disable" => ServiceActionKind::Disable,
                    _ => return Err("The requested service action is unsupported.".to_string()),
                };
                self.start_service_action(
                    HostServiceActionRequest {
                        connection_id,
                        service_id: entity_id.to_string(),
                        description: entity_id.to_string(),
                        action,
                    },
                    route,
                    runtime,
                    cx,
                )
            }
            "tmux" => {
                let request = HostTmuxActionRun {
                    connection_id: connection_id.clone(),
                    session_id: entity_id.to_string(),
                    session_name: entity_id.to_string(),
                    target_label: entity_id.to_string(),
                };
                match action {
                    "kill_session" | "kill_window" | "kill_pane" => {
                        let destructive_action = match action {
                            "kill_session" => HostTmuxDestructiveAction::KillSession {
                                target: entity_id.to_string(),
                            },
                            "kill_window" => HostTmuxDestructiveAction::KillWindow {
                                target: entity_id.to_string(),
                            },
                            _ => HostTmuxDestructiveAction::KillPane {
                                target: entity_id.to_string(),
                            },
                        };
                        self.start_tmux_action(
                            HostTmuxActionRequest {
                                connection_id,
                                session_id: entity_id.to_string(),
                                session_name: entity_id.to_string(),
                                target_label: entity_id.to_string(),
                                action: destructive_action,
                            },
                            route,
                            runtime,
                            cx,
                        )
                    }
                    "rename_session" | "rename_window" | "send_pane_command" => {
                        let value = value
                            .map(str::trim)
                            .filter(|value| !value.is_empty())
                            .ok_or_else(|| {
                                "The requested tmux action requires a value.".to_string()
                            })?;
                        let os_type = self.connection_os_type(&connection_id).ok_or_else(|| {
                            "The Host Tools connection is unavailable.".to_string()
                        })?;
                        let command = match action {
                            "rename_session" => {
                                build_tmux_rename_session_command(&os_type, entity_id, value)
                            }
                            "rename_window" => {
                                build_tmux_rename_window_command(&os_type, entity_id, value)
                            }
                            _ => build_tmux_send_pane_command(&os_type, entity_id, value),
                        }
                        .map_err(|_| "The requested tmux action is invalid.".to_string())?;
                        self.start_tmux_action_command(command, request, route, runtime, cx)
                    }
                    _ => return Err("The requested tmux action is unsupported.".to_string()),
                }
            }
            "schedule" => {
                let task = match &self.backend {
                    #[cfg(not(target_family = "wasm"))]
                    HostBackend::Desktop(_) if connection_id != LOCAL_HOST_CONNECTION_ID => {
                        binding.as_ref().and_then(|(_, transport)| {
                            self.node_schedule_task(node, &connection_id, transport, entity_id)
                        })
                    }
                    _ => self.page_schedule_task(&connection_id, entity_id),
                }
                .ok_or("Refresh scheduled tasks before controlling this task.")?;
                let scheduled_action = match action {
                    "run" => ScheduledTaskActionKind::RunNow {
                        id: task.id.clone(),
                        unit: task.unit.clone(),
                    },
                    "enable" => ScheduledTaskActionKind::Enable {
                        id: task.id.clone(),
                        source: task.source.clone(),
                    },
                    "disable" => ScheduledTaskActionKind::Disable {
                        id: task.id.clone(),
                        source: task.source.clone(),
                    },
                    _ => {
                        return Err(
                            "The requested scheduled task action is unsupported.".to_string()
                        );
                    }
                };
                self.start_schedule_action(
                    HostScheduleActionRequest {
                        connection_id,
                        task_id: task.id,
                        task_name: task.name,
                        unit: task.unit,
                        action: scheduled_action,
                    },
                    route,
                    runtime,
                    cx,
                )
            }
            _ => return Err("The requested Host Tools resource is unsupported.".to_string()),
        };
        let docker_rejected = resource == "docker" && !notices.is_empty();
        let process_rejected = notices.contains(&HostToolsNotice::ProcessActionFailed);
        let schedule_lost = notices.contains(&HostToolsNotice::ScheduleConnectionMissing);
        let schedule_rejected = notices.contains(&HostToolsNotice::ScheduleActionFailed);
        let target_lost = route.is_some()
            && notices.iter().any(|notice| {
                matches!(
                    notice,
                    HostToolsNotice::ProcessConnectionMissing
                        | HostToolsNotice::ServiceConnectionMissing
                        | HostToolsNotice::TmuxConnectionMissing
                )
            });
        for notice in notices {
            cx.emit(HostToolsEvent::ShowNotice(notice));
        }
        if docker_rejected {
            return Err("The Docker action was not started.".to_string());
        }
        if process_rejected {
            return Err("The process action is unsupported or invalid.".into());
        }
        if schedule_lost {
            return Err("Refresh scheduled tasks before controlling this task.".into());
        }
        if schedule_rejected {
            return Err("The scheduled task action is unsupported or invalid.".into());
        }
        if target_lost {
            return Err("The Host Tools connection is unavailable.".into());
        }
        Ok(())
    }

    fn page_schedule_task(&self, id: &str, task_id: &str) -> Option<ResourceScheduledTask> {
        self.host_schedules
            .snapshot
            .as_ref()
            .filter(|_| self.host_schedules.snapshot_connection_id.as_deref() == Some(id))?
            .entries
            .iter()
            .find(|task| task.id == task_id)
            .cloned()
    }

    pub fn ai_snapshot(&self, connection_id: &str, resource: &str) -> serde_json::Value {
        if !self.ai_tool_allowed(connection_id, resource)
            || self.selected_connection_id() != Some(connection_id)
        {
            return serde_json::Value::Null;
        }
        let latest_metrics = || {
            self.profiler_current(connection_id)
                .and_then(|(metrics, _)| metrics)
        };
        #[cfg(not(target_family = "wasm"))]
        let container_snapshot = || self.profiler_registry.container_snapshot(connection_id);
        #[cfg(target_family = "wasm")]
        let container_snapshot =
            || -> Option<oxideterm_connection_monitor::container::ContainerSamplingSnapshot> {
                None
            };
        match resource {
            "overview" => latest_metrics()
                .map(|mut metrics| {
                    if !self.monitoring.gpu_enabled {
                        metrics.gpus.clear();
                    }
                    if !self.monitoring.docker_enabled {
                        metrics.docker = Default::default();
                    }
                    if !self.monitoring.processes_enabled {
                        metrics.top_processes.clear();
                    } else {
                        for process in &mut metrics.top_processes {
                            process.full_command = None;
                        }
                    }
                    if !self.monitoring.services_enabled {
                        metrics.services = Default::default();
                    }
                    serde_json::to_value(metrics).unwrap_or_default()
                })
                .unwrap_or(serde_json::Value::Null),
            "processes" => latest_metrics()
                .map(|metrics| process_metadata(metrics.top_processes))
                .unwrap_or(serde_json::Value::Null),
            "docker" => latest_metrics()
                .map(|metrics| serde_json::to_value(metrics.docker).unwrap_or_default())
                .unwrap_or(serde_json::Value::Null),
            "containers" => container_snapshot()
                .map(|snapshot| snapshot.into_redacted_json())
                .unwrap_or(serde_json::Value::Null),
            "services" => self
                .host_services
                .snapshot
                .as_deref()
                .filter(|_| {
                    self.host_services.snapshot_connection_id.as_deref() == Some(connection_id)
                })
                .and_then(|snapshot| serde_json::to_value(snapshot).ok())
                .unwrap_or(serde_json::Value::Null),
            "tmux" => self
                .host_tmux
                .snapshot
                .as_deref()
                // Panel snapshots may belong to a selected sudo user, whereas
                // AI routes are authorized only for the login account.
                .filter(|_| {
                    self.host_tmux.snapshot_connection_id.as_deref() == Some(connection_id)
                        && self.host_tmux.snapshot_target_user.is_none()
                })
                .and_then(|snapshot| serde_json::to_value(snapshot).ok())
                .unwrap_or(serde_json::Value::Null),
            "ports" => self
                .host_ports
                .snapshot
                .as_deref()
                .filter(|_| {
                    self.host_ports.snapshot_connection_id.as_deref() == Some(connection_id)
                })
                .and_then(|snapshot| serde_json::to_value(snapshot).ok())
                .unwrap_or(serde_json::Value::Null),
            "filesystems" => self
                .host_filesystems
                .snapshot_for(connection_id)
                .and_then(|snapshot| serde_json::to_value(snapshot).ok())
                .unwrap_or(serde_json::Value::Null),
            "packages" => self
                .host_packages
                .snapshot
                .as_deref()
                .filter(|_| {
                    self.host_packages.snapshot_connection_id.as_deref() == Some(connection_id)
                })
                .and_then(|snapshot| serde_json::to_value(snapshot).ok())
                .unwrap_or(serde_json::Value::Null),
            "schedules" => self
                .host_schedules
                .snapshot
                .as_deref()
                .filter(|_| {
                    self.host_schedules.snapshot_connection_id.as_deref() == Some(connection_id)
                })
                .and_then(|snapshot| serde_json::to_value(snapshot).ok())
                .unwrap_or(serde_json::Value::Null),
            "logs" => self
                .log_snapshot_for(connection_id)
                .as_deref()
                .map(log_metadata)
                .unwrap_or(serde_json::Value::Null),
            _ => serde_json::Value::Null,
        }
    }
}

fn resource_enabled(settings: &oxideterm_settings::HostToolsSettings, resource: &str) -> bool {
    match resource {
        "overview" => settings.monitor_enabled,
        "process" | "processes" => settings.processes_enabled,
        "service" | "services" => settings.services_enabled,
        "containers" | "docker" => settings.docker_enabled,
        "schedule" | "schedules" => settings.schedules_enabled,
        "logs" => settings.logs_enabled,
        "ports" => settings.ports_enabled,
        "filesystems" => settings.filesystems_enabled,
        "packages" => settings.packages_enabled,
        "tmux" => settings.tmux_enabled,
        _ => false,
    }
}

fn process_metadata(mut processes: Vec<ResourceTopProcess>) -> serde_json::Value {
    for process in &mut processes {
        process.full_command = None;
    }
    serde_json::to_value(processes).unwrap_or_default()
}

fn log_metadata(snapshot: &ResourceLogSnapshot) -> serde_json::Value {
    // AI receives bounded log metadata, never raw log messages.
    let mut levels = std::collections::BTreeSet::new();
    let mut sources = std::collections::BTreeSet::new();
    let mut units = std::collections::BTreeSet::new();
    for entry in &snapshot.entries {
        if !entry.level.trim().is_empty() {
            levels.insert(entry.level.clone());
        }
        if !entry.source.trim().is_empty() {
            sources.insert(entry.source.clone());
        }
        if !entry.unit.trim().is_empty() {
            units.insert(entry.unit.clone());
        }
    }
    serde_json::json!({
        "status": snapshot.status,
        "entryCount": snapshot.entries.len(),
        "levels": levels.into_iter().take(32).collect::<Vec<_>>(),
        "sources": sources.into_iter().take(32).collect::<Vec<_>>(),
        "units": units.into_iter().take(32).collect::<Vec<_>>(),
    })
}
