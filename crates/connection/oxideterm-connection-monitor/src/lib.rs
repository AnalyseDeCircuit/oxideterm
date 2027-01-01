// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Backend model for the Tauri-compatible connection monitor.
//!
//! This crate owns the UI-consumed monitor shapes and profiler state contract.
//! SSH registries feed it snapshots; GPUI surfaces render it.

mod action;
mod bounded;
mod capture;
pub mod container;
mod docker;
mod filesystem;
pub mod gpu;
mod herdr;
mod launchd;
mod log;
mod metrics;
#[cfg(target_os = "macos")]
mod native_macos;
#[cfg(target_os = "macos")]
pub use native_macos::macos_cpu_counters;
pub mod multiplexer;
pub mod mux_user;
mod package;
mod port;
mod process;
mod profiler;
mod redis;
#[cfg(not(target_family = "wasm"))]
mod sampling;
mod scheduled_task;
mod service;
mod shell;
mod stats;
mod summary;
mod tmux;
mod windows;

// A search owns one scratch buffer, never a second copy of the host inventory.
// Non-ASCII case folding must preserve str::to_lowercase's contextual rules.
struct InventoryQuery {
    text: zeroize::Zeroizing<String>,
    scratch: zeroize::Zeroizing<String>,
}

impl InventoryQuery {
    fn new(query: &str) -> Self {
        Self {
            text: zeroize::Zeroizing::new(query.trim().to_lowercase()),
            scratch: Default::default(),
        }
    }

    fn matches(&mut self, field: &str) -> bool {
        use zeroize::Zeroize as _;
        if !field.is_ascii() {
            return zeroize::Zeroizing::new(field.to_lowercase()).contains(self.text.as_str());
        }
        if field.len() < self.text.len() {
            return false;
        }
        if !field.bytes().any(|b| b.is_ascii_uppercase()) {
            return field.contains(self.text.as_str());
        }
        if field.len() > self.scratch.capacity() {
            self.scratch.zeroize();
        }
        self.scratch.clear();
        self.scratch.push_str(field);
        self.scratch.make_ascii_lowercase();
        self.scratch.contains(self.text.as_str())
    }
}

