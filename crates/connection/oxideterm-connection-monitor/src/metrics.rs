// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use serde::{Deserialize, Serialize};

use crate::docker::{ResourceDockerSnapshot, parse_docker_snapshot};
use crate::service::{ResourceServiceSnapshot, parse_service_snapshot};

pub const RESOURCE_HISTORY_CAPACITY: usize = 60;

/// Numeric history for charts, without process lists or other sampled payloads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResourceTrendSample {
    pub timestamp_ms: u64,
    pub cpu_percent: Option<f64>,
    pub rx_bytes_per_sec: Option<u64>,
    pub tx_bytes_per_sec: Option<u64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricsSource {
    Full,
    Partial,
    RttOnly,
    Failed,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceCpuCore {
    pub index: u32,
    pub percent: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceDisk {
    pub mount_point: String,
    pub used: u64,
    pub total: u64,
    pub percent: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceNetInterface {
    pub name: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub rx_bytes_per_sec: Option<u64>,
    pub tx_bytes_per_sec: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceGpu {
    pub index: u32,
    pub name: String,
    pub utilization_percent: Option<f64>,
    pub memory_used: Option<u64>,
    pub memory_total: Option<u64>,
    pub memory_percent: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceTopProcess {
    pub pid: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ppid: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_percent: Option<f64>,
    pub memory_percent: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rss_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vsz_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed: Option<String>,
    pub command: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_command: Option<String>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceSystemInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub architecture: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boot_time_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uptime_seconds: Option<u64>,
}

impl ResourceSystemInfo {
    fn has_values(&self) -> bool {
        self.system_name.is_some()
            || self.system_version.is_some()
            || self.architecture.is_some()
            || self.boot_time_ms.is_some()
            || self.uptime_seconds.is_some()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceMetrics {
    pub timestamp_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_info: Option<ResourceSystemInfo>,
    pub cpu_percent: Option<f64>,
    pub memory_used: Option<u64>,
    pub memory_total: Option<u64>,
    pub memory_percent: Option<f64>,
    pub memory_buffers: Option<u64>,
    pub memory_cached: Option<u64>,
    pub swap_used: Option<u64>,
    pub swap_total: Option<u64>,
    pub swap_percent: Option<f64>,
    pub disk_used: Option<u64>,
    pub disk_total: Option<u64>,
    pub disk_percent: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_read_bytes_per_sec: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk_write_bytes_per_sec: Option<u64>,
    pub load_avg_1: Option<f64>,
    pub load_avg_5: Option<f64>,
    pub load_avg_15: Option<f64>,
    pub cpu_cores: Option<u32>,
    pub cpu_per_core: Vec<ResourceCpuCore>,
    pub disks: Vec<ResourceDisk>,
    pub net_rx_bytes_per_sec: Option<u64>,
    pub net_tx_bytes_per_sec: Option<u64>,
    pub net_interfaces: Vec<ResourceNetInterface>,
    #[serde(default)]
    pub gpus: Vec<ResourceGpu>,
    pub top_processes: Vec<ResourceTopProcess>,
    #[serde(default)]
    pub docker: ResourceDockerSnapshot,
    #[serde(default)]
    pub services: ResourceServiceSnapshot,
    pub ssh_rtt_ms: Option<u64>,
    pub source: MetricsSource,
}

impl ResourceMetrics {
    pub fn empty(timestamp_ms: u64, source: MetricsSource) -> Self {
        Self {
            timestamp_ms,
            system_info: None,
            cpu_percent: None,
            memory_used: None,
            memory_total: None,
            memory_percent: None,
            memory_buffers: None,
            memory_cached: None,
            swap_used: None,
            swap_total: None,
            swap_percent: None,
            disk_used: None,
            disk_total: None,
            disk_percent: None,
            disk_read_bytes_per_sec: None,
            disk_write_bytes_per_sec: None,
            load_avg_1: None,
            load_avg_5: None,
            load_avg_15: None,
            cpu_cores: None,
            cpu_per_core: Vec::new(),
            disks: Vec::new(),
            net_rx_bytes_per_sec: None,
            net_tx_bytes_per_sec: None,
            net_interfaces: Vec::new(),
            gpus: Vec::new(),
            top_processes: Vec::new(),
            docker: ResourceDockerSnapshot::default(),
            services: ResourceServiceSnapshot::default(),
            ssh_rtt_ms: None,
            source,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CpuSnapshot {
    pub user: u64,
    pub nice: u64,
    pub system: u64,
    pub idle: u64,
    pub iowait: u64,
    pub irq: u64,
    pub softirq: u64,
    pub steal: u64,
}

impl CpuSnapshot {
    pub fn total(&self) -> u64 {
        self.user
            .saturating_add(self.nice)
            .saturating_add(self.system)
            .saturating_add(self.idle)
            .saturating_add(self.iowait)
            .saturating_add(self.irq)
            .saturating_add(self.softirq)
            .saturating_add(self.steal)
    }

    pub fn active(&self) -> u64 {
        self.total()
            .saturating_sub(self.idle)
            .saturating_sub(self.iowait)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NetSnapshot {
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct NetInterfaceSnapshot {
    pub name: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreviousResourceSample {
    pub cpu: Option<CpuSnapshot>,
    pub cpu_per_core: Vec<CpuSnapshot>,
    pub net: Option<NetSnapshot>,
    pub net_interfaces: Vec<NetInterfaceSnapshot>,
    pub timestamp_ms: u64,
    pub disk_io: Vec<DiskIoSnapshot>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiskIoSnapshot {
    pub id: String,
    pub read_bytes: u64,
    pub written_bytes: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemorySnapshot {
    pub used: u64,
    pub total: u64,
    pub buffers: Option<u64>,
    pub cached: Option<u64>,
    pub swap_used: Option<u64>,
    pub swap_total: Option<u64>,
}

pub fn parse_resource_metrics(
    output: &str,
    previous: Option<&PreviousResourceSample>,
    timestamp_ms: u64,
) -> ResourceMetrics {
    parse_resource_sample(&SampleSections::new(output), previous, timestamp_ms).0
}

/// A valid auxiliary section is useful to readers, but cannot prove that the
/// requested system sample succeeded.
pub(crate) fn parse_resource_sample(
    sections: &SampleSections<'_>,
    previous: Option<&PreviousResourceSample>,
    timestamp_ms: u64,
) -> (ResourceMetrics, bool, Option<PreviousResourceSample>) {
    let system_info = parse_system_info_section(sections.get("SYSTEM_INFO"));
    if sections.get("UNSUPPORTED").is_some() {
        let mut metrics = ResourceMetrics::empty(timestamp_ms, MetricsSource::Unsupported);
        metrics.system_info = system_info;
        return (metrics, false, None);
    }

    let cpu_snap = parse_cpu_snapshot_section(sections.get("STAT"));
    let cpu_direct = parse_cpu_direct_section(sections.get("CPU_DIRECT"));
    let cpu_core_snaps = parse_cpu_core_snapshots_section(sections.get("STAT"));
    let net_interface_snaps = parse_net_interface_snapshots_section(sections.get("NETDEV"));
    let net_snap = sum_network(&net_interface_snaps);
    let disk_io = parse_disk_io_snapshot_section(sections.get("DISK_IO"));
    let mem = parse_memory_snapshot_section(sections.get("MEMINFO"));
    let disks = parse_disks_section(sections.get("DISKS"));
    let disk = parse_root_disk_usage(&disks)
        .or_else(|| parse_disk_usage_legacy_section(sections.get("DISK")));
    let load = parse_loadavg_section(sections.get("LOADAVG"));
    let nproc = parse_nproc_section(sections.get("NPROC"));
    let gpus = parse_gpu_sections(sections.get("GPUS"), sections.get("GPUS_INTEL_TOP"));
    let top_processes = parse_top_processes_section(sections.get("TOPPROCS"));
    // These two protocols require their own closing markers.
    let docker = sections
        .get("DOCKER")
        .map(|_| parse_docker_snapshot(sections.output))
        .unwrap_or_default();
    let services = sections
        .get("SERVICES")
        .map(|_| parse_service_snapshot(sections.output))
        .unwrap_or_default();
    let has_memory = mem.is_some();
    let has_auxiliary_metrics = !gpus.is_empty()
        || !top_processes.is_empty()
        || !matches!(docker.status, crate::ResourceDockerStatus::Unknown);

    let cpu_percent = match (
        &cpu_snap,
        previous.and_then(|previous| previous.cpu.as_ref()),
    ) {
        (Some(current), Some(previous)) => cpu_usage_percent(current, previous),
        _ => cpu_direct,
    };

    let cpu_per_core = cpu_core_snaps
        .iter()
        .enumerate()
        .map(|(index, current)| {
            let percent = previous
                .and_then(|previous| previous.cpu_per_core.get(index))
                .and_then(|previous| cpu_usage_percent(current, previous));
            ResourceCpuCore {
                index: index as u32,
                percent,
            }
        })
        .collect::<Vec<_>>();

    let (disk_read_bytes_per_sec, disk_write_bytes_per_sec) =
        disk_io_rates(&disk_io, previous, timestamp_ms);
    let (net_rx_rate, net_tx_rate) = match (
        &net_snap,
        previous.and_then(|sample| sample.net.as_ref().map(|net| (sample, net))),
    ) {
        (Some(current), Some((previous, previous_net))) => {
            let elapsed_ms = timestamp_ms.saturating_sub(previous.timestamp_ms);
            if elapsed_ms > 0 {
                let elapsed_secs = elapsed_ms as f64 / 1000.0;
                (
                    Some(
                        (current.rx_bytes.saturating_sub(previous_net.rx_bytes) as f64
                            / elapsed_secs) as u64,
                    ),
                    Some(
                        (current.tx_bytes.saturating_sub(previous_net.tx_bytes) as f64
                            / elapsed_secs) as u64,
                    ),
                )
            } else {
                (None, None)
            }
        }
        _ => (None, None),
    };

    let previous_interfaces = previous
        .into_iter()
        .flat_map(|sample| sample.net_interfaces.iter().rev())
        .map(|iface| (iface.name.as_str(), iface))
        .collect::<std::collections::HashMap<_, _>>();
    let net_interfaces = net_interface_snaps
        .iter()
        .map(|current| {
            let (rx_bytes_per_sec, tx_bytes_per_sec) = previous
                .and_then(|previous| {
                    let previous_iface = previous_interfaces.get(current.name.as_str())?;
                    let elapsed_ms = timestamp_ms.saturating_sub(previous.timestamp_ms);
                    if elapsed_ms == 0 {
                        return None;
                    }
                    let elapsed_secs = elapsed_ms as f64 / 1000.0;
                    Some((
                        (current.rx_bytes.saturating_sub(previous_iface.rx_bytes) as f64
                            / elapsed_secs) as u64,
                        (current.tx_bytes.saturating_sub(previous_iface.tx_bytes) as f64
                            / elapsed_secs) as u64,
                    ))
                })
                .unwrap_or((0, 0));
            ResourceNetInterface {
                name: current.name.clone(),
                rx_bytes: current.rx_bytes,
                tx_bytes: current.tx_bytes,
                rx_bytes_per_sec: Some(rx_bytes_per_sec),
                tx_bytes_per_sec: Some(tx_bytes_per_sec),
            }
        })
        .collect::<Vec<_>>();

    let (
        memory_used,
        memory_total,
        memory_percent,
        memory_buffers,
        memory_cached,
        swap_used,
        swap_total,
        swap_percent,
    ) = match mem {
        Some(mem) => (
            Some(mem.used),
            Some(mem.total),
            percent(mem.used, mem.total),
            mem.buffers,
            mem.cached,
            mem.swap_used,
            mem.swap_total,
            match (mem.swap_used, mem.swap_total) {
                (Some(used), Some(total)) => percent(used, total),
                _ => None,
            },
        ),
        None => (None, None, None, None, None, None, None, None),
    };

    let (disk_used, disk_total, disk_percent) = match disk {
        Some((used, total)) => (Some(used), Some(total), percent(used, total)),
        None => (None, None, None),
    };

    let source = match (
        cpu_snap.is_some() || cpu_direct.is_some(),
        has_memory,
        load.is_some(),
        disk.is_some() || !disks.is_empty(),
    ) {
        (true, true, true, _) => MetricsSource::Full,
        (true, _, _, _) | (_, true, _, _) | (_, _, true, _) | (_, _, _, true) => {
            MetricsSource::Partial
        }
        _ => MetricsSource::RttOnly,
    };
    let system_available = source != MetricsSource::RttOnly;
    let source = if !system_available && has_auxiliary_metrics {
        MetricsSource::Partial
    } else {
        source
    };
    (
        ResourceMetrics {
            timestamp_ms,
            system_info,
            cpu_percent,
            memory_used,
            memory_total,
            memory_percent,
            memory_buffers,
            memory_cached,
            swap_used,
            swap_total,
            swap_percent,
            disk_used,
            disk_total,
            disk_percent,
            disk_read_bytes_per_sec,
            disk_write_bytes_per_sec,
            load_avg_1: load.map(|(one, _, _)| one),
            load_avg_5: load.map(|(_, five, _)| five),
            load_avg_15: load.map(|(_, _, fifteen)| fifteen),
            cpu_cores: nproc,
            cpu_per_core,
            disks,
            net_rx_bytes_per_sec: net_rx_rate,
            net_tx_bytes_per_sec: net_tx_rate,
            net_interfaces,
            gpus,
            top_processes,
            docker,
            services,
            ssh_rtt_ms: None,
            source,
        },
        system_available,
        baseline(
            cpu_snap,
            cpu_core_snaps,
            net_snap,
            net_interface_snaps,
            disk_io,
            timestamp_ms,
        ),
    )
}

pub fn parse_system_info(output: &str) -> Option<ResourceSystemInfo> {
    parse_system_info_section(extract_section(output, "SYSTEM_INFO"))
}

fn parse_system_info_section(section: Option<&str>) -> Option<ResourceSystemInfo> {
    let section = section?;
    let mut system_info = ResourceSystemInfo::default();

    for line in section.lines() {
        let Some((key, raw_value)) = line.split_once('\t') else {
            continue;
        };
        let value = bounded_system_text(raw_value);
        match key.trim() {
            "system_name" => system_info.system_name = value,
            "system_version" => system_info.system_version = value,
            "architecture" => system_info.architecture = value,
            "boot_time_ms" => system_info.boot_time_ms = raw_value.trim().parse().ok(),
            "uptime_seconds" => system_info.uptime_seconds = raw_value.trim().parse().ok(),
            _ => {}
        }
    }

    system_info.has_values().then_some(system_info)
}

fn bounded_system_text(value: &str) -> Option<String> {
    const MAX_SYSTEM_TEXT_CHARS: usize = 256;

    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Remote metadata is untrusted input; bound it before it reaches UI and plugin snapshots.
    Some(trimmed.chars().take(MAX_SYSTEM_TEXT_CHARS).collect())
}

pub fn previous_sample_from_metrics(
    metrics: &ResourceMetrics,
    output: &str,
) -> Option<PreviousResourceSample> {
    let sections = SampleSections::new(output);
    let interfaces = parse_net_interface_snapshots_section(sections.get("NETDEV"));
    baseline(
        parse_cpu_snapshot_section(sections.get("STAT")),
        parse_cpu_core_snapshots_section(sections.get("STAT")),
        sum_network(&interfaces),
        interfaces,
        parse_disk_io_snapshot_section(sections.get("DISK_IO")),
        metrics.timestamp_ms,
    )
}

fn baseline(
    cpu: Option<CpuSnapshot>,
    cpu_per_core: Vec<CpuSnapshot>,
    net: Option<NetSnapshot>,
    net_interfaces: Vec<NetInterfaceSnapshot>,
    disk_io: Vec<DiskIoSnapshot>,
    timestamp_ms: u64,
) -> Option<PreviousResourceSample> {
    if cpu.is_none() && cpu_per_core.is_empty() && net.is_none() && disk_io.is_empty() {
        return None;
    }
    Some(PreviousResourceSample {
        cpu,
        cpu_per_core,
        net,
        net_interfaces,
        timestamp_ms,
        disk_io,
    })
}

fn parse_disk_io_snapshot_section(section: Option<&str>) -> Vec<DiskIoSnapshot> {
    section
        .into_iter()
        .flat_map(str::lines)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            Some(DiskIoSnapshot {
                id: fields.next()?.into(),
                read_bytes: fields.next()?.parse().ok()?,
                written_bytes: fields.next()?.parse().ok()?,
            })
        })
        .collect()
}

fn disk_io_rates(
    current: &[DiskIoSnapshot],
    previous: Option<&PreviousResourceSample>,
    timestamp: u64,
) -> (Option<u64>, Option<u64>) {
    let Some(previous) = previous else {
        return (None, None);
    };
    let elapsed = timestamp.saturating_sub(previous.timestamp_ms);
    if elapsed == 0 {
        return (None, None);
    }
    let disks = previous
        .disk_io
        .iter()
        .rev()
        .map(|disk| (disk.id.as_str(), disk))
        .collect::<std::collections::HashMap<_, _>>();
    let mut deltas = current.iter().filter_map(|disk| {
        let old = disks.get(disk.id.as_str())?;
        Some((
            disk.read_bytes.checked_sub(old.read_bytes)?,
            disk.written_bytes.checked_sub(old.written_bytes)?,
        ))
    });
    let Some(mut total) = deltas.next() else {
        return (None, None);
    };
    for (read, written) in deltas {
        total.0 = total.0.saturating_add(read);
        total.1 = total.1.saturating_add(written);
    }
    (
        Some((total.0 as f64 * 1000.0 / elapsed as f64) as u64),
        Some((total.1 as f64 * 1000.0 / elapsed as f64) as u64),
    )
}

pub fn push_history(history: &mut Vec<ResourceMetrics>, metrics: ResourceMetrics) {
    history.push(metrics);
    if history.len() > RESOURCE_HISTORY_CAPACITY {
        history.drain(0..history.len() - RESOURCE_HISTORY_CAPACITY);
    }
}

pub(crate) struct SampleSections<'a> {
    output: &'a str,
    values: std::collections::HashMap<&'a str, &'a str>,
}

impl<'a> SampleSections<'a> {
    pub(crate) fn new(output: &'a str) -> Self {
        let mut values = std::collections::HashMap::new();
        let mut previous: Option<(&str, usize)> = None;
        let mut offset = 0;
        for line in output.split_inclusive('\n') {
            let marker = line.trim();
            if is_metrics_section_marker(marker) {
                if let Some((key, start)) = previous {
                    values
                        .entry(key)
                        .or_insert_with(|| output[start..offset].trim());
                }
                previous = Some((&marker[3..marker.len() - 3], offset + line.len()));
            }
            offset += line.len();
        }
        if let Some((key, start)) = previous {
            values.entry(key).or_insert_with(|| output[start..].trim());
        }
        Self { output, values }
    }

    pub(crate) fn get(&self, key: &str) -> Option<&'a str> {
        self.values.get(key).copied()
    }
}

pub(crate) fn extract_section<'a>(output: &'a str, marker: &str) -> Option<&'a str> {
    let mut start = None;
    let mut offset = 0;
    for line in output.split_inclusive('\n') {
        let trimmed = line.trim();
        if is_metrics_section_marker(trimmed) {
            if let Some(start) = start {
                return Some(output[start..offset].trim());
            }
            if &trimmed[3..trimmed.len() - 3] == marker {
                start = Some(offset + line.len());
            }
        }
        offset += line.len();
    }
    start.map(|start| output[start..].trim())
}

fn is_metrics_section_marker(line: &str) -> bool {
    // Persistent SSH shells can echo the whole sampling command when stty -echo
    // is unavailable or ignored. Treat only standalone marker lines as section
    // boundaries so echoed command text cannot hide the real TOPPROCS payload.
    line.len() > 6 && line.starts_with("===") && line.ends_with("===")
}

pub fn parse_cpu_snapshot(output: &str) -> Option<CpuSnapshot> {
    parse_cpu_snapshot_section(extract_section(output, "STAT"))
}

fn parse_cpu_snapshot_section(section: Option<&str>) -> Option<CpuSnapshot> {
    let section = section?;
    let line = section.lines().find(|line| line.starts_with("cpu "))?;
    parse_cpu_line(line)
}

fn parse_cpu_line(line: &str) -> Option<CpuSnapshot> {
    let parts = line.split_whitespace().collect::<Vec<_>>();
    if parts.len() < 9 || !parts[0].starts_with("cpu") {
        return None;
    }
    Some(CpuSnapshot {
        user: parts[1].parse().ok()?,
        nice: parts[2].parse().ok()?,
        system: parts[3].parse().ok()?,
        idle: parts[4].parse().ok()?,
        iowait: parts[5].parse().ok()?,
        irq: parts[6].parse().ok()?,
        softirq: parts[7].parse().ok()?,
        steal: parts[8].parse().ok()?,
    })
}

fn parse_cpu_core_snapshots_section(section: Option<&str>) -> Vec<CpuSnapshot> {
    let Some(section) = section else {
        return Vec::new();
    };
    section
        .lines()
        .filter_map(|line| {
            let label = line.split_whitespace().next()?;
            if label.len() > 3
                && label.starts_with("cpu")
                && label[3..].chars().all(|ch| ch.is_ascii_digit())
            {
                parse_cpu_line(line)
            } else {
                None
            }
        })
        .collect()
}

fn parse_cpu_direct_section(section: Option<&str>) -> Option<f64> {
    section?
        .lines()
        .find_map(|line| line.trim().parse::<f64>().ok())
        .map(|value| value.clamp(0.0, 100.0))
}

fn cpu_usage_percent(current: &CpuSnapshot, previous: &CpuSnapshot) -> Option<f64> {
    let total_delta = current.total().saturating_sub(previous.total());
    let active_delta = current.active().saturating_sub(previous.active());
    if total_delta > 0 {
        Some((active_delta as f64 / total_delta as f64) * 100.0)
    } else {
        None
    }
}

pub fn parse_meminfo(output: &str) -> Option<(u64, u64)> {
    let mem = parse_memory_snapshot(output)?;
    Some((mem.used, mem.total))
}

pub fn parse_memory_snapshot(output: &str) -> Option<MemorySnapshot> {
    parse_memory_snapshot_section(extract_section(output, "MEMINFO"))
}

fn parse_memory_snapshot_section(section: Option<&str>) -> Option<MemorySnapshot> {
    let section = section?;
    let mut total_kb = None;
    let mut available_kb = None;
    let mut free_kb = None;
    let mut buffers_kb = None;
    let mut cached_kb = None;
    let mut reclaimable_kb = None;
    let mut swap_total_kb = None;
    let mut swap_free_kb = None;

    for line in section.lines() {
        if line.starts_with("MemTotal:") {
            total_kb = extract_kb_value(line);
        } else if line.starts_with("MemAvailable:") {
            available_kb = extract_kb_value(line);
        } else if line.starts_with("MemFree:") {
            free_kb = extract_kb_value(line);
        } else if line.starts_with("Buffers:") {
            buffers_kb = extract_kb_value(line);
        } else if line.starts_with("Cached:") {
            cached_kb = extract_kb_value(line);
        } else if line.starts_with("SReclaimable:") {
            reclaimable_kb = extract_kb_value(line);
        } else if line.starts_with("SwapTotal:") {
            swap_total_kb = extract_kb_value(line);
        } else if line.starts_with("SwapFree:") {
            swap_free_kb = extract_kb_value(line);
        }
    }

    let total = total_kb? * 1024;
    let available = available_kb.or_else(|| {
        Some(
            free_kb?
                .saturating_add(buffers_kb.unwrap_or_default())
                .saturating_add(cached_kb.unwrap_or_default())
                .saturating_add(reclaimable_kb.unwrap_or_default()),
        )
    })? * 1024;
    let cached = cached_kb
        .unwrap_or_default()
        .saturating_add(reclaimable_kb.unwrap_or_default());
    let swap_total = swap_total_kb.map(|value| value * 1024);
    let swap_free = swap_free_kb.map(|value| value * 1024);
    Some(MemorySnapshot {
        used: total.saturating_sub(available),
        total,
        buffers: buffers_kb.map(|value| value * 1024),
        cached: Some(cached * 1024).filter(|value| *value > 0),
        swap_used: match (swap_total, swap_free) {
            (Some(total), Some(free)) => Some(total.saturating_sub(free)),
            _ => None,
        },
        swap_total,
    })
}

fn extract_kb_value(line: &str) -> Option<u64> {
    line.split_whitespace().nth(1)?.parse().ok()
}

pub fn parse_loadavg(output: &str) -> Option<(f64, f64, f64)> {
    parse_loadavg_section(extract_section(output, "LOADAVG"))
}

fn parse_loadavg_section(section: Option<&str>) -> Option<(f64, f64, f64)> {
    let section = section?;
    let line = section.lines().next()?;
    let parts = line.split_whitespace().collect::<Vec<_>>();
    if parts.len() < 3 {
        return None;
    }
    Some((
        parts[0].parse().ok()?,
        parts[1].parse().ok()?,
        parts[2].parse().ok()?,
    ))
}

pub fn parse_net_snapshot(output: &str) -> Option<NetSnapshot> {
    sum_network(&parse_net_interface_snapshots_section(extract_section(
        output, "NETDEV",
    )))
}

fn sum_network(interfaces: &[NetInterfaceSnapshot]) -> Option<NetSnapshot> {
    if interfaces.is_empty() {
        return None;
    }
    Some(NetSnapshot {
        rx_bytes: interfaces.iter().map(|iface| iface.rx_bytes).sum(),
        tx_bytes: interfaces.iter().map(|iface| iface.tx_bytes).sum(),
    })
}

fn parse_net_interface_snapshots_section(section: Option<&str>) -> Vec<NetInterfaceSnapshot> {
    let Some(section) = section else {
        return Vec::new();
    };
    section
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.contains('|') || line.is_empty() {
                return None;
            }
            let (iface, rest) = line.split_once(':')?;
            let name = iface.trim();
            if should_skip_net_interface(name) {
                return None;
            }
            let parts = rest.split_whitespace().collect::<Vec<_>>();
            if parts.len() < 9 {
                return None;
            }
            Some(NetInterfaceSnapshot {
                name: name.to_string(),
                rx_bytes: parts[0].parse().ok()?,
                tx_bytes: parts[8].parse().ok()?,
            })
        })
        .collect()
}

fn should_skip_net_interface(name: &str) -> bool {
    name == "lo"
        || name.starts_with("veth")
        || name.starts_with("docker")
        || name.starts_with("br-")
        || name.starts_with("virbr")
        || name.starts_with("cni")
        || name.starts_with("flannel")
}

pub fn parse_nproc(output: &str) -> Option<u32> {
    parse_nproc_section(extract_section(output, "NPROC"))
}

fn parse_nproc_section(section: Option<&str>) -> Option<u32> {
    let section = section?;
    section.lines().next()?.trim().parse().ok()
}

pub fn parse_disk_usage(output: &str) -> Option<(u64, u64)> {
    parse_root_disk_usage(&parse_disks(output))
        .or_else(|| parse_disk_usage_legacy_section(extract_section(output, "DISK")))
}

fn parse_disk_usage_legacy_section(section: Option<&str>) -> Option<(u64, u64)> {
    let section = section?;
    let line = section.lines().find(|line| !line.trim().is_empty())?;
    let parts = line.split_whitespace().collect::<Vec<_>>();
    if parts.len() < 3 {
        return None;
    }
    let total_kib = parts[1].parse::<u64>().ok()?;
    let used_kib = parts[2].parse::<u64>().ok()?;
    Some((
        used_kib.saturating_mul(1024),
        total_kib.saturating_mul(1024),
    ))
}

pub fn parse_disks(output: &str) -> Vec<ResourceDisk> {
    parse_disks_section(extract_section(output, "DISKS"))
}

fn parse_disks_section(section: Option<&str>) -> Vec<ResourceDisk> {
    let Some(section) = section else {
        return Vec::new();
    };
    section
        .lines()
        .filter_map(|line| {
            let parts = line.split('\t').collect::<Vec<_>>();
            if parts.len() >= 4 {
                let mount_point = parts[0].trim();
                let used = parts[1].trim().parse::<u64>().ok()?;
                let total = parts[2].trim().parse::<u64>().ok()?;
                let percent_value = parts[3].trim().parse::<f64>().ok();
                if mount_point.is_empty() || total == 0 {
                    return None;
                }
                return Some(ResourceDisk {
                    mount_point: mount_point.to_string(),
                    used,
                    total,
                    percent: percent_value.or_else(|| percent(used, total)),
                });
            }

            let parts = line.split_whitespace().collect::<Vec<_>>();
            if parts.len() < 6 || !parts[0].starts_with("/dev") {
                return None;
            }
            let total = parts[1].parse::<u64>().ok()?.saturating_mul(1024);
            let used = parts[2].parse::<u64>().ok()?.saturating_mul(1024);
            let percent_value = parts[4].trim_end_matches('%').parse::<f64>().ok();
            Some(ResourceDisk {
                mount_point: parts[5].to_string(),
                used,
                total,
                percent: percent_value.or_else(|| percent(used, total)),
            })
        })
        .collect()
}

fn parse_root_disk_usage(disks: &[ResourceDisk]) -> Option<(u64, u64)> {
    let root = disks
        .iter()
        .find(|disk| disk.mount_point == "/")
        .or_else(|| disks.first())?;
    Some((root.used, root.total))
}

pub fn parse_top_processes(output: &str) -> Vec<ResourceTopProcess> {
    parse_top_processes_section(extract_section(output, "TOPPROCS"))
}

fn parse_top_processes_section(section: Option<&str>) -> Vec<ResourceTopProcess> {
    let Some(section) = section else {
        return Vec::new();
    };
    section
        .lines()
        .filter_map(|line| {
            let parts = line.split('\t').collect::<Vec<_>>();
            if parts.len() >= 11 {
                let memory_percent = parts[5].trim().parse::<f64>().ok()?;
                let rss_bytes = parse_process_kib(parts[6]);
                let vsz_bytes = parse_process_kib(parts[7]);
                return Some(ResourceTopProcess {
                    pid: parts[0].trim().to_string(),
                    ppid: clean_process_field(parts[1]),
                    user: clean_process_field(parts[2]),
                    state: clean_process_field(parts[3]),
                    cpu_percent: parts[4].trim().parse::<f64>().ok(),
                    memory_percent,
                    rss_bytes,
                    vsz_bytes,
                    elapsed: clean_process_field(parts[8]),
                    command: parts[9].trim().to_string(),
                    full_command: clean_process_field(parts[10]),
                });
            }

            let parts = line.splitn(3, '\t').collect::<Vec<_>>();
            if parts.len() < 3 {
                return None;
            }
            let memory_percent = parts[1].trim().parse::<f64>().ok()?;
            Some(ResourceTopProcess {
                pid: parts[0].trim().to_string(),
                ppid: None,
                user: None,
                state: None,
                cpu_percent: None,
                memory_percent,
                rss_bytes: None,
                vsz_bytes: None,
                elapsed: None,
                command: parts[2].trim().to_string(),
                full_command: None,
            })
        })
        .collect()
}

pub fn parse_gpus(output: &str) -> Vec<ResourceGpu> {
    parse_gpu_sections(
        extract_section(output, "GPUS"),
        extract_section(output, "GPUS_INTEL_TOP"),
    )
}

fn parse_gpu_sections(section: Option<&str>, intel: Option<&str>) -> Vec<ResourceGpu> {
    let Some(section) = section else {
        return parse_intel_gpu_top_section(intel).into_iter().collect();
    };
    let mut gpus = section
        .lines()
        .filter_map(|line| parse_gpu_line(line.trim()))
        .collect::<Vec<_>>();
    if !gpus
        .iter()
        .any(|gpu| gpu.name.to_ascii_lowercase().contains("intel"))
        && let Some(intel_gpu) = parse_intel_gpu_top_section(intel)
    {
        gpus.push(intel_gpu);
    }
    gpus
}

fn parse_gpu_line(line: &str) -> Option<ResourceGpu> {
    if line.is_empty() {
        return None;
    }
    let fields = if line.contains('\t') {
        line.split('\t')
            .map(str::trim)
            .map(str::to_string)
            .collect::<Vec<_>>()
    } else {
        let parts = line.split(',').map(str::trim).collect::<Vec<_>>();
        if parts.len() < 5 {
            return None;
        }
        vec![
            parts[0].to_string(),
            parts[1..parts.len().saturating_sub(3)].join(", "),
            parts[parts.len() - 3].to_string(),
            parts[parts.len() - 2].to_string(),
            parts[parts.len() - 1].to_string(),
        ]
    };
    if fields.len() < 5 {
        return None;
    }

    let memory_used = parse_gpu_mib(&fields[3]);
    let memory_total = parse_gpu_mib(&fields[4]);
    Some(ResourceGpu {
        index: fields[0].parse().ok()?,
        name: fields[1].to_string(),
        utilization_percent: parse_gpu_percent(&fields[2]),
        memory_used,
        memory_total,
        memory_percent: match (memory_used, memory_total) {
            (Some(used), Some(total)) => percent(used, total),
            _ => None,
        },
    })
}

fn parse_gpu_percent(value: &str) -> Option<f64> {
    let trimmed = value.trim().trim_end_matches('%').trim();
    if trimmed.eq_ignore_ascii_case("N/A") {
        return None;
    }
    trimmed
        .parse::<f64>()
        .ok()
        .map(|value| value.clamp(0.0, 100.0))
}

fn parse_gpu_mib(value: &str) -> Option<u64> {
    let trimmed = value
        .trim()
        .trim_end_matches("MiB")
        .trim_end_matches("Mib")
        .trim_end_matches("MB")
        .trim();
    if trimmed.eq_ignore_ascii_case("N/A") {
        return None;
    }
    trimmed.parse::<f64>().ok().map(|mib| {
        if mib <= 0.0 {
            0
        } else {
            (mib * 1024.0 * 1024.0).round() as u64
        }
    })
}

fn parse_intel_gpu_top_section(section: Option<&str>) -> Option<ResourceGpu> {
    let section = section?;
    let utilization = parse_max_intel_busy_percent(section)?;
    Some(ResourceGpu {
        index: 0,
        name: "Intel GPU".to_string(),
        utilization_percent: Some(utilization),
        memory_used: None,
        memory_total: None,
        memory_percent: None,
    })
}

fn parse_max_intel_busy_percent(section: &str) -> Option<f64> {
    let mut max_busy: Option<f64> = None;
    let mut rest = section;
    while let Some(position) = rest.find("\"busy\"") {
        rest = &rest[position + "\"busy\"".len()..];
        let Some(colon) = rest.find(':') else {
            continue;
        };
        let after_colon = rest[colon + 1..].trim_start();
        let number = after_colon
            .chars()
            .take_while(|ch| ch.is_ascii_digit() || *ch == '.')
            .collect::<String>();
        if let Ok(value) = number.parse::<f64>() {
            let clamped = value.clamp(0.0, 100.0);
            max_busy = Some(match max_busy {
                Some(current) => current.max(clamped),
                None => clamped,
            });
        }
    }
    max_busy
}

fn clean_process_field(value: &str) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty() && trimmed != "-").then(|| trimmed.to_string())
}

fn parse_process_kib(value: &str) -> Option<u64> {
    value.trim().parse::<u64>().ok().map(|kib| kib * 1024)
}

fn percent(used: u64, total: u64) -> Option<f64> {
    if total > 0 {
        Some((used as f64 / total as f64) * 100.0)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_direct_cpu_samples_keep_network_and_disk_rate_baselines() {
        assert!(
            previous_sample_from_metrics(
                &ResourceMetrics::empty(1, MetricsSource::RttOnly),
                "===END==="
            )
            .is_none()
        );
        let first = "===CPU_DIRECT===\n20\n===NETDEV===\nen0: 1000 0 0 0 0 0 0 0 2000\n===DISK_IO===\na 10000 20000\nb 5000 6000\n===END===";
        let initial = parse_resource_metrics(first, None, 1000);
        assert_eq!(initial.disk_read_bytes_per_sec, None);
        let previous = previous_sample_from_metrics(&initial, first).unwrap();
        let second = "===CPU_DIRECT===\n30\n===NETDEV===\nen0: 3000 0 0 0 0 0 0 0 6000\n===DISK_IO===\na 14000 26000\nb 7000 10000\nnew 99999999 99999999\n===END===";
        let metrics = parse_resource_metrics(second, Some(&previous), 3000);
        assert_eq!(
            (
                metrics.disk_read_bytes_per_sec,
                metrics.disk_write_bytes_per_sec
            ),
            (Some(3000), Some(5000))
        );
        assert_eq!(
            (metrics.net_rx_bytes_per_sec, metrics.net_tx_bytes_per_sec),
            (Some(1000), Some(2000))
        );
        let reset = "===DISK_IO===\na 1 2\n===END===";
        assert_eq!(
            parse_resource_metrics(reset, Some(&previous), 3000).disk_read_bytes_per_sec,
            None
        );
        assert_eq!(
            parse_resource_metrics(second, Some(&previous), 1000).disk_write_bytes_per_sec,
            None
        );
        let rows = crate::compact_monitor_rows(&metrics, None);
        assert!(rows.contains(&crate::CompactMonitorRow::SectionHeader {
            kind: crate::MonitorSectionKind::Mounts,
            disk_io: Some(crate::MonitorDiskIoMeta {
                read: "2.9 KB/s".into(),
                write: "4.9 KB/s".into(),
                active: true,
            }),
        }));
    }

    const SAMPLE_OUTPUT: &str = r#"===STAT===
cpu  10000100 290000 3000050 46000200 16000 0 25000 0 0 0
cpu0 5000100 145000 1500050 23000200 8000 0 12000 0 0 0
cpu1 5000000 145000 1500000 23000000 8000 0 13000 0 0 0
===MEMINFO===
MemTotal:       16384000 kB
MemAvailable:   8192000 kB
Buffers:          64000 kB
Cached:         1024000 kB
SReclaimable:    128000 kB
SwapTotal:      2097152 kB
SwapFree:       1048576 kB
===LOADAVG===
0.52 0.61 0.74 1/123 4567
===NETDEV===
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 1000 0 0 0 0 0 0 0 2000 0 0 0 0 0 0 0
  eth0: 987654321 0 0 0 0 0 0 0 123456789 0 0 0 0 0 0 0
  docker0: 777 0 0 0 0 0 0 0 888 0 0 0 0 0 0 0
===DISKS===
/	53687091200	107374182400	50
/data	10737418240	53687091200	20
===GPUS===
0	NVIDIA A100-SXM4-40GB	76	20480	40960
===TOPPROCS===
123	12.5	postgres
456	8.0	rust-analyzer
===NPROC===
4
===END==="#;

    #[test]
    fn parses_full_metrics_without_first_sample_delta() {
        let metrics = parse_resource_metrics(SAMPLE_OUTPUT, None, 10_000);

        assert_eq!(metrics.source, MetricsSource::Full);
        assert_eq!(metrics.cpu_percent, None);
        assert_eq!(metrics.memory_used, Some(8_192_000 * 1024));
        assert_eq!(metrics.memory_total, Some(16_384_000 * 1024));
        assert_eq!(metrics.memory_buffers, Some(64_000 * 1024));
        assert_eq!(metrics.memory_cached, Some(1_152_000 * 1024));
        assert_eq!(metrics.swap_used, Some(1_048_576 * 1024));
        assert_eq!(metrics.disk_used, Some(53_687_091_200));
        assert_eq!(metrics.disk_total, Some(107_374_182_400));
        assert_eq!(metrics.disk_percent, Some(50.0));
        assert_eq!(metrics.disks.len(), 2);
        assert_eq!(metrics.gpus.len(), 1);
        assert_eq!(metrics.gpus[0].utilization_percent, Some(76.0));
        assert_eq!(metrics.gpus[0].memory_used, Some(20_480 * 1024 * 1024));
        assert_eq!(metrics.gpus[0].memory_total, Some(40_960 * 1024 * 1024));
        assert_eq!(metrics.gpus[0].memory_percent, Some(50.0));
        assert_eq!(metrics.top_processes.len(), 2);
        assert_eq!(metrics.net_interfaces.len(), 1);
        assert_eq!(metrics.load_avg_1, Some(0.52));
        assert_eq!(metrics.cpu_cores, Some(4));
        assert_eq!(metrics.cpu_per_core.len(), 2);
        assert_eq!(metrics.net_rx_bytes_per_sec, None);
        assert_eq!(metrics.net_tx_bytes_per_sec, None);
    }

    #[test]
    fn parses_bounded_remote_system_information() {
        let oversized_name = "x".repeat(300);
        let output = format!(
            "===SYSTEM_INFO===\n\
             system_name\t{oversized_name}\n\
             system_version\t24.04.3 LTS\n\
             architecture\taarch64\n\
             boot_time_ms\t1720000000000\n\
             uptime_seconds\t93784\n\
             ignored\tsecret\n\
             ===UNSUPPORTED===\nFreeBSD\n===END==="
        );

        let metrics = parse_resource_metrics(&output, None, 10_000);
        let system_info = metrics.system_info.expect("system info");

        assert_eq!(metrics.source, MetricsSource::Unsupported);
        assert_eq!(
            system_info
                .system_name
                .as_deref()
                .expect("bounded system name")
                .chars()
                .count(),
            256
        );
        assert_eq!(system_info.system_version.as_deref(), Some("24.04.3 LTS"));
        assert_eq!(system_info.architecture.as_deref(), Some("aarch64"));
        assert_eq!(system_info.boot_time_ms, Some(1_720_000_000_000));
        assert_eq!(system_info.uptime_seconds, Some(93_784));
    }

    #[test]
    fn parses_process_records_with_optional_fields_and_embedded_markers() {
        for (case, output, expected) in [
            (
                "extended_process_snapshot_fields",
                r#"===TOPPROCS===
1363656	1	www-data	S	12.3	4.5	262144	524288	01:02:03	node	/usr/bin/node /srv/app/server.js
1362735	1	lips	R	1.5	1.0	262144	524288		node	/usr/bin/node /srv/app/server.js
===END==="#,
                vec![
                    (
                        "1363656",
                        Some("1"),
                        Some("www-data"),
                        Some("S"),
                        Some(12.3),
                        4.5,
                        Some(268435456),
                        Some(536870912),
                        Some("01:02:03"),
                        "node",
                        Some("/usr/bin/node /srv/app/server.js"),
                    ),
                    (
                        "1362735",
                        Some("1"),
                        Some("lips"),
                        Some("R"),
                        Some(1.5),
                        1.0,
                        Some(268435456),
                        Some(536870912),
                        None,
                        "node",
                        Some("/usr/bin/node /srv/app/server.js"),
                    ),
                ],
            ),
            (
                "processes_when_shell_echoes_sampling_command",
                r#"echo '===STAT==='; grep -E '^cpu[0-9]* ' /proc/stat; echo '===TOPPROCS==='; ps ww -eo pid=,args=; echo '===END==='
===STAT===
cpu  1 2 3 4 5 6 7 8
===TOPPROCS===
1362735	1	lips	R	1.5	1.0	262144	524288		node	/usr/bin/node /srv/app/server.js
===END==="#,
                vec![(
                    "1362735",
                    Some("1"),
                    Some("lips"),
                    Some("R"),
                    Some(1.5),
                    1.0,
                    Some(268435456),
                    Some(536870912),
                    None,
                    "node",
                    Some("/usr/bin/node /srv/app/server.js"),
                )],
            ),
            (
                "process_command_lines_containing_marker_text",
                r#"===TOPPROCS===
1362735	1	lips	R	1.5	1.0	262144	524288		node	/usr/bin/node --flag ===END=== /srv/app/server.js
1363656	1	root	S	0.5	0.2	131072	262144		postgres	/usr/lib/postgresql/bin/postgres
===END==="#,
                vec![
                    (
                        "1362735",
                        Some("1"),
                        Some("lips"),
                        Some("R"),
                        Some(1.5),
                        1.0,
                        Some(268435456),
                        Some(536870912),
                        None,
                        "node",
                        Some("/usr/bin/node --flag ===END=== /srv/app/server.js"),
                    ),
                    (
                        "1363656",
                        Some("1"),
                        Some("root"),
                        Some("S"),
                        Some(0.5),
                        0.2,
                        Some(134217728),
                        Some(268435456),
                        None,
                        "postgres",
                        Some("/usr/lib/postgresql/bin/postgres"),
                    ),
                ],
            ),
            (
                "busybox_process_fallback_rows_with_empty_extended_fields",
                r#"===TOPPROCS===
42					2.5		102400		ash	ash
===END==="#,
                vec![(
                    "42",
                    None,
                    None,
                    None,
                    None,
                    2.5,
                    None,
                    Some(104857600),
                    None,
                    "ash",
                    Some("ash"),
                )],
            ),
        ] {
            let processes = parse_top_processes(output);
            let actual = processes
                .iter()
                .map(|process| {
                    (
                        process.pid.as_str(),
                        process.ppid.as_deref(),
                        process.user.as_deref(),
                        process.state.as_deref(),
                        process.cpu_percent,
                        process.memory_percent,
                        process.rss_bytes,
                        process.vsz_bytes,
                        process.elapsed.as_deref(),
                        process.command.as_str(),
                        process.full_command.as_deref(),
                    )
                })
                .collect::<Vec<_>>();
            assert_eq!(actual, expected, "{case}");
        }
    }

    #[test]
    fn process_only_sample_is_a_valid_partial_metrics_update() {
        let output = "===TOPPROCS===\n1363656\t1\twww-data\tS\t12.3\t4.5\t262144\t524288\t01:02:03\tnode\t/usr/bin/node\n===END===";

        let metrics = parse_resource_metrics(output, None, 10_000);

        assert_eq!(metrics.source, MetricsSource::Partial);
        assert_eq!(metrics.top_processes.len(), 1);
        assert_eq!(metrics.cpu_percent, None);
    }

    #[test]
    fn parses_gpu_records_across_sampling_formats() {
        for (case, output, expected) in [
            (
                "nvidia_smi_csv_gpu_snapshot",
                r#"===GPUS===
0, NVIDIA RTX 6000 Ada Generation, 97, 12000, 49140
1, NVIDIA L40S, N/A, 512, 46068
===END==="#,
                vec![
                    (
                        0,
                        "NVIDIA RTX 6000 Ada Generation",
                        Some(97.0),
                        Some(12582912000),
                        Some(51527024640),
                        Some(24.42002442002442),
                    ),
                    (
                        1,
                        "NVIDIA L40S",
                        None,
                        Some(536870912),
                        Some(48305799168),
                        Some(1.1114005383346358),
                    ),
                ],
            ),
            (
                "sysfs_and_windows_gpu_snapshot_rows",
                r#"===GPUS===
0	AMD GPU	83	2048.5	16384
1, Intel Arc A770, 12.5, 4096, 16384
===END==="#,
                vec![
                    (
                        0,
                        "AMD GPU",
                        Some(83.0),
                        Some(2148007936),
                        Some(17179869184),
                        Some(12.5030517578125),
                    ),
                    (
                        1,
                        "Intel Arc A770",
                        Some(12.5),
                        Some(4294967296),
                        Some(17179869184),
                        Some(25.0),
                    ),
                ],
            ),
            (
                "intel_gpu_top_json_fallback",
                r#"===GPUS_INTEL_TOP===
[
  {
    "engines": {
      "Render/3D/0": {"busy": 42.5, "unit": "%"},
      "Blitter/0": {"busy": 8.0, "unit": "%"}
    }
  }
]
===END==="#,
                vec![(0, "Intel GPU", Some(42.5), None, None, None)],
            ),
        ] {
            let gpus = parse_gpus(output);
            assert_eq!(gpus.len(), expected.len(), "{case}");
            for (gpu, (index, name, utilization, used, total, memory_percent)) in
                gpus.iter().zip(expected)
            {
                assert_eq!(
                    (
                        gpu.index,
                        gpu.name.as_str(),
                        gpu.utilization_percent,
                        gpu.memory_used,
                        gpu.memory_total
                    ),
                    (index, name, utilization, used, total),
                    "{case}"
                );
                match (gpu.memory_percent, memory_percent) {
                    (Some(actual), Some(expected)) => assert!(
                        (actual - expected).abs() < 0.000001,
                        "{case}: {actual} != {expected}"
                    ),
                    (actual, expected) => assert_eq!(actual, expected, "{case}"),
                }
            }
        }
    }

    #[test]
    fn cpu_direct_supports_macos_and_windows_samples() {
        let output = "===CPU_DIRECT===\n37.5\n===MEMINFO===\nMemTotal: 1024 kB\nMemAvailable: 512 kB\n===END===";
        let metrics = parse_resource_metrics(output, None, 1);

        assert_eq!(metrics.cpu_percent, Some(37.5));
        assert_eq!(metrics.source, MetricsSource::Partial);
    }
}
