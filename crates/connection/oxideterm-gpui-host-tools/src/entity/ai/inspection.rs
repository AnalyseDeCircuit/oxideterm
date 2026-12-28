//! Explicit reads are scoped to the authorized node, not to the visible panel.
use super::*;
use oxideterm_connection_monitor::{self as monitor, ResourceSamplingConfig};
use oxideterm_ssh::SshTransportIdentity;
use serde_json::Value;
use std::sync::OnceLock;
use zeroize::Zeroizing;

// Bound both concurrent requests and retained replies without a polling task.
const MAX_READS: usize = 16;

struct Owner {
    node: NodeId,
    connection: String,
    transport: SshTransportIdentity,
    resource: String,
    gpu: bool,
}

impl Owner {
    fn current(&self, router: &NodeRouter, registry: &SshConnectionRegistry) -> bool {
        let runtime = router.runtime_store();
        runtime.connection_id_for_node(&self.node).as_ref() == Some(&self.connection)
            && runtime
                .host_tool_settings(&self.node)
                .is_some_and(|settings| {
                    resource_enabled(&settings, &self.resource)
                        && (self.resource != "overview" || self.gpu == settings.gpu_enabled)
                })
            && registry.get(&self.connection).is_some_and(|handle| {
                matches!(
                    handle.state(),
                    oxideterm_ssh::ConnectionState::Active | oxideterm_ssh::ConnectionState::Idle
                ) && handle.transport_identity().as_ref() == Some(&self.transport)
            })
    }
}

pub(in crate::entity) struct AiRead {
    owner: Arc<Owner>,
    reply: Arc<OnceLock<Zeroizing<Vec<u8>>>>,
    task: HostCaptureTask,
}

impl Drop for AiRead {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl HostToolsEntity {
    pub fn clear_ai_reads(&mut self) {
        self.ai_reads.clear();
    }

    pub(crate) fn retire_ai_reads(&mut self) {
        if let HostBackend::Desktop(host) = &self.backend {
            self.ai_reads.retain(|read| {
                host.router()
                    .is_some_and(|router| read.owner.current(router, &host.registry))
            });
        }
    }

    fn ai_read_index(
        &self,
        node: &NodeId,
        id: &str,
        transport: &SshTransportIdentity,
        resource: &str,
    ) -> Option<usize> {
        self.ai_reads.iter().position(|read| {
            read.owner.node == *node
                && read.owner.resource == resource
                && read.owner.connection == id
                && read.owner.transport == *transport
        })
    }

    pub(super) fn node_schedule_task(
        &self,
        node: &NodeId,
        id: &str,
        transport: &SshTransportIdentity,
        task_id: &str,
    ) -> Option<ResourceScheduledTask> {
        let HostBackend::Desktop(host) = &self.backend else {
            return None;
        };
        if let Some(i) = self.ai_read_index(node, id, transport, "schedules") {
            // Never substitute older panel metadata for a pending refresh or a removed task.
            let snapshot: ResourceScheduledTaskSnapshot =
                serde_json::from_slice(self.ai_reads[i].reply.get()?).ok()?;
            return snapshot.entries.into_iter().find(|task| task.id == task_id);
        }
        if !host.owns_page_snapshot(node, id, transport) {
            return None;
        }
        self.page_schedule_task(id, task_id)
    }

