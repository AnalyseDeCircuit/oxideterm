// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::ContextSidebarTool;
use crate::events::{HostToolsNotice, ScheduleActionNoticeKind};
use oxideterm_i18n::I18n;

pub(crate) fn i18n_replace(i18n: &I18n, key: &str, replacements: &[(&str, String)]) -> String {
    let mut text = i18n.t(key);
    for (name, value) in replacements {
        text = text.replace(&format!("{{{{{name}}}}}"), value);
    }
    text
}

pub enum NoticeTone {
    Success,
    Warning,
    Error,
}
impl HostToolsNotice {
    pub fn localized(self, i18n: &I18n) -> (String, NoticeTone) {
        let action_failed = |tool: ContextSidebarTool| {
            (
                i18n_replace(
                    i18n,
                    "sidebar.host_tools_polling.action_failed",
                    &[("tool", i18n.t(tool.label_key()))],
                ),
                NoticeTone::Error,
            )
        };
        match self {
            HostToolsNotice::ActionOutcomeUnknown => (
                i18n.t("sidebar.host_tools_polling.action_outcome_unknown"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::ProcessActionAlreadyRunning
            | HostToolsNotice::DockerActionAlreadyRunning
            | HostToolsNotice::ContainerActionAlreadyRunning
            | HostToolsNotice::ServiceActionAlreadyRunning
            | HostToolsNotice::ServiceLogsAlreadyRunning
            | HostToolsNotice::TmuxActionAlreadyRunning
            | HostToolsNotice::MuxActionAlreadyRunning
            | HostToolsNotice::MuxReadAlreadyRunning
            | HostToolsNotice::ScheduleLogsAlreadyRunning
            | HostToolsNotice::ScheduleActionAlreadyRunning => (
                i18n.t("sidebar.host_tools_polling.busy"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::ProcessInvalidNice => (
                i18n.t("sidebar.host_processes.toast.invalid_nice"),
                NoticeTone::Error,
            ),
            HostToolsNotice::ProcessConnectionMissing
            | HostToolsNotice::DockerConnectionMissing
            | HostToolsNotice::ContainerConnectionMissing
            | HostToolsNotice::ServiceConnectionMissing
            | HostToolsNotice::TmuxConnectionMissing
            | HostToolsNotice::MuxConnectionMissing
            | HostToolsNotice::LogConnectionMissing
            | HostToolsNotice::PortConnectionMissing
            | HostToolsNotice::FilesystemConnectionMissing
            | HostToolsNotice::PackageConnectionMissing
            | HostToolsNotice::ScheduleConnectionMissing => (
                i18n.t("sidebar.host_tools_polling.connection_missing"),
                NoticeTone::Error,
            ),
            HostToolsNotice::ProcessActionFailed
            | HostToolsNotice::ProcessActionFinished {
                succeeded: false, ..
            } => action_failed(ContextSidebarTool::Processes),
            HostToolsNotice::ProcessActionFinished {
                pid,
                succeeded: true,
            } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_processes.toast.action_succeeded",
                    &[("pid", pid)],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::DockerActionFinished {
                container_name,
                succeeded: true,
            } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_docker.toast.action_succeeded",
                    &[("name", container_name)],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::ContainerCopied { label } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_container.toast.copied",
                    &[("name", label)],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::ContainerActionFinished {
                description,
                succeeded: true,
            } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_container.toast.action_succeeded",
                    &[("name", description)],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::DockerActionFailed
            | HostToolsNotice::DockerActionFinished {
                succeeded: false, ..
            }
            | HostToolsNotice::ContainerActionFailed
            | HostToolsNotice::ContainerActionFinished {
                succeeded: false, ..
            } => action_failed(ContextSidebarTool::Container),
            HostToolsNotice::ContainerCaptureFailed => (
                i18n.t("sidebar.host_container.toast.capture_failed"),
                NoticeTone::Error,
            ),
            HostToolsNotice::ServiceActionFailed
            | HostToolsNotice::ServiceActionFinished {
                succeeded: false, ..
            } => action_failed(ContextSidebarTool::Services),
            HostToolsNotice::ServiceLogsFailed => (
                i18n.t("sidebar.host_services.toast.logs_failed"),
                NoticeTone::Error,
            ),
            HostToolsNotice::ServiceActionFinished {
                description,
                succeeded: true,
            } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_services.toast.action_succeeded",
                    &[("name", description)],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::SnapshotAlreadyRunning => (
                i18n.t("sidebar.host_tools_polling.refreshing"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::TmuxSnapshotLoaded { count } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_tmux.toast.snapshot_loaded",
                    &[("count", count.to_string())],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::TmuxInputRequired => (
                i18n.t("sidebar.host_tmux.toast.input_required"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::MuxActionFailed
            | HostToolsNotice::TmuxActionFailed
            | HostToolsNotice::TmuxActionFinished {
                succeeded: false, ..
            } => action_failed(ContextSidebarTool::Tmux),
            HostToolsNotice::TmuxActionFinished {
                target_label,
                succeeded: true,
            } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_tmux.toast.action_succeeded",
                    &[("target", target_label)],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::MuxReadFailed => (
                i18n.t("sidebar.multiplexer.toast.read_failed"),
                NoticeTone::Error,
            ),
            HostToolsNotice::MuxActionSucceeded { target_label } => (
                i18n_replace(
                    i18n,
                    "sidebar.multiplexer.toast.action_succeeded",
                    &[("target", target_label)],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::LogSnapshotLoaded { count } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_logs.toast.snapshot_loaded",
                    &[("count", count.to_string())],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::LogUnavailable => {
                (i18n.t("sidebar.host_logs.unavailable"), NoticeTone::Warning)
            }
            HostToolsNotice::PortSnapshotLoaded { count } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_ports.toast.snapshot_loaded",
                    &[("count", count.to_string())],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::PortKillCommandCopied { command } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_ports.toast.kill_command_copied",
                    &[("command", command)],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::PortEndpointCopied { endpoint } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_ports.toast.copied_endpoint",
                    &[("endpoint", endpoint)],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::FilesystemSnapshotLoaded { count } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_filesystems.toast.snapshot_loaded",
                    &[("count", count.to_string())],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::FilesystemPathCopied { path } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_filesystems.toast.copied_path",
                    &[("path", path)],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::PackageSnapshotLoaded { count } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_packages.toast.snapshot_loaded",
                    &[("count", count.to_string())],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::PackageInspectUnsupported { manager } => {
                let manager_label = if manager.trim().is_empty() {
                    "—".to_string()
                } else {
                    manager
                };
                (
                    i18n_replace(
                        i18n,
                        "sidebar.host_packages.toast.inspect_unsupported",
                        &[("manager", manager_label)],
                    ),
                    NoticeTone::Error,
                )
            }
            HostToolsNotice::PackageNameCopied { package_name } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_packages.toast.copied_name",
                    &[("name", package_name)],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::PackageIdCopied { package_id } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_packages.toast.copied_id",
                    &[("id", package_id)],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::PackageUninstallUnsupported { manager } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_packages.toast.uninstall_unsupported",
                    &[("manager", manager)],
                ),
                NoticeTone::Warning,
            ),
            HostToolsNotice::PackageUpgradeUnsupported { manager } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_packages.toast.upgrade_unsupported",
                    &[("manager", manager)],
                ),
                NoticeTone::Error,
            ),
            HostToolsNotice::ScheduleSnapshotLoaded { count } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_schedules.toast.snapshot_loaded",
                    &[("count", count.to_string())],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::ScheduleLogsFailed => (
                i18n.t("sidebar.host_schedules.toast.logs_failed"),
                NoticeTone::Error,
            ),
            HostToolsNotice::ScheduleActionFailed
            | HostToolsNotice::ScheduleActionFinished {
                succeeded: false, ..
            } => action_failed(ContextSidebarTool::Schedules),
            HostToolsNotice::ScheduleActionFinished {
                kind,
                task_name,
                succeeded: true,
            } => {
                let message_key = match kind {
                    ScheduleActionNoticeKind::RunNow => {
                        "sidebar.host_schedules.toast.run_now_started"
                    }
                    ScheduleActionNoticeKind::Enable => {
                        "sidebar.host_schedules.toast.enable_succeeded"
                    }
                    ScheduleActionNoticeKind::Disable => {
                        "sidebar.host_schedules.toast.disable_succeeded"
                    }
                };
                (
                    i18n_replace(i18n, message_key, &[("name", task_name)]),
                    NoticeTone::Success,
                )
            }
            HostToolsNotice::RedisKeyCopied { key } => (
                i18n_replace(i18n, "sidebar.host_redis.toast.key_copied", &[("key", key)]),
                NoticeTone::Success,
            ),
            HostToolsNotice::RedisValueCopied { key } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_redis.toast.value_copied",
                    &[("key", key)],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::RedisValueCopyFailed { key } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_redis.toast.value_copy_failed",
                    &[("key", key)],
                ),
                NoticeTone::Error,
            ),
            HostToolsNotice::RedisKeyDeleted { key } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_redis.toast.key_deleted",
                    &[("key", key)],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::RedisKeyRenamed { key } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_redis.toast.key_renamed",
                    &[("key", key)],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::RedisValueSet { key } => (
                i18n_replace(i18n, "sidebar.host_redis.toast.value_set", &[("key", key)]),
                NoticeTone::Success,
            ),
            HostToolsNotice::RedisTtlUpdated { key } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_redis.toast.ttl_updated",
                    &[("key", key)],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::RedisKeyCreated { key } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_redis.toast.key_created",
                    &[("key", key)],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::RedisPrefixDeleteIncomplete => (
                i18n.t("sidebar.host_redis.toast.prefix_delete_incomplete"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::RedisKeyActionFailed { message } => (message, NoticeTone::Error),
            HostToolsNotice::RedisValueEditCapped => (
                i18n.t("sidebar.host_redis.value.edit_capped"),
                NoticeTone::Error,
            ),
            HostToolsNotice::RedisValueEditUnsupported => (
                i18n.t("sidebar.host_redis.value.edit_unsupported"),
                NoticeTone::Error,
            ),
        }
    }
}
