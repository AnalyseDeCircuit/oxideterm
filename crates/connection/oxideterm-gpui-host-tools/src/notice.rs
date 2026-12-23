// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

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
        match self {
            HostToolsNotice::ActionOutcomeUnknown => (
                i18n.t("sidebar.host_tools_polling.action_outcome_unknown"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::ProcessActionAlreadyRunning => (
                i18n.t("sidebar.host_processes.toast.action_already_running"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::ProcessInvalidNice => (
                i18n.t("sidebar.host_processes.toast.invalid_nice"),
                NoticeTone::Error,
            ),
            HostToolsNotice::ProcessConnectionMissing => (
                i18n.t("sidebar.host_processes.toast.connection_missing"),
                NoticeTone::Error,
            ),
            HostToolsNotice::ProcessPartialSupport { os_type } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_processes.toast.partial_support",
                    &[("os", os_type)],
                ),
                NoticeTone::Warning,
            ),
            HostToolsNotice::ProcessActionFailed => (
                i18n.t("sidebar.host_processes.toast.action_failed"),
                NoticeTone::Error,
            ),
            HostToolsNotice::ProcessActionFinished { pid, succeeded } => {
                if succeeded {
                    (
                        i18n_replace(
                            i18n,
                            "sidebar.host_processes.toast.action_succeeded",
                            &[("pid", pid)],
                        ),
                        NoticeTone::Success,
                    )
                } else {
                    (
                        i18n.t("sidebar.host_processes.toast.action_failed"),
                        NoticeTone::Error,
                    )
                }
            }
            HostToolsNotice::DockerActionAlreadyRunning => (
                i18n.t("sidebar.host_docker.toast.action_already_running"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::DockerConnectionMissing => (
                i18n.t("sidebar.host_docker.toast.connection_missing"),
                NoticeTone::Error,
            ),
            HostToolsNotice::DockerActionFailed => (
                i18n.t("sidebar.host_docker.toast.action_failed"),
                NoticeTone::Error,
            ),
            HostToolsNotice::DockerActionFinished {
                container_name,
                succeeded,
            } => {
                if succeeded {
                    (
                        i18n_replace(
                            i18n,
                            "sidebar.host_docker.toast.action_succeeded",
                            &[("name", container_name)],
                        ),
                        NoticeTone::Success,
                    )
                } else {
                    (
                        i18n.t("sidebar.host_docker.toast.action_failed"),
                        NoticeTone::Error,
                    )
                }
            }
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
                succeeded,
            } => {
                if succeeded {
                    (
                        i18n_replace(
                            i18n,
                            "sidebar.host_container.toast.action_succeeded",
                            &[("name", description)],
                        ),
                        NoticeTone::Success,
                    )
                } else {
                    (
                        i18n.t("sidebar.host_container.toast.action_failed"),
                        NoticeTone::Error,
                    )
                }
            }
            HostToolsNotice::ContainerActionAlreadyRunning => (
                i18n.t("sidebar.host_container.toast.action_already_running"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::ContainerConnectionMissing => (
                i18n.t("sidebar.host_container.toast.connection_missing"),
                NoticeTone::Error,
            ),
            HostToolsNotice::ContainerActionFailed => (
                i18n.t("sidebar.host_container.toast.action_failed"),
                NoticeTone::Error,
            ),
            HostToolsNotice::ContainerCaptureFailed => (
                i18n.t("sidebar.host_container.toast.capture_failed"),
                NoticeTone::Error,
            ),
            HostToolsNotice::ServiceActionAlreadyRunning => (
                i18n.t("sidebar.host_services.toast.action_already_running"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::ServiceLogsAlreadyRunning => (
                i18n.t("sidebar.host_services.toast.logs_already_running"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::ServiceConnectionMissing => (
                i18n.t("sidebar.host_services.toast.connection_missing"),
                NoticeTone::Error,
            ),
            HostToolsNotice::ServicePartialSupport { os_type } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_services.toast.partial_support",
                    &[("os", os_type)],
                ),
                NoticeTone::Warning,
            ),
            HostToolsNotice::ServiceActionFailed => (
                i18n.t("sidebar.host_services.toast.action_failed"),
                NoticeTone::Error,
            ),
            HostToolsNotice::ServiceLogsFailed => (
                i18n.t("sidebar.host_services.toast.logs_failed"),
                NoticeTone::Error,
            ),
            HostToolsNotice::ServiceActionFinished {
                description,
                succeeded,
            } => {
                if succeeded {
                    (
                        i18n_replace(
                            i18n,
                            "sidebar.host_services.toast.action_succeeded",
                            &[("name", description)],
                        ),
                        NoticeTone::Success,
                    )
                } else {
                    (
                        i18n.t("sidebar.host_services.toast.action_failed"),
                        NoticeTone::Error,
                    )
                }
            }
            HostToolsNotice::TmuxSnapshotAlreadyRunning => (
                i18n.t("sidebar.host_tmux.toast.snapshot_already_running"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::TmuxConnectionMissing => (
                i18n.t("sidebar.host_tmux.toast.connection_missing"),
                NoticeTone::Error,
            ),
            HostToolsNotice::TmuxSnapshotLoaded { count } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_tmux.toast.snapshot_loaded",
                    &[("count", count.to_string())],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::TmuxUnavailable => (
                i18n.t("sidebar.host_tmux.toast.unavailable"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::TmuxSnapshotFailed => (
                i18n_replace(
                    i18n,
                    "sidebar.host_tmux.toast.snapshot_failed",
                    &[("reason", i18n.t("sidebar.host_tmux.toast.unknown_error"))],
                ),
                NoticeTone::Error,
            ),
            HostToolsNotice::TmuxActionAlreadyRunning => (
                i18n.t("sidebar.host_tmux.toast.action_already_running"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::TmuxInputRequired => (
                i18n.t("sidebar.host_tmux.toast.input_required"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::TmuxActionFailed => (
                i18n.t("sidebar.host_tmux.toast.action_failed"),
                NoticeTone::Error,
            ),
            HostToolsNotice::TmuxActionFinished {
                target_label,
                succeeded,
            } => {
                if succeeded {
                    (
                        i18n_replace(
                            i18n,
                            "sidebar.host_tmux.toast.action_succeeded",
                            &[("target", target_label)],
                        ),
                        NoticeTone::Success,
                    )
                } else {
                    (
                        i18n.t("sidebar.host_tmux.toast.action_failed"),
                        NoticeTone::Error,
                    )
                }
            }
            HostToolsNotice::MuxSnapshotAlreadyRunning => (
                i18n.t("sidebar.multiplexer.toast.snapshot_already_running"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::MuxConnectionMissing => (
                i18n.t("sidebar.multiplexer.toast.connection_missing"),
                NoticeTone::Error,
            ),
            HostToolsNotice::MuxActionAlreadyRunning => (
                i18n.t("sidebar.multiplexer.toast.action_already_running"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::MuxActionFailed => (
                i18n.t("sidebar.multiplexer.toast.action_failed"),
                NoticeTone::Error,
            ),
            HostToolsNotice::MuxReadAlreadyRunning => (
                i18n.t("sidebar.multiplexer.toast.read_already_running"),
                NoticeTone::Warning,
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
            HostToolsNotice::LogSnapshotAlreadyRunning => (
                i18n.t("sidebar.host_logs.toast.snapshot_already_running"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::LogConnectionMissing => (
                i18n.t("sidebar.host_logs.toast.connection_missing"),
                NoticeTone::Error,
            ),
            HostToolsNotice::LogPartialSupport { os_type } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_logs.toast.partial_support",
                    &[("os", os_type)],
                ),
                NoticeTone::Warning,
            ),
            HostToolsNotice::LogSnapshotLoaded { count } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_logs.toast.snapshot_loaded",
                    &[("count", count.to_string())],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::LogUnavailable => (
                i18n.t("sidebar.host_logs.toast.unavailable"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::LogSnapshotFailed => (
                i18n_replace(
                    i18n,
                    "sidebar.host_logs.toast.snapshot_failed",
                    &[("reason", i18n.t("sidebar.host_logs.toast.unknown_error"))],
                ),
                NoticeTone::Error,
            ),
            HostToolsNotice::PortSnapshotAlreadyRunning => (
                i18n.t("sidebar.host_ports.toast.snapshot_already_running"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::PortConnectionMissing => (
                i18n.t("sidebar.host_ports.toast.connection_missing"),
                NoticeTone::Error,
            ),
            HostToolsNotice::PortPartialSupport { os_type } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_ports.toast.partial_support",
                    &[("os", os_type)],
                ),
                NoticeTone::Warning,
            ),
            HostToolsNotice::PortSnapshotLoaded { count } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_ports.toast.snapshot_loaded",
                    &[("count", count.to_string())],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::PortUnavailable => (
                i18n.t("sidebar.host_ports.toast.unavailable"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::PortSnapshotFailed => (
                i18n_replace(
                    i18n,
                    "sidebar.host_ports.toast.snapshot_failed",
                    &[("reason", i18n.t("sidebar.host_ports.toast.unknown_error"))],
                ),
                NoticeTone::Error,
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
            HostToolsNotice::FilesystemSnapshotAlreadyRunning => (
                i18n.t("sidebar.host_filesystems.toast.snapshot_already_running"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::FilesystemConnectionMissing => (
                i18n.t("sidebar.host_filesystems.toast.connection_missing"),
                NoticeTone::Error,
            ),
            HostToolsNotice::FilesystemPartialSupport { os_type } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_filesystems.toast.partial_support",
                    &[("os", os_type)],
                ),
                NoticeTone::Warning,
            ),
            HostToolsNotice::FilesystemSnapshotLoaded { count } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_filesystems.toast.snapshot_loaded",
                    &[("count", count.to_string())],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::FilesystemUnavailable => (
                i18n.t("sidebar.host_filesystems.toast.unavailable"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::FilesystemSnapshotFailed => (
                i18n_replace(
                    i18n,
                    "sidebar.host_filesystems.toast.snapshot_failed",
                    &[(
                        "reason",
                        i18n.t("sidebar.host_filesystems.toast.unknown_error"),
                    )],
                ),
                NoticeTone::Error,
            ),
            HostToolsNotice::FilesystemPathCopied { path } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_filesystems.toast.copied_path",
                    &[("path", path)],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::PackageSnapshotAlreadyRunning => (
                i18n.t("sidebar.host_packages.toast.snapshot_already_running"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::PackageConnectionMissing => (
                i18n.t("sidebar.host_packages.toast.connection_missing"),
                NoticeTone::Error,
            ),
            HostToolsNotice::PackageSnapshotLoaded { count } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_packages.toast.snapshot_loaded",
                    &[("count", count.to_string())],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::PackageUnavailable => (
                i18n.t("sidebar.host_packages.toast.unavailable"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::PackageSnapshotFailed => (
                i18n_replace(
                    i18n,
                    "sidebar.host_packages.toast.snapshot_failed",
                    &[(
                        "reason",
                        i18n.t("sidebar.host_packages.toast.unknown_error"),
                    )],
                ),
                NoticeTone::Error,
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
            HostToolsNotice::ScheduleSnapshotAlreadyRunning => (
                i18n.t("sidebar.host_schedules.toast.snapshot_already_running"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::ScheduleConnectionMissing => (
                i18n.t("sidebar.host_schedules.toast.connection_missing"),
                NoticeTone::Error,
            ),
            HostToolsNotice::SchedulePartialSupport { os_type } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_schedules.toast.partial_support",
                    &[("os", os_type)],
                ),
                NoticeTone::Warning,
            ),
            HostToolsNotice::ScheduleSnapshotLoaded { count } => (
                i18n_replace(
                    i18n,
                    "sidebar.host_schedules.toast.snapshot_loaded",
                    &[("count", count.to_string())],
                ),
                NoticeTone::Success,
            ),
            HostToolsNotice::ScheduleUnavailable => (
                i18n.t("sidebar.host_schedules.toast.unavailable"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::ScheduleSnapshotFailed => (
                i18n_replace(
                    i18n,
                    "sidebar.host_schedules.toast.snapshot_failed",
                    &[(
                        "reason",
                        i18n.t("sidebar.host_schedules.toast.unknown_error"),
                    )],
                ),
                NoticeTone::Error,
            ),
            HostToolsNotice::ScheduleLogsAlreadyRunning => (
                i18n.t("sidebar.host_schedules.toast.logs_already_running"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::ScheduleLogsFailed => (
                i18n.t("sidebar.host_schedules.toast.logs_failed"),
                NoticeTone::Error,
            ),
            HostToolsNotice::ScheduleActionAlreadyRunning => (
                i18n.t("sidebar.host_schedules.toast.action_already_running"),
                NoticeTone::Warning,
            ),
            HostToolsNotice::ScheduleActionFailed => (
                i18n.t("sidebar.host_schedules.toast.action_failed"),
                NoticeTone::Error,
            ),
            HostToolsNotice::ScheduleActionFinished {
                kind,
                task_name,
                succeeded,
            } => {
                if succeeded {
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
                } else {
                    (
                        i18n.t("sidebar.host_schedules.toast.action_failed"),
                        NoticeTone::Error,
                    )
                }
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
            HostToolsNotice::RedisKeyActionFailed { message } => {
                // The dialog fallback is already a complete sentence, so only a
                // raw Redis error carries the detail the prefix expects. An
                // unsubstituted template is never shown to the user either.
                let fallback = i18n.t("sidebar.host_redis.toast.action_failed");
                let text = if message == fallback || message.contains("{{") {
                    fallback
                } else {
                    i18n_replace(
                        i18n,
                        "sidebar.host_redis.toast.key_action_failed",
                        &[("message", message)],
                    )
                };
                (text, NoticeTone::Error)
            }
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