    /// Return the last snapshot synchronously. An accepted refresh supplies a
    /// subsequent inspection, including when the user is looking at another host.
    pub fn inspect_ai_node(
        &mut self,
        node: &NodeId,
        resource: &str,
        refresh: bool,
        runtime: &HostToolsRuntime,
    ) -> Result<(Value, bool), String> {
        self.retire_ai_reads();
        let HostBackend::Desktop(host) = &self.backend else {
            return Err("Host Tools requires a live SSH node.".into());
        };
        let router = host.router().ok_or("Host Tools is unavailable.")?;
        let settings = router
            .runtime_store()
            .host_tool_settings(node)
            .filter(|s| resource_enabled(s, resource))
            .ok_or("The requested Host Tool is disabled.")?;
        let route = router
            .resolve_connection_now(node)
            .map_err(|_| "The selected SSH node is not currently connected.")?;
        let id = route.connection_id;
        let transport = route
            .handle
            .transport_identity()
            .ok_or("The selected SSH transport is unavailable.")?;
        let index = self.ai_read_index(node, &id, &transport, resource);
        let cached = index
            .and_then(|i| self.ai_reads[i].reply.get())
            .and_then(|bytes| serde_json::from_slice(bytes).ok());
        let snapshot = cached.unwrap_or_else(|| {
            // Only consult panel data owned by this exact route and policy.
            if host.owns_page_snapshot(node, &id, &transport) && settings == self.monitoring {
                self.ai_snapshot(&id, resource)
            } else {
                Value::Null
            }
        });
        if !refresh {
            return Ok((snapshot, false));
        }
        if let Some(i) = index {
            if !self.ai_reads[i].task.is_finished() {
                return Ok((snapshot, false));
            }
            self.ai_reads.remove(i);
        } else if self.ai_reads.len() >= MAX_READS {
            let Some(i) = self.ai_reads.iter().position(|r| r.task.is_finished()) else {
                return Ok((snapshot, false));
            };
            self.ai_reads.remove(i);
        }
        let os = route
            .handle
            .remote_env()
            .map_or_else(|| "Unknown".into(), |env| env.os_type);
        let gpu = resource == "overview" && settings.gpu_enabled;
        let query = if resource == "containers" {
            Query::Inventory(Arc::new(route.handle), os)
        } else {
            Query::command(resource, &os, gpu, HostCommandTarget::Ssh(route.handle))?
        };
        let audit = self.host_tool_audit(
            AuditCaptureKind::Query,
            &id,
            "inspect_host_tools",
            Some(resource),
        );
        let owner = Arc::new(Owner {
            node: node.clone(),
            connection: id,
            transport,
            resource: resource.into(),
            gpu,
        });
        let reply = Arc::new(OnceLock::new());
        let router = router.clone();
        let registry = host.registry.clone();
        let target = owner.clone();
        let result = reply.clone();
        let task = runtime.spawn(async move {
            let current = || target.current(&router, &registry);
            if !current() {
                audit.unavailable();
                return;
            }
            let value = query.capture(&target, current, audit).await;
            if current()
                && let Some(value) = value
                && let Ok(bytes) = serde_json::to_vec(&value)
            {
                let _ = result.set(Zeroizing::new(bytes));
            }
        });
        self.ai_reads.push_back(AiRead { owner, reply, task });
        Ok((snapshot, true))
    }
}

enum Query {
    Inventory(Arc<dyn ResourceSampler>, String),
    Command(HostCommandTarget, String, Duration, usize),
}

impl Query {
    fn command(
        resource: &str,
        os: &str,
        gpu: bool,
        target: HostCommandTarget,
    ) -> Result<Self, String> {
        let (command, timeout, limit) = match resource {
            "overview" | "processes" | "docker" => (
                monitor::build_sample_command_for(
                    os,
                    ResourceSamplingConfig {
                        system: resource == "overview",
                        gpu,
                        processes: resource == "processes",
                        docker: resource == "docker",
                        containers: false,
                        ..Default::default()
                    },
                ),
                monitor::RESOURCE_SAMPLE_TIMEOUT,
                monitor::RESOURCE_MAX_OUTPUT_SIZE,
            ),
            "services" => (
                monitor::build_service_snapshot_command(os).command,
                HOST_SERVICE_SNAPSHOT_TIMEOUT,
                HOST_SERVICE_SNAPSHOT_MAX_OUTPUT_SIZE,
            ),
            "tmux" => (
                build_tmux_snapshot_command(os).command,
                HOST_TMUX_SNAPSHOT_TIMEOUT,
                HOST_TMUX_SNAPSHOT_MAX_OUTPUT_SIZE,
            ),
            "ports" => (
                build_port_snapshot_command(os).command,
                HOST_PORT_SNAPSHOT_TIMEOUT,
                HOST_PORT_SNAPSHOT_MAX_OUTPUT_SIZE,
            ),
            "filesystems" => (
                build_filesystem_snapshot_command(os).command,
                HOST_FILESYSTEM_SNAPSHOT_TIMEOUT,
                HOST_FILESYSTEM_SNAPSHOT_MAX_OUTPUT_SIZE,
            ),
            "packages" => (
                build_package_snapshot_command(os).command,
                HOST_PACKAGE_SNAPSHOT_TIMEOUT,
                HOST_PACKAGE_SNAPSHOT_MAX_OUTPUT_SIZE,
            ),
            "schedules" => (
                build_scheduled_task_snapshot_command(os).command,
                HOST_SCHEDULE_SNAPSHOT_TIMEOUT,
                HOST_SCHEDULE_SNAPSHOT_MAX_OUTPUT_SIZE,
            ),
            "logs" => (
                build_log_snapshot_command(os, LogPreset::All, HOST_LOG_SNAPSHOT_LIMIT)?.command,
                HOST_LOG_SNAPSHOT_TIMEOUT,
                HOST_LOG_SNAPSHOT_MAX_OUTPUT_SIZE,
            ),
            _ => return Err("Unknown Host Tools resource.".into()),
        };
        Ok(Self::Command(target, command, timeout, limit))
    }