pub use action::{
    HostToolActionOutcome, host_tool_capture_failure_message, interpret_process_action_output,
    interpret_scheduled_task_action_output, interpret_service_action_output,
    interpret_tmux_action_output,
};
pub use docker::{
    DockerActionCommand, DockerActionKind, ResourceDockerContainer, ResourceDockerSnapshot,
    ResourceDockerStatus, build_docker_action_command, docker_sample_command,
    parse_docker_snapshot,
};
pub use filesystem::{
    FilesystemCaptureCommand, FilesystemCommandCapability, FilesystemEntrySeverity,
    FilesystemFilter, ResourceFilesystemEntry, ResourceFilesystemSnapshot,
    ResourceFilesystemStatus, build_filesystem_diagnostic_command,
    build_filesystem_snapshot_command, filesystem_attention_label_keys,
    filesystem_capture_snapshot, filesystem_entry_severity, filesystem_filter_label_key,
    filesystem_kind_label_key, filesystem_percent_severity, filesystem_read_only_label_key,
    filesystem_row_signature, parse_filesystem_snapshot, visible_filesystem_rows,
};
pub use gpu::{
    DEFAULT_GPU_SAMPLING_INTERVAL_SECS, GPU_CHANNEL_OPEN_TIMEOUT, GPU_END_MARKER,
    GPU_MAX_OUTPUT_SIZE, GPU_SAMPLE_INTERVAL, GPU_SAMPLE_TIMEOUT, GPU_SAMPLING_INTERVALS,
    GpuDevice, GpuProcess, GpuProvider, GpuSnapshot, GpuSnapshotStatus, GpuSummary, GpuUpdate,
    build_gpu_sample_command, clamp_gpu_interval, clamp_gpu_interval_secs,
    gpu_device_row_signature, parse_gpu_snapshot,
};
#[cfg(not(target_family = "wasm"))]
pub use gpu::{GpuSamplingTask, start_gpu_sampling_on, start_gpu_sampling_on_with_interval};
pub use log::{
    LogCaptureCommand, LogCommandCapability, LogPreset, ResourceLogEntry, ResourceLogSnapshot,
    ResourceLogStatus, build_log_follow_command, build_log_snapshot_command, log_level_label_key,
    log_preset_label_key, log_row_signature, parse_log_snapshot, visible_log_indices,
    visible_log_rows,
};
pub use metrics::{
    CpuSnapshot, MemorySnapshot, MetricsSource, NetInterfaceSnapshot, NetSnapshot,
    PreviousResourceSample, RESOURCE_HISTORY_CAPACITY, ResourceCpuCore, ResourceDisk, ResourceGpu,
    ResourceMetrics, ResourceNetInterface, ResourceSystemInfo, ResourceTopProcess,
    ResourceTrendSample, parse_cpu_snapshot, parse_disk_usage, parse_disks, parse_gpus,
    parse_loadavg, parse_meminfo, parse_memory_snapshot, parse_net_snapshot, parse_nproc,
    parse_resource_metrics, parse_system_info, parse_top_processes, previous_sample_from_metrics,
    push_history,
};
pub use package::{
    PackageCaptureCommand, PackageCommandCapability, PackageFilter, PackageInspectCommand,
    PackageQueryFailure, ResourcePackageEntry, ResourcePackageManager, ResourcePackageSnapshot,
    ResourcePackageStatus, build_package_inspect_command, build_package_snapshot_command,
    build_package_uninstall_command, build_package_upgrade_command, package_filter_label_key,
    package_filter_manager, package_filter_options, package_row_signature,
    package_status_label_key, parse_package_snapshot, visible_package_indices,
    visible_package_rows,
};
pub use port::{
    PortCaptureCommand, PortCommandCapability, PortFilter, ResourcePortEntry, ResourcePortSnapshot,
    ResourcePortStatus, build_port_diagnostic_command, build_port_snapshot_command,
    parse_port_snapshot, port_endpoint, port_filter_label_key, port_is_risky_exposure,
    port_row_signature, port_state_label_key, visible_port_indices, visible_port_rows,
};
pub use process::{
    ProcessActionCommand, ProcessActionKind, ProcessCommandCapability, ProcessFilter, ProcessSort,
    build_process_action_command, process_action_failure_message, process_action_succeeded,
    process_action_success_message, process_display_command, process_display_name,
    process_matches_filter, process_matches_query, process_row_signature, process_state_label_key,
    sort_process_rows, visible_process_indices, visible_process_rows,
};
#[cfg(not(target_family = "wasm"))]
pub use profiler::ProfilerRegistry;
pub use profiler::{
    ConnectionProfilerSnapshot, DEFAULT_MONITOR_SAMPLING_INTERVAL_SECS, MONITOR_SAMPLING_INTERVALS,
    ProfilerFailure, ProfilerState, ProfilerUpdate, RESOURCE_CHANNEL_OPEN_TIMEOUT,
    RESOURCE_END_MARKER, RESOURCE_MAX_CONSECUTIVE_FAILURES, RESOURCE_MAX_OUTPUT_SIZE,
    RESOURCE_SAMPLE_INTERVAL, RESOURCE_SAMPLE_TIMEOUT, ResourceSampleError, ResourceSampleShell,
    ResourceSampler, ResourceSamplerFuture, ResourceSamplingConfig, build_sample_command,
    build_sample_command_for, clamp_monitor_interval, clamp_monitor_interval_secs,
    shell_init_command,
};
pub use redis::{
    REDIS_KEY_EXISTS_SENTINEL, REDIS_KEYS_PER_DATABASE_LIMIT, REDIS_PROBE_TARGET, RedisCreateKind,
    RedisKeyMutation, RedisPayloadError, RedisValueWriteKind, ResourceRedisDatabase,
    ResourceRedisEndpoint, ResourceRedisEndpointKind, ResourceRedisKeyNode, ResourceRedisKeys,
    ResourceRedisSnapshot, ResourceRedisStatus, ResourceRedisTtl, ResourceRedisValue,
    ResourceRedisValueKind, parse_redis_key_mutation, parse_redis_keys, parse_redis_snapshot,
    parse_redis_value, redis_create_key_command, redis_discovery_command,
    redis_discovery_command_with_containers, redis_key_mutation_command, redis_key_tree,
    redis_key_tree_from, redis_keys_command, redis_keys_delete_command,
    redis_replace_value_command, redis_search_pattern, redis_stdin_payload,
    redis_stdin_payload_checked, redis_stdin_payload_with_body,
    redis_stdin_payload_with_body_checked, redis_value_command, redis_value_json, redis_value_rows,
    redis_value_text,
};
#[cfg(not(target_family = "wasm"))]
pub use sampling::{MonitorDemand, SamplingSessions, SamplingStatus, SamplingTarget};
pub use scheduled_task::{
    ResourceScheduledTask, ResourceScheduledTaskSnapshot, ResourceScheduledTaskStatus,
    ScheduledTaskActionAvailability, ScheduledTaskActionCommand, ScheduledTaskActionKind,
    ScheduledTaskCapability, ScheduledTaskCaptureCommand, ScheduledTaskFilter,
    ScheduledTaskToggleAction, build_scheduled_task_action_command,
    build_scheduled_task_diagnostic_command, build_scheduled_task_logs_command,
    build_scheduled_task_snapshot_command, parse_scheduled_task_snapshot,
    scheduled_task_action_availability, scheduled_task_active_label_key,
    scheduled_task_capture_snapshot, scheduled_task_enabled_label_key,
    scheduled_task_filter_label_key, scheduled_task_filter_options, scheduled_task_row_signature,
    scheduled_task_source_label_key, visible_scheduled_task_indices, visible_scheduled_task_rows,
};
pub use service::{
    ResourceService, ResourceServiceSnapshot, ResourceServiceStatus, ServiceActionAvailability,
    ServiceActionCommand, ServiceActionKind, ServiceCaptureCommand, ServiceCommandCapability,
    build_service_action_command, build_service_follow_logs_command, build_service_logs_command,
    build_service_snapshot_command, parse_service_snapshot, service_action_availability,
    service_action_failure_message, service_action_succeeded, service_action_success_message,
    service_enabled_label_key, service_row_signature, service_sample_command, service_search_key,
    service_state_label_key, visible_service_indices, visible_service_rows,
};
pub use stats::{
    ConnectionPoolEntryState, ConnectionPoolEntrySummary, ConnectionPoolMonitorStats,
    PoolConnectionMonitorSnapshot, PoolConnectionSummarySnapshot,
};
pub use summary::{
    CompactMonitorOptions, CompactMonitorRow, GpuMemorySummary, MonitorCpuCoreCell,
    MonitorDiskIoMeta, MonitorListRow, MonitorMetricKind, MonitorSectionKind, MonitorSparklineKind,
    MonitorUsageKind, MonitorValueLevel, capacity_percent, compact_monitor_row_signature,
    compact_monitor_rows, compact_monitor_rows_with_options, disk_list_rows, format_boot_time,
    format_bytes, format_compact_capacity, format_compact_system_identity,
    format_compact_system_parts, format_compact_uptime, format_rate, format_uptime,
    gpu_detail_value, gpu_label, gpu_list_rows, gpu_memory_percent, gpu_memory_summary,
    gpu_utilization_percent, has_cpu_trend_series, has_network_trend_series, has_sampled_cpu_cores,
    interface_list_rows, metrics_source_label_key, percent_level, resource_metrics_is_rtt_only,
    rtt_level, top_process_list_rows,
};
pub use tmux::{
    ResourceTmuxPane, ResourceTmuxSession, ResourceTmuxSnapshot, ResourceTmuxStatus,
    ResourceTmuxWindow, TmuxActionCommand, TmuxActionKind, TmuxCaptureCommand,
    TmuxCommandCapability, build_tmux_action_command, build_tmux_attach_command,
    build_tmux_new_session_command, build_tmux_rename_session_command,
    build_tmux_rename_window_command, build_tmux_send_pane_command, build_tmux_snapshot_command,
    parse_tmux_snapshot, tmux_action_failure_message, tmux_action_succeeded,
    tmux_action_success_message, tmux_capture_snapshot, tmux_session_row_signature,
    visible_tmux_session_indices, visible_tmux_session_rows,
};