    async fn capture(
        self,
        owner: &Owner,
        current: impl Fn() -> bool,
        audit: HostAudit,
    ) -> Option<Value> {
        match self {
            Self::Inventory(sampler, os) => {
                let snapshot = monitor::container::sample_container_inventory_once(
                    sampler.as_ref(),
                    &os,
                    current,
                )
                .await;
                audit.finish(Some(snapshot.is_some()), None, None);
                snapshot.map(|s| s.into_redacted_json())
            }
            Self::Command(target, command, timeout, limit) => {
                let result = target.run_command_capture(&command, timeout, limit).await;
                audit.finish_capture(&result);
                let mut output = result.ok()?;
                let value = if !output.truncated
                    && output.exit_code.unwrap_or_default() == 0
                    && current()
                {
                    parse(&owner.resource, &output.stdout, owner.gpu)
                } else {
                    None
                };
                zeroize_host_snapshot_output(&mut output);
                value
            }
        }
    }
}

fn parse(resource: &str, output: &str, gpu: bool) -> Option<Value> {
    let mut value = match resource {
        "overview" | "processes" => {
            let mut metrics = monitor::parse_resource_metrics(
                output,
                None,
                chrono::Utc::now().timestamp_millis() as u64,
            );
            if resource == "processes" {
                process_metadata(metrics.top_processes)
            } else {
                metrics.top_processes.clear();
                metrics.docker = Default::default();
                metrics.services = Default::default();
                if !gpu {
                    metrics.gpus.clear();
                }
                serde_json::to_value(metrics).ok()?
            }
        }
        "docker" => serde_json::to_value(monitor::parse_docker_snapshot(output)).ok()?,
        "services" => serde_json::to_value(monitor::parse_service_snapshot(output)).ok()?,
        "tmux" => serde_json::to_value(monitor::parse_tmux_snapshot(output)).ok()?,
        "ports" => serde_json::to_value(parse_port_snapshot(output)).ok()?,
        "filesystems" => serde_json::to_value(monitor::parse_filesystem_snapshot(output)).ok()?,
        "packages" => serde_json::to_value(parse_package_snapshot(output)).ok()?,
        "schedules" => serde_json::to_value(monitor::parse_scheduled_task_snapshot(output)).ok()?,
        "logs" => log_metadata(&parse_log_snapshot(output)),
        _ => return None,
    };
    if let Some(message) = value.pointer_mut("/status/error/message") {
        *message = Value::String("<redacted>".into());
    }
    Some(value)
}

#[cfg(test)]
#[gpui::test]
fn schedule_action_uses_the_requesting_nodes_refresh(cx: &mut gpui::TestAppContext) {
    use oxideterm_ssh::{ConnectionConsumer, ConnectionState, RemoteEnvInfo, SshConfig};
    // Park the executor so the test can deliver an inspection without running SSH commands.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let registry = SshConnectionRegistry::default();
    let router = NodeRouter::new(registry.clone());
    let node = NodeId::new("requester");
    let page = NodeId::new("sidebar");
    let handle = registry.acquire(
        SshConfig::default(),
        ConnectionConsumer::NodeRouter(node.0.clone()),
    );
    let id = handle.connection_id();
    handle.set_physical(Arc::new("original"));
    handle.set_remote_env(RemoteEnvInfo {
        os_type: "Linux".into(),
        ..RemoteEnvInfo::unknown()
    });
    registry.mark_state(id, ConnectionState::Active).unwrap();
    for owner in [&node, &page] {
        router.upsert_node(owner.clone(), SshConfig::default());
        router.bind_connection(owner, id).unwrap();
    }
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let host = cx.new(|cx| HostToolsEntity::new(tx, rx, registry, cx));
    host.update(cx, |host, cx| {
        host.set_ssh_consumer_context(router, Arc::new(crate::entity::tests::NoPrompts));
        host.lifecycle_runtime = Some(runtime.handle().clone());
        host.select_connection(id.into(), None, cx);
        host.sync_page_transport(cx);
        assert_eq!(host.node_for_connection(id).as_ref(), Some(&page));
        let (_, accepted) = host
            .inspect_ai_node(&node, "schedules", true, runtime.handle())
            .unwrap();
        assert!(accepted);
        let snapshot = parse(
            "schedules",
            concat!(
                "===SCHEDULED_TASKS===\n__OXIDE_SCHEDULE_CAPABILITY__\tfull\tlinux_systemd\n",
                "ROW\tbackup.timer\tBackup\tsystemd\tdaily\t-\troot\t",
                "yes\tyes\t-\t-\t-\t-\trequester.service\n",
                "ROW\tweekly\tWeekly\tcron\tweekly\t-\tuser\tyes\tyes\t-\t-\t-\t-\t-\n",
                "===SCHEDULED_TASKS_END==="
            ),
            false,
        )
        .unwrap();
        let bytes = Zeroizing::new(serde_json::to_vec(&snapshot).unwrap());
        assert!(host.ai_reads[0].reply.set(bytes).is_ok());
        host.execute_ai_action(
            &node,
            id.into(),
            "schedule",
            "run",
            "backup.timer",
            None,
            cx,
        )
        .unwrap();
        assert_eq!(
            host.host_schedules.action_running.take().unwrap().unit,
            "requester.service"
        );
        assert_eq!(
            host.execute_ai_action(&node, id.into(), "schedule", "enable", "weekly", None, cx),
            Err("The scheduled task action is unsupported or invalid.".into())
        );
        assert!(host.host_schedules.action_running.is_none());
        handle.set_physical(Arc::new("replacement"));
        handle.set_remote_env(RemoteEnvInfo {
            os_type: "Linux".into(),
            ..RemoteEnvInfo::unknown()
        });
        assert_eq!(
            host.execute_ai_action(
                &node,
                id.into(),
                "schedule",
                "run",
                "backup.timer",
                None,
                cx
            ),
            Err("Refresh scheduled tasks before controlling this task.".into())
        );
    });
}

#[test]
fn explicit_tmux_and_log_inspections_use_the_requested_wire_format_and_redact_messages() {
    let Query::Command(_, command, ..) =
        Query::command("tmux", "Linux", false, HostCommandTarget::Local).unwrap()
    else {
        panic!("expected a tmux capture");
    };
    assert!(command.contains("tmux list-sessions"));
    let snapshot = parse(
        "tmux",
        concat!(
            "===TMUX===\n__OXIDE_TMUX_CAPABILITY__\tfull\ttmux_cli\ttmux 3.4\n",
            "SESSION\x1f$1\x1fbuild\x1f2\x1f1\x1f1713990000\x1f1713990300\n===TMUX_END===\n",
        ),
        false,
    )
    .unwrap();
    assert_eq!(snapshot["sessions"][0]["name"], "build");
    let log = parse("logs", concat!(
        "===HOST_LOGS===\n__OXIDE_LOG_CAPABILITY__\tpartial\tmacos_log\n",
        "{\"timestamp\":\"2026-11-07 12:00:00+0800\",\"messageType\":\"Fault\",\"processImagePath\":\"/usr/sbin/example\",\"processID\":42,\"subsystem\":\"com.example.io\",\"eventMessage\":\"private-marker\"}\n",
        "MACOS_LOG_EXIT\t0\n===HOST_LOGS_END==="
    ), false).unwrap();
    assert_eq!(log["sources"][0], "example[42]");
    assert!(!log.to_string().contains("private-marker"));
}
