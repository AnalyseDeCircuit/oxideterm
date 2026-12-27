// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

#[cfg(not(target_family = "wasm"))]
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};
use std::{future::Future, pin::Pin, time::Duration};

use serde::{Deserialize, Serialize};
#[cfg(not(target_family = "wasm"))]
use tokio::{
    runtime::Handle,
    sync::{Notify, mpsc, oneshot},
    task::JoinHandle,
    time::Instant,
};

#[cfg(not(target_family = "wasm"))]
use crate::{
    MetricsSource, PreviousResourceSample, RESOURCE_HISTORY_CAPACITY, ResourceSystemInfo,
    sampling::{Outcome, SamplingSessions, SamplingTarget, SamplingWorker},
};
use crate::{ResourceMetrics, docker_sample_command};

pub const MONITOR_SAMPLING_INTERVALS: [u64; 6] = [2, 5, 10, 15, 30, 60];
pub const DEFAULT_MONITOR_SAMPLING_INTERVAL_SECS: u64 = 10;
pub const RESOURCE_SAMPLE_INTERVAL: Duration =
    Duration::from_secs(DEFAULT_MONITOR_SAMPLING_INTERVAL_SECS);

pub fn clamp_monitor_interval_secs(interval_secs: u64) -> u64 {
    MONITOR_SAMPLING_INTERVALS
        .into_iter()
        .min_by_key(|value| value.abs_diff(interval_secs))
        .unwrap_or(DEFAULT_MONITOR_SAMPLING_INTERVAL_SECS)
}

pub fn clamp_monitor_interval(interval_secs: u64) -> Duration {
    Duration::from_secs(clamp_monitor_interval_secs(interval_secs))
}

#[test]
fn monitor_interval_snaps_to_nearest_preset() {
    for (input, expected) in [(0, 2), (4, 5), (45, 30), (999, 60)] {
        assert_eq!(clamp_monitor_interval_secs(input), expected, "{input}");
    }
}

// A full Windows sample measures around eight seconds (CIM system info,
// formatted GPU counter classes, two process passes); the timeout only bounds
// hung reads, so it needs headroom for cold-start CIM schema loads.
pub const RESOURCE_SAMPLE_TIMEOUT: Duration = Duration::from_secs(15);
pub const RESOURCE_CHANNEL_OPEN_TIMEOUT: Duration = Duration::from_secs(10);
// Host Tools samples include process and Docker tables. Keep enough room for
// normal inventories so SSH capture truncation does not look like a parser failure.
pub const RESOURCE_MAX_OUTPUT_SIZE: usize = 256 * 1024;
pub const RESOURCE_MAX_CONSECUTIVE_FAILURES: u32 = 3;

#[cfg(not(target_family = "wasm"))]
pub(crate) fn retry_delay(interval: Duration, failures: u32) -> Duration {
    interval
        .saturating_mul(2_u32.saturating_pow(failures.saturating_sub(1)))
        .min(interval.max(Duration::from_secs(120)))
}
pub const RESOURCE_END_MARKER: &str = "===END===";

const SYSTEM_INFO_COMMAND_LINUX: &str = concat!(
    "echo '===SYSTEM_INFO==='; ",
    "if [ -r /etc/os-release ]; then ",
    "awk -F= '$1==\"NAME\"{name=substr($0,index($0,\"=\")+1)} $1==\"VERSION\"{version=substr($0,index($0,\"=\")+1)} $1==\"VERSION_ID\"{version_id=substr($0,index($0,\"=\")+1)} END{gsub(/^\"|\"$/, \"\", name);gsub(/^\"|\"$/, \"\", version);gsub(/^\"|\"$/, \"\", version_id);if(name==\"\")name=\"Linux\";if(version==\"\")version=version_id;printf \"system_name\\t%s\\nsystem_version\\t%s\\n\",name,version}' /etc/os-release 2>/dev/null; ",
    "else printf 'system_name\\t%s\\nsystem_version\\t%s\\n' \"$(uname -s 2>/dev/null)\" \"$(uname -r 2>/dev/null)\"; fi; ",
    "printf 'architecture\\t%s\\n' \"$(uname -m 2>/dev/null)\"; ",
    "boot_time=$(awk '$1==\"btime\"{print $2;exit}' /proc/stat 2>/dev/null); ",
    "case \"$boot_time\" in ''|*[!0-9]*) ;; *) printf 'boot_time_ms\\t%s000\\n' \"$boot_time\" ;; esac; ",
    "uptime_seconds=$(awk '{printf \"%.0f\",$1}' /proc/uptime 2>/dev/null); ",
    "case \"$uptime_seconds\" in ''|*[!0-9]*) ;; *) printf 'uptime_seconds\\t%s\\n' \"$uptime_seconds\" ;; esac"
);
const SYSTEM_INFO_COMMAND_MACOS: &str = concat!(
    "echo '===SYSTEM_INFO==='; ",
    "printf 'system_name\\t%s\\n' \"$(sw_vers -productName 2>/dev/null || uname -s 2>/dev/null)\"; ",
    "printf 'system_version\\t%s\\n' \"$(sw_vers -productVersion 2>/dev/null || uname -r 2>/dev/null)\"; ",
    "printf 'architecture\\t%s\\n' \"$(uname -m 2>/dev/null)\"; ",
    "boot_time=$(sysctl -n kern.boottime 2>/dev/null | awk '{for(i=1;i<=NF;i++)if($i==\"sec\"){v=$(i+2);gsub(/[^0-9]/,\"\",v);print v;exit}}'); ",
    "case \"$boot_time\" in ''|*[!0-9]*) ;; *) printf 'boot_time_ms\\t%s000\\n' \"$boot_time\"; now=$(date +%s 2>/dev/null); if [ -n \"$now\" ]; then printf 'uptime_seconds\\t%s\\n' \"$((now-boot_time))\"; fi ;; esac"
);
const SYSTEM_INFO_COMMAND_UNIX: &str = concat!(
    "echo '===SYSTEM_INFO==='; ",
    "printf 'system_name\\t%s\\n' \"$(uname -s 2>/dev/null)\"; ",
    "printf 'system_version\\t%s\\n' \"$(uname -r 2>/dev/null)\"; ",
    "printf 'architecture\\t%s\\n' \"$(uname -m 2>/dev/null)\"; ",
    "boot_time=$(sysctl -n kern.boottime 2>/dev/null | awk '{for(i=1;i<=NF;i++)if($i==\"sec\"){v=$(i+2);gsub(/[^0-9]/,\"\",v);print v;exit}}'); ",
    "case \"$boot_time\" in ''|*[!0-9]*) ;; *) printf 'boot_time_ms\\t%s000\\n' \"$boot_time\"; now=$(date +%s 2>/dev/null); if [ -n \"$now\" ]; then printf 'uptime_seconds\\t%s\\n' \"$((now-boot_time))\"; fi ;; esac"
);

const METRICS_COMMAND_LINUX_SYSTEM: &str = concat!(
    "echo '===STAT==='; awk '/^cpu[0-9]* / && NF>=9 {print $1,$2,$3,$4,$5,$6,$7,$8,$9}' /proc/stat 2>/dev/null; ",
    "echo '===MEMINFO==='; grep -E '^(MemTotal|MemAvailable|MemFree|Buffers|Cached|SReclaimable|SwapTotal|SwapFree):' /proc/meminfo 2>/dev/null; ",
    "echo '===LOADAVG==='; awk '{print $1,$2,$3}' /proc/loadavg 2>/dev/null; ",
    // Match the parser's interface exclusions and retain only byte counters in its wire layout.
    "echo '===NETDEV==='; awk -F: 'NF==2 {name=$1;gsub(/^[[:space:]]+|[[:space:]]+$/,\"\",name);if(name==\"lo\" || name~/^(veth|docker|br-|virbr|cni|flannel)/)next;data=$2;sub(/^[[:space:]]+/,\"\",data);n=split(data,v,/[[:space:]]+/);if(n>=9)printf \"%s: %s 0 0 0 0 0 0 0 %s\\n\",name,v[1],v[9]}' /proc/net/dev 2>/dev/null; ",
    "echo '===NPROC==='; (nproc 2>/dev/null || grep -c '^processor' /proc/cpuinfo 2>/dev/null || true); ",
    // Decimal float formatting avoids mawk's 32-bit integer printf limit.
    "echo '===DISKS==='; df -P -k 2>/dev/null | awk 'NR>1 && $1 ~ /^\\/dev/ {p=$5; gsub(/%/,\"\",p); printf \"%s\\t%.0f\\t%.0f\\t%s\\n\", $6, $3*1024, $2*1024, p}'"
);
// Keep process sampling on short, machine-readable `ps` output. A previous
// `/proc` walker could emit a non-empty but unusable table, preventing fallback
// and leaving the Host Tools process page empty on otherwise healthy Linux hosts.
const METRICS_COMMAND_LINUX_PROCESSES: &str = concat!(
    "echo '===TOPPROCS==='; ",
    "mem_total=$(awk '/^MemTotal:/{print $2; exit}' /proc/meminfo 2>/dev/null); ",
    "emit_full_ps_rows() { awk 'NR<=200 && $1 ~ /^[0-9]+$/ {pid=$1;ppid=$2;user=$3;stat=$4;cpu=$5;mem=$6;rss=$7;vsz=$8;etime=$9;comm=$10;cmd=$0;sub(\"^([[:space:]]*[^[:space:]]+){10}[[:space:]]*\", \"\", cmd);gsub(/\\t/,\" \",cmd);if(cmd==\"\")cmd=comm;if(length(cmd)>240)cmd=substr(cmd,1,240);printf \"%s\\t%s\\t%s\\t%s\\t%.1f\\t%.1f\\t%s\\t%s\\t%s\\t%s\\t%s\\n\",pid,ppid,user,stat,cpu,mem,rss,vsz,etime,comm,cmd}'; }; ",
    "if ps ww -eo pid=,ppid=,user=,stat=,pcpu=,pmem=,rss=,vsz=,etime=,comm=,args= --sort=-pmem >/dev/null 2>&1; then ",
    "ps ww -eo pid=,ppid=,user=,stat=,pcpu=,pmem=,rss=,vsz=,etime=,comm=,args= --sort=-pmem 2>/dev/null | emit_full_ps_rows; ",
    "elif ps ww -eo pid=,ppid=,user=,stat=,pcpu=,pmem=,rss=,vsz=,etime=,comm=,args= >/dev/null 2>&1; then ",
    "ps ww -eo pid=,ppid=,user=,stat=,pcpu=,pmem=,rss=,vsz=,etime=,comm=,args= 2>/dev/null | sort -k6 -rn | emit_full_ps_rows; ",
    "else ",
    "ps -o pid,vsz,comm 2>/dev/null | awk -v total=\"$mem_total\" 'NR>1 && NR<=201 && $1 ~ /^[0-9]+$/ {vsz=$2;mem=(total>0?vsz*100/total:0);gsub(/\\t/,\" \",$3);printf \"%s\\t\\t\\t\\t\\t%.1f\\t\\t%s\\t\\t%s\\t%s\\n\",$1,mem,vsz,$3,$3}'; ",
    "fi"
);
const METRICS_COMMAND_LINUX_GPU: &str = concat!(
    "echo '===GPUS==='; ",
    "if command -v nvidia-smi >/dev/null 2>&1; then ",
    "nvidia-smi --query-gpu=index,name,utilization.gpu,memory.used,memory.total --format=csv,noheader,nounits 2>/dev/null; ",
    "else ",
    "idx=0; ",
    "for dev in /sys/class/drm/card*/device; do ",
    "[ -d \"$dev\" ] || continue; ",
    "vendor=$(cat \"$dev/vendor\" 2>/dev/null); ",
    "case \"$vendor\" in 0x1002|0x8086) ;; *) continue ;; esac; ",
    "util=$(cat \"$dev/gpu_busy_percent\" 2>/dev/null || true); ",
    "total=$(cat \"$dev/mem_info_vram_total\" 2>/dev/null || true); ",
    "used=$(cat \"$dev/mem_info_vram_used\" 2>/dev/null || true); ",
    "[ -n \"$util$used$total\" ] || continue; ",
    "if [ -r \"$dev/product_name\" ]; then name=$(cat \"$dev/product_name\" 2>/dev/null); elif [ \"$vendor\" = \"0x8086\" ]; then name='Intel GPU'; else name='AMD GPU'; fi; ",
    "used_mib=$(awk -v v=\"$used\" 'BEGIN{if(v~/^[0-9]+$/)printf \"%.0f\",v/1048576; else printf \"\"}'); ",
    "total_mib=$(awk -v v=\"$total\" 'BEGIN{if(v~/^[0-9]+$/)printf \"%.0f\",v/1048576; else printf \"\"}'); ",
    "printf \"%s,%s,%s,%s,%s\\n\" \"$idx\" \"$name\" \"$util\" \"$used_mib\" \"$total_mib\"; ",
    "idx=$((idx+1)); ",
    "done; ",
    "if [ \"$idx\" -eq 0 ] && command -v rocm-smi >/dev/null 2>&1; then ",
    "rocm-smi --showuse --showmemuse --showproductname --csv 2>/dev/null | awk -F, 'NR>1 {gsub(/^ +| +$/, \"\", $0); idx=$1; name=$2; util=$3; mem=$4; gsub(/[^0-9.]/, \"\", idx); gsub(/^ +| +$/, \"\", name); gsub(/[^0-9.]/, \"\", util); gsub(/[^0-9.]/, \"\", mem); if(idx!=\"\") printf \"%s,%s,%s,,\\n\", idx, name, util}'; ",
    "fi; ",
    "fi; ",
    "echo '===GPUS_INTEL_TOP==='; ",
    "if command -v intel_gpu_top >/dev/null 2>&1 && command -v timeout >/dev/null 2>&1; then ",
    "timeout 3 intel_gpu_top -J -s 1000 -n 2 -o - 2>/dev/null || true; ",
    "fi"
);
const METRICS_COMMAND_MACOS_DISK_IO: &str = concat!(
    "echo '===DISK_IO==='; ",
    "ioreg -r -c IOBlockStorageDriver -d 1 -l -w 0 2>/dev/null | awk '",
    "/^\\+-o/ {id=$0; sub(/^.* id /,\"\",id); sub(/,.*/,\"\",id)} ",
    "/\"Statistics\" = / {read=\"\"; written=\"\"; n=split($0,fields,\",\"); for(i=1;i<=n;i++) {v=fields[i]; sub(/^.*=/,\"\",v); gsub(/[^0-9]/,\"\",v); if(fields[i] ~ /\"Bytes \\(Read\\)\"=/)read=v; if(fields[i] ~ /\"Bytes \\(Write\\)\"=/)written=v} if(id!=\"\" && read!=\"\" && written!=\"\")printf \"%s\\t%s\\t%s\\n\",id,read,written}'"
);
const METRICS_COMMAND_MACOS_SYSTEM: &str = "echo '===CPU_DIRECT==='; cpuline=$(top -l 1 -s 0 -n 0 2>/dev/null | grep 'CPU usage:' | head -1); echo \"$cpuline\" | awk '{for(i=1;i<=NF;i++){if($(i+1)~/^idle/){v=$i;gsub(/%/,\"\",v);printf \"%.1f\\n\",100-v}}}'; echo '===MEMINFO==='; pagesize=$(sysctl -n hw.pagesize 2>/dev/null || echo 4096); memtotal=$(sysctl -n hw.memsize 2>/dev/null | awk '{printf \"%d\",$1/1024}'); vm_stat 2>/dev/null | awk -v ps=\"$pagesize\" -v total=\"$memtotal\" 'BEGIN{free=0;spec=0;inactive=0;purgeable=0} /^Pages free:/{gsub(/[^0-9]/,\"\",$NF);free=$NF} /^Pages speculative:/{gsub(/[^0-9]/,\"\",$NF);spec=$NF} /^Pages inactive:/{gsub(/[^0-9]/,\"\",$NF);inactive=$NF} /^Pages purgeable:/{gsub(/[^0-9]/,\"\",$NF);purgeable=$NF} END{avail=int((free+spec+inactive+purgeable)*ps/1024); printf \"MemTotal: %d kB\\nMemAvailable: %d kB\\n\",total,avail}'; sysctl vm.swapusage 2>/dev/null | awk '{for(i=1;i<=NF;i++){if($i==\"total\"&&$(i+1)==\"=\"){v=$(i+2);m=1024;if(v~/G/)m=1048576;gsub(/[MmGg]/,\"\",v);total=v*m} if($i==\"used\"&&$(i+1)==\"=\"){v=$(i+2);m=1024;if(v~/G/)m=1048576;gsub(/[MmGg]/,\"\",v);used=v*m}} printf \"SwapTotal: %.0f kB\\nSwapFree: %.0f kB\\n\",total,total-used}'; echo '===LOADAVG==='; sysctl -n vm.loadavg 2>/dev/null | tr -d '{}'; echo '===NETDEV==='; netstat -ib 2>/dev/null | awk '/^[a-z]/&&$3~/Link/&&$1!~/^lo/{if($4~/:/){rx=$7;tx=$10}else{rx=$6;tx=$9};if((rx+0)>0){gsub(/[\\*]/,\"\",$1);printf \"%s: %s 0 0 0 0 0 0 0 %s\\n\",$1,rx,tx}}'; echo '===NPROC==='; sysctl -n hw.logicalcpu 2>/dev/null; echo '===DISKS==='; df -P -k 2>/dev/null | awk 'NR>1 && $1 ~ /^\\/dev/ && ($6==\"/\" || $6 ~ /^\\/Volumes\\//) {p=$5; gsub(/%/,\"\",p); printf \"%s\\t%d\\t%d\\t%s\\n\", $6, $3*1024, $2*1024, p}'";
const METRICS_COMMAND_MACOS_PROCESSES: &str = "echo '===TOPPROCS==='; ps axww -o pid=,ppid=,user=,stat=,pcpu=,pmem=,rss=,vsz=,etime=,comm=,command= 2>/dev/null | sort -k6 -rn | awk 'NR<=200 {pid=$1;ppid=$2;user=$3;stat=$4;cpu=$5;mem=$6;rss=$7;vsz=$8;etime=$9;comm=$10;$1=$2=$3=$4=$5=$6=$7=$8=$9=$10=\"\";sub(/^ +/,\"\");gsub(/\\t/,\" \");printf \"%s\\t%s\\t%s\\t%s\\t%.1f\\t%.1f\\t%s\\t%s\\t%s\\t%s\\t%s\\n\",pid,ppid,user,stat,cpu,mem,rss,vsz,etime,comm,$0}'";
const METRICS_COMMAND_UNSUPPORTED: &str =
    "echo '===UNSUPPORTED==='; uname -s 2>/dev/null || echo unknown";

/// Selects only the recurring probes the user has enabled.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResourceSamplingConfig {
    pub sample_interval_secs: u64,
    pub processes_interval_secs: u64,
    pub system: bool,
    pub gpu: bool,
    pub processes: bool,
    pub docker: bool,
    /// Inventory sampler. It is separate from `docker` so a metrics-only caller
    /// or test can keep the docker section without opening a second shell.
    pub containers: bool,
    /// Container inventory cadence. It is part of this config because changing
    /// it has to restart the sampler so the new tick is picked up.
    pub container_interval_secs: u64,
}

impl ResourceSamplingConfig {
    fn has_system_probe(self) -> bool {
        self.system || self.gpu || self.docker
    }

    #[cfg(not(target_family = "wasm"))]
    fn primary_target(self) -> Option<SamplingTarget> {
        if self.has_system_probe() {
            Some(SamplingTarget::Monitor)
        } else {
            self.processes.then_some(SamplingTarget::Processes)
        }
    }

    pub fn is_empty(self) -> bool {
        !self.has_system_probe() && !self.processes && !self.containers
    }
}

impl Default for ResourceSamplingConfig {
    fn default() -> Self {
        Self {
            sample_interval_secs: DEFAULT_MONITOR_SAMPLING_INTERVAL_SECS,
            processes_interval_secs: DEFAULT_MONITOR_SAMPLING_INTERVAL_SECS,
            system: true,
            gpu: true,
            processes: true,
            docker: true,
            containers: true,
            container_interval_secs: crate::container::DEFAULT_CONTAINER_SAMPLING_INTERVAL_SECS,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfilerState {
    Running,
    #[default]
    Stopped,
    Degraded,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfilerUpdate {
    pub connection_id: String,
    pub metrics: ResourceMetrics,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConnectionProfilerSnapshot {
    pub metrics: Option<ResourceMetrics>,
    pub history: Vec<ResourceMetrics>,
    pub state: ProfilerState,
    pub failure: Option<ProfilerFailure>,
}

/// Keep failure stages without retaining commands, output, or authentication prompts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProfilerFailure {
    OpenSession,
    LoginAction,
    CredentialRequired,
    ReadSample,
    NoMetrics,
}

impl ProfilerFailure {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::OpenSession => "profiler.panel.session_failed",
            Self::LoginAction => "profiler.panel.login_failed",
            Self::CredentialRequired => "profiler.probe.credential_required",
            Self::ReadSample => "profiler.panel.sample_read_failed",
            Self::NoMetrics => "profiler.panel.sample_unrecognized",
        }
    }

    // Samplers expose string errors. Only pass recognized codes on to the UI.
    #[cfg(not(target_family = "wasm"))]
    fn login_failure(code: &str) -> Option<Self> {
        [Self::LoginAction, Self::CredentialRequired]
            .into_iter()
            .find(|failure| failure.label_key() == code)
    }
}

pub type ResourceSamplerFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug)]
pub enum ResourceSampleError {
    OutputLimit { channel_reusable: bool },
    Failed(String),
}

#[cfg(not(target_family = "wasm"))]
impl ResourceSampleError {
    pub(crate) fn channel_reusable(&self) -> bool {
        matches!(
            self,
            Self::OutputLimit {
                channel_reusable: true
            }
        )
    }
}

impl From<String> for ResourceSampleError {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

impl std::fmt::Display for ResourceSampleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::OutputLimit { .. } => f.write_str("Sample output exceeded the size limit"),
            Self::Failed(message) => f.write_str(message),
        }
    }
}

pub trait ResourceSampleShell: Send {
    fn sample_until<'a>(
        &'a mut self,
        command: &'a str,
        end_marker: &'a str,
        timeout: Duration,
        max_output_size: usize,
    ) -> ResourceSamplerFuture<'a, Result<String, ResourceSampleError>>;

    fn close<'a>(&'a mut self) -> ResourceSamplerFuture<'a, Result<(), String>>;
}

pub trait ResourceSampler: Send + Sync + 'static {
    fn open_shell<'a>(
        &'a self,
        init_command: &'a str,
        timeout: Duration,
    ) -> ResourceSamplerFuture<'a, Result<Box<dyn ResourceSampleShell>, String>>;
}

#[cfg(not(target_family = "wasm"))]
#[derive(Clone)]
struct StoredSample {
    system: Arc<ResourceMetrics>,
    processes: Arc<Vec<crate::ResourceTopProcess>>,
    timestamp_ms: u64,
}

#[cfg(not(target_family = "wasm"))]
impl StoredSample {
    fn into_metrics(self) -> ResourceMetrics {
        let mut metrics = Arc::unwrap_or_clone(self.system);
        metrics.timestamp_ms = self.timestamp_ms;
        metrics.top_processes = Arc::unwrap_or_clone(self.processes);
        metrics
    }
}

#[cfg(not(target_family = "wasm"))]
#[derive(Clone)]
struct SampleHistory {
    metrics: Option<StoredSample>,
    history: std::collections::VecDeque<StoredSample>,
    state: ProfilerState,
    failure: Option<ProfilerFailure>,
}

#[cfg(not(target_family = "wasm"))]
struct ConnectionProfilerEntry {
    snapshot: SampleHistory,
    config: ResourceSamplingConfig,
    /// Latest engine-agnostic container inventory. It is stored beside the
    /// metrics rather than inside them: the list is large, changes on a slower
    /// cadence, and must not enter metric history or Docker projections.
    containers: Option<Arc<crate::container::ContainerSamplingSnapshot>>,
    /// Identity of the container sampling task that may write `containers`.
    /// A restarted profiler increments this so a task from the previous entry
    /// cannot overwrite the new entry's inventory.
    container_generation: u64,
    stop_tx: Option<oneshot::Sender<()>>,
    refresh: Option<Arc<Notify>>,
    /// Wakes the container sampler for on-demand refreshes (panel open, panel
    /// refresh, or a mutation that should not wait for the next tick).
    container_refresh: Option<Arc<Notify>>,
    task: Option<JoinHandle<()>>,
}

#[cfg(not(target_family = "wasm"))]
#[derive(Clone)]
struct CachedSystemInfo {
    value: ResourceSystemInfo,
    sampled_at_ms: u64,
}

#[cfg(not(target_family = "wasm"))]
impl CachedSystemInfo {
    fn snapshot_at(&self, timestamp_ms: u64) -> ResourceSystemInfo {
        let mut value = self.value.clone();
        if let Some(sampled_uptime) = value.uptime_seconds {
            let elapsed_seconds = timestamp_ms.saturating_sub(self.sampled_at_ms) / 1_000;
            value.uptime_seconds = Some(sampled_uptime.saturating_add(elapsed_seconds));
        }
        value
    }
}

#[cfg(not(target_family = "wasm"))]
#[derive(Clone, Default)]
pub struct ProfilerRegistry {
    pub(crate) sampling: SamplingSessions,
    profilers: Arc<Mutex<HashMap<String, ConnectionProfilerEntry>>>,
    lifecycle: Arc<Mutex<()>>,
    background_throttled: Arc<AtomicBool>,
    pub(crate) cadence_wake: Arc<Notify>,
    next_container_generation: Arc<AtomicU64>,
}

#[cfg(not(target_family = "wasm"))]
impl ProfilerRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Alternate views own their workers and history independently. A handoff
    /// for the same connection and target must keep its retry deadline and stop state.
    pub fn with_shared_sampling_sessions(&self) -> Self {
        Self::with_sessions(self.sampling.clone())
    }

    pub(crate) fn with_sessions(sampling: SamplingSessions) -> Self {
        Self {
            sampling,
            ..Self::default()
        }
    }

    pub(crate) fn monitor_wake(&self, id: &str) -> Option<Arc<Notify>> {
        let profilers = lock(&self.profilers);
        let entry = profilers.get(id)?;
        entry
            .refresh
            .clone()
            .filter(|_| entry.config.has_system_probe())
    }

    pub(crate) fn refresh_target(&self, id: &str) -> Option<SamplingTarget> {
        lock(&self.profilers).get(id)?.config.primary_target()
    }

    pub fn set_background_throttled(&self, throttled: bool) {
        let previous = self.background_throttled.swap(throttled, Ordering::AcqRel);
        if previous && !throttled {
            // Returning to foreground focus should promptly re-evaluate wait deadlines.
            self.cadence_wake.notify_waiters();
        }
    }

    /// Background throttling stretches the container cadence too, so a 5s
    /// panel interval does not keep probing the remote host in the background.
    pub fn background_throttled(&self) -> bool {
        self.background_throttled.load(Ordering::Acquire)
    }

    /// Start is Tauri-compatible: running profilers are idempotent, while
    /// stopped/degraded entries are dropped and recreated with empty history.
    pub fn start(&self, connection_id: impl Into<String>) -> bool {
        let connection_id = connection_id.into();
        let _lifecycle = lock(&self.lifecycle);
        let mut profilers = lock(&self.profilers);
        if matches!(
            profilers
                .get(&connection_id)
                .map(|entry| entry.snapshot.state),
            Some(ProfilerState::Running)
        ) {
            return false;
        }

        let previous = profilers.insert(
            connection_id.clone(),
            ConnectionProfilerEntry {
                snapshot: running_snapshot(),
                config: ResourceSamplingConfig::default(),
                containers: None,
                container_generation: 0,
                stop_tx: None,
                refresh: None,
                container_refresh: None,
                task: None,
            },
        );
        drop(profilers);
        if let Some(previous) = previous {
            self.detach_workers(&connection_id, &previous);
        }
        true
    }

    pub fn start_with_sampler(
        &self,
        connection_id: impl Into<String>,
        sampler: Arc<dyn ResourceSampler>,
        os_type: impl Into<String>,
        update_tx: Option<mpsc::Sender<()>>,
    ) -> bool {
        let spawn_handle = Handle::try_current().ok();
        self.start_with_sampler_on_handle(
            connection_id,
            sampler,
            os_type,
            ResourceSamplingConfig::default(),
            update_tx,
            spawn_handle,
        )
    }

    pub fn start_with_sampler_on(
        &self,
        connection_id: impl Into<String>,
        sampler: Arc<dyn ResourceSampler>,
        os_type: impl Into<String>,
        update_tx: Option<mpsc::Sender<()>>,
        handle: Handle,
    ) -> bool {
        self.start_with_sampler_on_config(
            connection_id,
            sampler,
            os_type,
            ResourceSamplingConfig::default(),
            update_tx,
            handle,
        )
    }

    /// Restarts a running sampler when its enabled probe set changes.
    pub fn start_with_sampler_on_config(
        &self,
        connection_id: impl Into<String>,
        sampler: Arc<dyn ResourceSampler>,
        os_type: impl Into<String>,
        config: ResourceSamplingConfig,
        update_tx: Option<mpsc::Sender<()>>,
        handle: Handle,
    ) -> bool {
        self.start_with_sampler_on_handle(
            connection_id,
            sampler,
            os_type,
            config,
            update_tx,
            Some(handle),
        )
    }

    fn start_with_sampler_on_handle(
        &self,
        connection_id: impl Into<String>,
        sampler: Arc<dyn ResourceSampler>,
        os_type: impl Into<String>,
        config: ResourceSamplingConfig,
        update_tx: Option<mpsc::Sender<()>>,
        spawn_handle: Option<Handle>,
    ) -> bool {
        let connection_id = connection_id.into();
        let os_type = os_type.into();
        // Serialize ownership changes, not sample delivery or status reads.
        let _lifecycle = lock(&self.lifecycle);
        let previous = {
            let mut profilers = lock(&self.profilers);
            if profilers.get(&connection_id).is_some_and(|entry| {
                entry.snapshot.state == ProfilerState::Running && entry.config == config
            }) {
                return false;
            }
            profilers.remove(&connection_id)
        };
        if let Some(mut previous) = previous {
            self.detach_workers(&connection_id, &previous);
            if let Some(stop_tx) = previous.stop_tx.take() {
                let _ = stop_tx.send(());
            }
        }
        let (stop_tx, stop_rx) = oneshot::channel();
        let refresh = Arc::new(Notify::new());
        let container_refresh = config.containers.then(|| Arc::new(Notify::new()));
        let worker;
        let container_worker;
        let container_generation = self
            .next_container_generation
            .fetch_add(1, Ordering::AcqRel)
            + 1;
        {
            worker = config
                .primary_target()
                .map(|target| self.sampling.attach(&connection_id, target, &refresh));
            container_worker = container_refresh.as_ref().map(|wake| {
                self.sampling
                    .attach(&connection_id, SamplingTarget::Containers, wake)
            });
            lock(&self.profilers).insert(
                connection_id.clone(),
                ConnectionProfilerEntry {
                    snapshot: running_snapshot(),
                    config,
                    containers: None,
                    container_generation,
                    stop_tx: Some(stop_tx),
                    refresh: Some(refresh.clone()),
                    container_refresh: container_refresh.clone(),
                    task: None,
                },
            );
        }

        let registry = self.clone();
        let task_connection_id = connection_id.clone();
        let task_future = async move {
            // Container inventory runs in its own shell task so a slow engine
            // probe never delays CPU/memory samples. Dropping the handle when
            // the profiler loop ends closes that shell and stops the task.
            let _container_task = container_worker.map(|worker| {
                crate::container::start_container_sampling_on(
                    task_connection_id.clone(),
                    sampler.clone(),
                    os_type.clone(),
                    config.container_interval_secs,
                    registry.clone(),
                    update_tx.clone(),
                    worker,
                    container_generation,
                )
            });
            sample_loop(
                registry,
                task_connection_id,
                sampler,
                os_type,
                config,
                update_tx,
                stop_rx,
                worker,
            )
            .await;
        };

        if let Some(handle) = spawn_handle {
            let task = handle.spawn(task_future);
            if let Some(entry) = lock(&self.profilers).get_mut(&connection_id) {
                entry.task = Some(task);
            }
        } else {
            spawn_profiler_thread(task_future);
        }
        tracing::debug!(connection_id = %connection_id, "connection monitor profiler started");
        true
    }

    fn detach_workers(&self, id: &str, entry: &ConnectionProfilerEntry) {
        for wake in [&entry.refresh, &entry.container_refresh]
            .into_iter()
            .flatten()
        {
            self.sampling.detach(id, wake);
        }
    }

    pub fn stop(&self, connection_id: &str) -> bool {
        let _lifecycle = lock(&self.lifecycle);
        let Some(mut entry) = lock(&self.profilers).remove(connection_id) else {
            return false;
        };
        self.detach_workers(connection_id, &entry);
        if let Some(stop_tx) = entry.stop_tx.take() {
            let _ = stop_tx.send(());
        }
        tracing::debug!(connection_id, "connection monitor profiler stopped");
        true
    }

    pub fn remove(&self, connection_id: &str) -> bool {
        self.stop(connection_id)
    }

    pub fn stop_all(&self) {
        let keys = lock(&self.profilers).keys().cloned().collect::<Vec<_>>();
        for key in keys {
            self.stop(&key);
        }
    }

    pub fn mark_degraded(&self, connection_id: &str) -> bool {
        self.mark_degraded_for(connection_id, None)
    }

    fn mark_degraded_for(&self, connection_id: &str, owner: Option<&Arc<Notify>>) -> bool {
        let mut profilers = lock(&self.profilers);
        let Some(entry) = profilers.get_mut(connection_id) else {
            return false;
        };
        // A retiring loop can finish after a new profiler has taken its ID.
        if owner.is_some_and(|owner| {
            entry
                .refresh
                .as_ref()
                .is_none_or(|current| !Arc::ptr_eq(current, owner))
        }) {
            return false;
        }
        if entry.snapshot.state != ProfilerState::Degraded {
            tracing::warn!(connection_id, "connection monitor profiler marked degraded");
        }
        entry.snapshot.state = ProfilerState::Degraded;
        // The profiler loop is retiring its inventory task. A late sample
        // must not leave a permanently healthy inventory on a stopped loop.
        entry.containers = None;
        true
    }

    pub fn record_metrics(&self, update: ProfilerUpdate) -> bool {
        self.record_tick(update, ResourceSamplingConfig::default())
    }

    fn record_tick(&self, update: ProfilerUpdate, tick: ResourceSamplingConfig) -> bool {
        self.record_tick_for(update, tick, None)
    }

    fn record_tick_for(
        &self,
        mut update: ProfilerUpdate,
        tick: ResourceSamplingConfig,
        result: Option<(&Arc<Notify>, Option<ProfilerFailure>, bool)>,
    ) -> bool {
        let mut profilers = lock(&self.profilers);
        let Some(entry) = profilers.get_mut(&update.connection_id) else {
            return false;
        };
        if let Some((owner, failure, stopped)) = result {
            if entry
                .refresh
                .as_ref()
                .is_none_or(|current| !Arc::ptr_eq(owner, current))
            {
                return false;
            }
            entry.snapshot.failure = failure;
            entry.snapshot.state = if stopped {
                ProfilerState::Degraded
            } else {
                ProfilerState::Running
            };
        } else if matches!(
            update.metrics.source,
            MetricsSource::Full | MetricsSource::Partial
        ) {
            entry.snapshot.failure = None;
        }
        let previous = entry.snapshot.metrics.take();
        if tick.system
            && let Some(previous) = &previous
        {
            // Basic terminal ticks leave the last page-only readings intact.
            if entry.config.gpu && !tick.gpu {
                update.metrics.gpus.clone_from(&previous.system.gpus);
            }
            if entry.config.docker && !tick.docker {
                update.metrics.docker.clone_from(&previous.system.docker);
            }
        }
        let timestamp_ms = update.metrics.timestamp_ms;
        let processes = if !tick.processes
            && tick.has_system_probe()
            && let Some(previous) = &previous
        {
            previous.processes.clone()
        } else {
            Arc::new(std::mem::take(&mut update.metrics.top_processes))
        };
        let system = if !tick.has_system_probe()
            && let Some(previous) = &previous
        {
            previous.system.clone()
        } else {
            Arc::new(update.metrics)
        };
        let sample = StoredSample {
            system,
            processes,
            timestamp_ms,
        };
        let mut expired = None;
        if tick.has_system_probe() {
            let history = &mut entry.snapshot.history;
            if history.len() == RESOURCE_HISTORY_CAPACITY {
                expired = history.pop_front();
            }
            history.push_back(sample.clone());
        }
        entry.snapshot.metrics = Some(sample);
        drop(profilers);
        drop((previous, expired));
        true
    }

    pub fn process_snapshot(
        &self,
        connection_id: &str,
    ) -> Option<Arc<Vec<crate::ResourceTopProcess>>> {
        Some(
            lock(&self.profilers)
                .get(connection_id)?
                .snapshot
                .metrics
                .as_ref()?
                .processes
                .clone(),
        )
    }

    pub fn latest(&self, connection_id: &str) -> Option<ResourceMetrics> {
        self.current(connection_id)?.0
    }

    /// The system monitor does not display process rows or process-only timestamps.
    pub fn system_sample(&self, id: &str) -> Option<(Option<Arc<ResourceMetrics>>, ProfilerState)> {
        let profilers = lock(&self.profilers);
        let snapshot = &profilers.get(id)?.snapshot;
        Some((
            snapshot
                .metrics
                .as_ref()
                .map(|sample| sample.system.clone()),
            snapshot.state,
        ))
    }

    /// Store an inventory sample without touching metric history; the caller
    /// also pulses the UI channel because this data has its own cadence.
    /// `generation` must match the entry's current sampling task, otherwise the
    /// sample belongs to a profiler that was restarted and is dropped.
    pub fn record_containers(
        &self,
        connection_id: &str,
        generation: u64,
        snapshot: crate::container::ContainerSamplingSnapshot,
    ) -> bool {
        let mut profilers = lock(&self.profilers);
        let Some(entry) = profilers.get_mut(connection_id) else {
            return false;
        };
        if entry.container_generation != generation
            || entry.snapshot.state != ProfilerState::Running
        {
            return false;
        }
        entry.containers = Some(Arc::new(snapshot));
        true
    }

    pub fn container_snapshot(
        &self,
        connection_id: &str,
    ) -> Option<crate::container::ContainerSamplingSnapshot> {
        self.shared_container_snapshot(connection_id)
            .as_deref()
            .cloned()
    }

    pub fn shared_container_snapshot(
        &self,
        connection_id: &str,
    ) -> Option<Arc<crate::container::ContainerSamplingSnapshot>> {
        lock(&self.profilers)
            .get(connection_id)
            .and_then(|entry| entry.containers.clone())
    }

    pub fn failure(&self, connection_id: &str) -> Option<ProfilerFailure> {
        lock(&self.profilers)
            .get(connection_id)
            .and_then(|entry| entry.snapshot.failure)
    }

    pub fn history(&self, connection_id: &str) -> Vec<ResourceMetrics> {
        let samples = lock(&self.profilers)
            .get(connection_id)
            .map(|entry| entry.snapshot.history.clone())
            .unwrap_or_default();
        samples
            .into_iter()
            .map(StoredSample::into_metrics)
            .collect()
    }

    pub fn trend_history(&self, connection_id: &str) -> Vec<crate::ResourceTrendSample> {
        lock(&self.profilers)
            .get(connection_id)
            .map(|entry| {
                entry
                    .snapshot
                    .history
                    .iter()
                    .map(|sample| crate::ResourceTrendSample {
                        timestamp_ms: sample.timestamp_ms,
                        cpu_percent: sample.system.cpu_percent,
                        rx_bytes_per_sec: sample.system.net_rx_bytes_per_sec,
                        tx_bytes_per_sec: sample.system.net_tx_bytes_per_sec,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn state(&self, connection_id: &str) -> Option<ProfilerState> {
        lock(&self.profilers)
            .get(connection_id)
            .map(|entry| entry.snapshot.state)
    }

    pub fn snapshot(&self, connection_id: &str) -> Option<ConnectionProfilerSnapshot> {
        let snapshot = lock(&self.profilers).get(connection_id)?.snapshot.clone();
        Some(ConnectionProfilerSnapshot {
            metrics: snapshot.metrics.map(StoredSample::into_metrics),
            history: snapshot
                .history
                .into_iter()
                .map(StoredSample::into_metrics)
                .collect(),
            state: snapshot.state,
            failure: snapshot.failure,
        })
    }

    /// Return the live state without cloning history for high-frequency UI renders.
    pub fn current(&self, connection_id: &str) -> Option<(Option<ResourceMetrics>, ProfilerState)> {
        let (sample, state) = lock(&self.profilers)
            .get(connection_id)
            .map(|entry| (entry.snapshot.metrics.clone(), entry.snapshot.state))?;
        Some((sample.map(StoredSample::into_metrics), state))
    }

    pub fn connection_ids(&self) -> Vec<String> {
        lock(&self.profilers).keys().cloned().collect()
    }
}

pub fn build_sample_command(os_type: &str) -> String {
    build_sample_command_for(os_type, ResourceSamplingConfig::default())
}

pub fn build_sample_command_for(os_type: &str, config: ResourceSamplingConfig) -> String {
    build_sample_command_with_system_info(os_type, config, true)
}

fn build_sample_command_with_system_info(
    os_type: &str,
    config: ResourceSamplingConfig,
    include_system_info: bool,
) -> String {
    if matches!(os_type, "Windows" | "windows") {
        return build_windows_sample_command(config, include_system_info);
    }

    // A prompt or terminal control sequence can still be on the current line.
    // Start the first marker on its own line, just like the following sections.
    let mut commands = vec!["echo".to_owned()];
    if include_system_info && config.system {
        let system_info = match os_type {
            "Linux" | "linux" | "Windows_MinGW" | "Windows_MSYS" | "Windows_Cygwin" => {
                SYSTEM_INFO_COMMAND_LINUX
            }
            "macOS" | "macos" | "Darwin" => SYSTEM_INFO_COMMAND_MACOS,
            "FreeBSD" | "freebsd" | "OpenBSD" | "NetBSD" => SYSTEM_INFO_COMMAND_UNIX,
            _ => SYSTEM_INFO_COMMAND_UNIX,
        };
        commands.push(system_info.to_string());
    }

    if config.system {
        let metrics = match os_type {
            "Linux" | "linux" | "Windows_MinGW" | "Windows_MSYS" | "Windows_Cygwin" => {
                METRICS_COMMAND_LINUX_SYSTEM
            }
            "macOS" | "macos" | "Darwin" => METRICS_COMMAND_MACOS_SYSTEM,
            "FreeBSD" | "freebsd" | "OpenBSD" | "NetBSD" => METRICS_COMMAND_UNSUPPORTED,
            _ => METRICS_COMMAND_UNSUPPORTED,
        };
        commands.push(metrics.to_string());
        if matches!(os_type, "macOS" | "macos" | "Darwin") {
            commands.push(METRICS_COMMAND_MACOS_DISK_IO.to_string());
        }
    }
    if config.gpu
        && matches!(
            os_type,
            "Linux" | "linux" | "Windows_MinGW" | "Windows_MSYS" | "Windows_Cygwin"
        )
    {
        commands.push(METRICS_COMMAND_LINUX_GPU.to_string());
    }
    if config.processes {
        let process_metrics = match os_type {
            "Linux" | "linux" | "Windows_MinGW" | "Windows_MSYS" | "Windows_Cygwin" => {
                Some(METRICS_COMMAND_LINUX_PROCESSES)
            }
            "macOS" | "macos" | "Darwin" => Some(METRICS_COMMAND_MACOS_PROCESSES),
            _ => None,
        };
        if let Some(process_metrics) = process_metrics {
            commands.push(process_metrics.to_string());
        }
    }
    if config.docker {
        commands.push(docker_sample_command(os_type).to_string());
    }
    commands.push("echo '===END==='".to_string());
    // Select /bin/sh explicitly so non-POSIX login shells such as Fish do not
    // parse POSIX assignments, functions, or conditionals directly, while
    // keeping the trailing newline required by persistent sampling channels.
    format!(
        "{}\n",
        crate::shell::posix_shell_command(&commands.join("; "))
    )
}

// Total CPU rate from the raw PerfOS counters. `Win32_Processor.LoadPercentage`
// costs about 1.2s per call; the raw `_Total` instance is ~10x cheaper and the
// measurement window is borrowed from the process pass's own 300ms sleep when
// process sampling is enabled. `PercentProcessorTime` is a 100ns inverse timer,
// so busy% = (1 - Δraw / Δtime) × 100.
const WINDOWS_CPU_RATE_READ_FIRST: &str = "$cpuRaw1=Get-CimInstance Win32_PerfRawData_PerfOS_Processor -Filter \"Name='_Total'\" -Property PercentProcessorTime,Timestamp_Sys100NS;";
const WINDOWS_CPU_RATE_READ_SECOND: &str = "$cpuRaw2=Get-CimInstance Win32_PerfRawData_PerfOS_Processor -Filter \"Name='_Total'\" -Property PercentProcessorTime,Timestamp_Sys100NS;";
const WINDOWS_CPU_RATE_EMIT: &str = concat!(
    "$cpuPct=$null;",
    "if($cpuRaw1 -and $cpuRaw2){",
    "$cpuDt=[double]($cpuRaw2.Timestamp_Sys100NS-$cpuRaw1.Timestamp_Sys100NS);",
    "$cpuDr=[double]($cpuRaw2.PercentProcessorTime-$cpuRaw1.PercentProcessorTime);",
    "if($cpuDt -gt 0){$cpuPct=[Math]::Max(0,[Math]::Min(100,[Math]::Round((1-$cpuDr/$cpuDt)*100,1)))};",
    "};",
    "Write-Output '===CPU_DIRECT===';",
    "if($cpuPct -ne $null){$cpuPct};"
);

fn build_windows_sample_command(
    config: ResourceSamplingConfig,
    include_system_info: bool,
) -> String {
    let mut script = String::from(
        // Metric text (OS name, process names) is localized; the capture and
        // the SSH channel decode UTF-8, so the console writer must emit UTF-8.
        "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8;$OutputEncoding=[System.Text.Encoding]::UTF8;$ErrorActionPreference='SilentlyContinue';[Console]::WriteLine();",
    );
    if config.system {
        script.push_str("$os=Get-CimInstance Win32_OperatingSystem -Property TotalVisibleMemorySize,FreePhysicalMemory,TotalVirtualMemorySize,FreeVirtualMemory");
        if include_system_info {
            script.push_str(",Caption,Version,BuildNumber,OSArchitecture,LastBootUpTime");
        }
        script.push(';');
    } else if config.processes {
        script.push_str(
            "$os=Get-CimInstance Win32_OperatingSystem -Property TotalVisibleMemorySize;",
        );
    }
    if include_system_info && config.system {
        script.push_str(concat!(
            "Write-Output '===SYSTEM_INFO===';",
            "if($os){",
            "Write-Output ('system_name'+[char]9+$os.Caption);",
            "Write-Output ('system_version'+[char]9+($os.Version+' (Build '+$os.BuildNumber+')'));",
            "Write-Output ('architecture'+[char]9+$os.OSArchitecture);",
            "$boot=[DateTimeOffset]$os.LastBootUpTime;",
            "Write-Output ('boot_time_ms'+[char]9+$boot.ToUnixTimeMilliseconds());",
            "$uptime=[UInt64][Math]::Max(0,[Math]::Floor(((Get-Date)-$os.LastBootUpTime).TotalSeconds));",
            "Write-Output ('uptime_seconds'+[char]9+$uptime);",
            "};"
        ));
    }
    if config.system {
        script.push_str(concat!(
            "Write-Output '===MEMINFO===';",
            "if($os){",
            "Write-Output ('MemTotal: '+$os.TotalVisibleMemorySize+' kB');",
            "Write-Output ('MemAvailable: '+$os.FreePhysicalMemory+' kB');",
            "$st=[UInt64]([Math]::Max(0,$os.TotalVirtualMemorySize-$os.TotalVisibleMemorySize));",
            "$sf=[UInt64]([Math]::Max(0,$os.FreeVirtualMemory-$os.FreePhysicalMemory));",
            "Write-Output ('SwapTotal: '+$st+' kB');",
            "Write-Output ('SwapFree: '+$sf+' kB');",
            "};",
            "Write-Output '===NPROC===';",
            "$cores=[int]$env:NUMBER_OF_PROCESSORS;",
            "if($cores){$cores};",
            "Write-Output '===DISKS===';",
            "Get-CimInstance Win32_LogicalDisk -Property DeviceID,Size,FreeSpace -Filter 'DriveType=3'|ForEach-Object{",
            "$total=[UInt64]$_.Size;$free=[UInt64]$_.FreeSpace;$used=$total-$free;",
            "$pct=if($total -gt 0){[Math]::Round(($used*100)/$total,1)}else{0};",
            "Write-Output ($_.DeviceID+[char]9+$used+[char]9+$total+[char]9+$pct)",
            "};",
            "Write-Output '===NETDEV===';",
            // Raw perf counters are cumulative totals like /proc/net/dev, so
            // the existing delta-based rate parser stays unchanged. The raw
            // class also avoids the ~5s cold provider activation that
            // Get-NetAdapterStatistics pays on every new shell.
            "Get-CimInstance Win32_PerfRawData_Tcpip_NetworkInterface -Property Name,BytesReceivedPersec,BytesSentPersec|ForEach-Object{",
            "Write-Output ($_.Name+': '+$_.BytesReceivedPersec+' 0 0 0 0 0 0 0 '+$_.BytesSentPersec)",
            "};"
        ));
    }
    if config.system && !config.processes {
        // No process pass to borrow a measurement window from, so the total
        // CPU rate takes its own two raw reads around a short sleep.
        script.push_str(WINDOWS_CPU_RATE_READ_FIRST);
        script.push_str("Start-Sleep -Milliseconds 300;");
        script.push_str(WINDOWS_CPU_RATE_READ_SECOND);
        script.push_str(WINDOWS_CPU_RATE_EMIT);
    }
    if config.gpu {
        script.push_str(concat!(
            "Write-Output '===GPUS===';",
            "$gpuControllers=@(Get-CimInstance Win32_VideoController -Property Name,AdapterRAM);",
            "$gpuMem=@{};$gpuUtil=@{};",
            // Missing or unsupported counters stay absent, rather than reporting an idle GPU.
            "try{",
            "$samples=(Get-Counter '\\GPU Engine(*)\\Utilization Percentage' -ErrorAction Stop).CounterSamples;",
            "foreach($sample in $samples){",
            "$phys=0;",
            "if($sample.InstanceName -match 'phys_([0-9]+)'){$phys=[int]$matches[1]};",
            "$gpuUtil[$phys]=[double]($gpuUtil[$phys])+[double]$sample.CookedValue",
            "}",
            "}catch{};",
            "try{",
            "$memories=@(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUAdapterMemory -Property Name,DedicatedUsage);",
            "foreach($sample in $memories){",
            "$phys=0;",
            "if($sample.Name -match 'phys_([0-9]+)'){$phys=[int]$matches[1]};",
            "$gpuMem[$phys]=[double]($gpuMem[$phys])+[double]$sample.DedicatedUsage",
            "}",
            "}catch{};",
            "for($i=0;$i -lt $gpuControllers.Count;$i++){",
            "$gpu=$gpuControllers[$i];",
            "$name=($gpu.Name -replace ',', ' ');",
            "$total=if($gpu.AdapterRAM){[Math]::Round(([double]$gpu.AdapterRAM)/1MB)}else{''};",
            "$used=if($gpuMem.ContainsKey($i)){[Math]::Round(([double]$gpuMem[$i])/1MB)}else{''};",
            "$util=if($gpuUtil.ContainsKey($i)){[Math]::Min(100.0,[Math]::Round([double]$gpuUtil[$i],1))}else{''};",
            "Write-Output (''+$i+','+$name+','+$util+','+$used+','+$total)",
            "};"
        ));
    }
    if config.processes {
        script.push_str(concat!(
            "$memTotal=if($os){[double]$os.TotalVisibleMemorySize*1024}else{0};",
            // `Get-Process` exposes total CPU seconds, not a rate. Sample each
            // process twice and report the delta over the measured window as a
            // percentage of one core, matching `ps %cpu` (multi-core sums can
            // exceed 100). `-IncludeUserName` fills the user column but
            // PowerShell 5.1 needs elevation for it; pwsh 7 fills user names
            // for the caller's own processes without elevation, and the local
            // runner prefers pwsh when installed. Without any of the two the
            // call yields nothing and the plain enumeration keeps the list
            // alive, only without owners.
            "$procs=Get-Process -IncludeUserName;if(-not $procs){$procs=Get-Process;};",
            "$cpuStart=Get-Date;$cpuFirst=@{};",
            "$procs|ForEach-Object{if($null -ne $_.CPU){$cpuFirst[[string]$_.Id]=$_.CPU}};",
        ));
        if config.system {
            // The process pass already sleeps for its CPU window; the total
            // CPU rate reuses that window instead of paying its own query.
            script.push_str(WINDOWS_CPU_RATE_READ_FIRST);
        }
        script.push_str(concat!(
            "Start-Sleep -Milliseconds 300;",
            "$cpuSpan=[Math]::Max(1,((Get-Date)-$cpuStart).TotalMilliseconds);",
        ));
        if config.system {
            script.push_str(WINDOWS_CPU_RATE_READ_SECOND);
            script.push_str(WINDOWS_CPU_RATE_EMIT);
        }
        // The CPU_DIRECT section is emitted before this marker: a metrics
        // section ends at the next `===MARKER===` line, so a nested marker
        // inside TOPPROCS would cut the process rows off.
        script.push_str(concat!(
            "Write-Output '===TOPPROCS===';",
            "$procs=Get-Process -IncludeUserName;if(-not $procs){$procs=Get-Process;};",
            "$procs|Sort-Object WorkingSet64 -Descending|Select-Object -First 200|ForEach-Object{",
            "$user=if($_.UserName){[string]$_.UserName}else{''};",
            "$pct=if($memTotal -gt 0){[Math]::Round(($_.WorkingSet64*100)/$memTotal,1)}else{0};",
            "$cpuPrev=$cpuFirst[[string]$_.Id];",
            "$cpuDelta=if($null -ne $cpuPrev -and $null -ne $_.CPU){($_.CPU-$cpuPrev)*1000}else{0};",
            "$cpu=if($cpuDelta -gt 0){[Math]::Round($cpuDelta/$cpuSpan*100,1)}else{0};",
            "$rss=[UInt64]$_.WorkingSet64;$vsz=[UInt64]$_.VirtualMemorySize64;",
            "$elapsed=if($_.StartTime){((Get-Date)-$_.StartTime).ToString()}else{''};",
            // A numeric first operand keeps the whole `+` chain numeric in
            // PowerShell, so the row must start as a string. `Get-Process`
            // only lists live processes and Windows has no cheap per-process
            // state, so every row reports running; Task Manager shows no
            // state either.
            "Write-Output (''+$_.Id+[char]9+''+[char]9+$user+[char]9+'R'+[char]9+$cpu+[char]9+$pct+[char]9+[Math]::Round($rss/1024)+[char]9+[Math]::Round($vsz/1024)+[char]9+$elapsed+[char]9+$_.ProcessName+[char]9+$_.Path)",
            "};"
        ));
    }
    if config.docker {
        script.push_str(&docker_sample_command("Windows"));
    }
    script.push_str("Write-Output '===END===';");
    // Keep quotes and variables intact through either cmd.exe or PowerShell. Encoding UTF-8
    // instead of UTF-16 leaves the full probe below cmd.exe's 8191-character command limit.
    use base64::Engine as _;
    let encoded = base64::engine::general_purpose::STANDARD.encode(script.as_bytes());
    // One interpreter, one process start. The remote shell always has
    // powershell; the local capture runner swaps in `pwsh` when installed so
    // `-IncludeUserName` fills the user column without elevation (exec.rs).
    // Encoding UTF-8 instead of UTF-16 leaves the full probe below cmd.exe's
    // 8191-character command limit.
    format!(
        "powershell -NoProfile -ExecutionPolicy Bypass -Command \"& ([scriptblock]::Create([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{encoded}'))))\"\r\n"
    )
}

pub fn shell_init_command(os_type: &str) -> &'static str {
    match os_type {
        "Windows" | "windows" => "set PROMPT=\r\n",
        _ => "export PS1=''; export PS2=''; stty -echo 2>/dev/null; export LANG=C\n",
    }
}

#[cfg(not(target_family = "wasm"))]
fn running_snapshot() -> SampleHistory {
    SampleHistory {
        metrics: None,
        history: std::collections::VecDeque::with_capacity(RESOURCE_HISTORY_CAPACITY),
        state: ProfilerState::Running,
        failure: None,
    }
}

#[cfg(not(target_family = "wasm"))]
fn spawn_profiler_thread<F>(future: F)
where
    F: Future<Output = ()> + Send + 'static,
{
    let _ = std::thread::Builder::new()
        .name("oxideterm-connection-profiler".to_string())
        .spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            runtime.block_on(future);
        });
}

#[cfg(not(target_family = "wasm"))]
async fn sample_loop(
    registry: ProfilerRegistry,
    connection_id: String,
    sampler: Arc<dyn ResourceSampler>,
    os_type: String,
    config: ResourceSamplingConfig,
    update_tx: Option<mpsc::Sender<()>>,
    mut stop_rx: oneshot::Receiver<()>,
    worker: Option<SamplingWorker>,
) {
    let Some(worker) = worker else {
        // The inventory task is owned by the caller until this loop returns.
        let _ = stop_rx.await;
        return;
    };

    let page_interval = clamp_monitor_interval(config.sample_interval_secs);
    let processes_interval = clamp_monitor_interval(config.processes_interval_secs);
    let mut cached_system_info: Option<CachedSystemInfo> = None;
    let mut previous_sample: Option<PreviousResourceSample> = None;
    let mut last_system_started: Option<Instant> = None;
    let mut last_page_started: Option<Instant> = None;
    let mut last_processes_started: Option<Instant> = None;
    let mut shell: Option<Box<dyn ResourceSampleShell>> = None;
    let effective = |interval: Duration| {
        interval
            * if registry.background_throttled() {
                3
            } else {
                1
            }
    };

    loop {
        let remaining = |enabled: bool, last: Option<Instant>, interval| {
            if !enabled {
                Duration::MAX
            } else {
                last.map_or(Duration::ZERO, |started| {
                    effective(interval).saturating_sub(started.elapsed())
                })
            }
        };
        let system_interval = worker.system_interval(page_interval);
        let page = remaining(config.has_system_probe(), last_page_started, page_interval);
        let system = if config.system && system_interval < page_interval {
            page.min(remaining(true, last_system_started, system_interval))
        } else {
            page
        };
        let processes = remaining(config.processes, last_processes_started, processes_interval);
        let wait = worker.wait(system.min(processes));
        if !wait.is_zero() {
            tokio::select! {
                biased;
                _ = &mut stop_rx => break,
                _ = worker.wake.notified() => {},
                _ = registry.cadence_wake.notified() => {},
                _ = tokio::time::sleep(wait), if wait != Duration::MAX => {},
            }
            continue;
        }
        let period = if config.has_system_probe() {
            system_interval
        } else {
            processes_interval
        };
        let Some(manual) = worker.begin(period) else {
            break;
        };
        // A frozen retry deadline may precede a newly selected, longer interval.
        let force = manual || !system.min(processes).is_zero();
        let run_system = config.has_system_probe() && (force || system.is_zero());
        // A frozen terminal retry can outlive the faster demand. Only an explicit
        // refresh may advance the deadline for page-only GPU and Docker probes.
        let page_due = run_system && (manual || page.is_zero());
        let run_processes = config.processes && (force || processes.is_zero());
        let started = Instant::now();
        if run_system {
            last_system_started = Some(started);
        }
        if page_due {
            last_page_started = Some(started);
        }
        if run_processes {
            last_processes_started = Some(started);
        }
        let tick = ResourceSamplingConfig {
            system: run_system && config.system,
            gpu: page_due && config.gpu && worker.eligible(SamplingTarget::MonitorGpu),
            docker: page_due && config.docker && worker.eligible(SamplingTarget::MonitorDocker),
            processes: run_processes,
            ..config
        };
        let command =
            build_sample_command_with_system_info(&os_type, tick, cached_system_info.is_none());
        let read = async {
            if shell.is_none() {
                shell = Some(
                    open_resource_sample_shell(sampler.as_ref(), &os_type)
                        .await
                        .map_err(|error| {
                            ProfilerFailure::login_failure(&error)
                                .map(|_| ResourceSampleError::Failed(error))
                        })?,
                );
            }
            shell
                .as_mut()
                .unwrap()
                .sample_until(
                    &command,
                    RESOURCE_END_MARKER,
                    RESOURCE_SAMPLE_TIMEOUT,
                    RESOURCE_MAX_OUTPUT_SIZE,
                )
                .await
                .map_err(Some)
        };
        let sampled = tokio::select! {
            biased;
            _ = &mut stop_rx => break,
            result = read => result,
        };
        let interval = effective(period);
        let timestamp_ms = now_ms();
        let mut close = false;
        let (metrics, outcome, failure) = match sampled {
            Ok(output) => {
                let sections = crate::metrics::SampleSections::new(&output);
                let (mut metrics, has_core, baseline) = crate::metrics::parse_resource_sample(
                    &sections,
                    previous_sample.as_ref(),
                    timestamp_ms,
                );
                if tick.docker {
                    use crate::ResourceDockerStatus::*;
                    if matches!(metrics.docker.status, Unknown) {
                        metrics.docker.status = Incomplete;
                    }
                    let outcome = match &metrics.docker.status {
                        Available => Outcome::Success,
                        Unavailable => Outcome::Unavailable,
                        DaemonUnavailable { message } | Error { message } => {
                            Outcome::error(message)
                        }
                        _ => Outcome::Temporary,
                    };
                    worker.child_result(
                        SamplingTarget::MonitorDocker,
                        outcome,
                        effective(page_interval),
                    );
                }
                if tick.gpu && command.contains("===GPUS===") {
                    let outcome = if !metrics.gpus.is_empty() {
                        Outcome::Success
                    } else {
                        match sections.get("GPUS") {
                            Some("") => Outcome::Unavailable,
                            Some(message) => Outcome::error(message),
                            None => Outcome::Temporary,
                        }
                    };
                    worker.child_result(
                        SamplingTarget::MonitorGpu,
                        outcome,
                        effective(page_interval),
                    );
                }
                // A valid core sample may still lack metadata. Retry it on the
                // next regular system tick until there is a value to reuse.
                if tick.system
                    && cached_system_info.is_none()
                    && let Some(system_info) = &metrics.system_info
                {
                    cached_system_info = Some(CachedSystemInfo {
                        value: system_info.clone(),
                        sampled_at_ms: timestamp_ms,
                    });
                } else if metrics.system_info.is_none() {
                    metrics.system_info = cached_system_info
                        .as_ref()
                        .map(|cached| cached.snapshot_at(timestamp_ms));
                }
                let outcome = if metrics.source == MetricsSource::Unsupported {
                    Outcome::Unavailable
                } else if tick.system {
                    if has_core {
                        previous_sample = baseline;
                        Outcome::Success
                    } else {
                        Outcome::Temporary
                    }
                } else if tick.processes {
                    if !metrics.top_processes.is_empty() || sections.get("TOPPROCS") == Some("") {
                        metrics.source = MetricsSource::Partial;
                        Outcome::Success
                    } else if !command.contains("===TOPPROCS===") {
                        Outcome::Unavailable
                    } else {
                        Outcome::Temporary
                    }
                } else if matches!(metrics.source, MetricsSource::Full | MetricsSource::Partial) {
                    Outcome::Success
                } else {
                    Outcome::Temporary
                };
                (
                    metrics,
                    outcome,
                    (outcome != Outcome::Success).then_some(ProfilerFailure::NoMetrics),
                )
            }
            Err(None) => (
                ResourceMetrics::empty(timestamp_ms, MetricsSource::RttOnly),
                Outcome::Unavailable,
                Some(ProfilerFailure::OpenSession),
            ),
            Err(Some(error)) => {
                close = !error.channel_reusable();
                let mut failed = empty_metrics_with_cached_system_info(
                    timestamp_ms,
                    MetricsSource::Failed,
                    cached_system_info.as_ref(),
                );
                if tick.docker {
                    failed.docker.status = match error {
                        ResourceSampleError::OutputLimit { .. } => {
                            crate::ResourceDockerStatus::OutputLimit
                        }
                        ResourceSampleError::Failed(_) => crate::ResourceDockerStatus::Incomplete,
                    };
                }
                let failure = match &error {
                    ResourceSampleError::Failed(message) => ProfilerFailure::login_failure(message),
                    _ => None,
                };
                let outcome = match error {
                    _ if failure.is_some() => Outcome::Unavailable,
                    ResourceSampleError::Failed(message) => Outcome::error(&message),
                    _ => Outcome::Temporary,
                };
                (
                    failed,
                    outcome,
                    Some(failure.unwrap_or(ProfilerFailure::ReadSample)),
                )
            }
        };
        // A timer that would have fired while reading must not queue an
        // immediate follow-up. Failure deadlines retain their original anchor.
        if outcome == Outcome::Success {
            if run_system && started.elapsed() >= effective(system_interval) {
                last_system_started = Some(Instant::now());
            }
            if page_due && started.elapsed() >= effective(page_interval) {
                last_page_started = last_system_started;
            }
            if run_processes && started.elapsed() >= effective(processes_interval) {
                last_processes_started = Some(Instant::now());
            }
        }
        let Some(stopped) = worker.finish(outcome, interval) else {
            break;
        };
        record_and_emit(
            &registry,
            &update_tx,
            connection_id.clone(),
            metrics,
            tick,
            Some((&worker.wake, failure, stopped)),
        );
        if (stopped || close)
            && let Some(mut opened) = shell.take()
        {
            let _ = tokio::time::timeout(RESOURCE_SAMPLE_TIMEOUT, opened.close()).await;
        }
    }
    if let Some(mut opened) = shell {
        let _ = tokio::time::timeout(RESOURCE_SAMPLE_TIMEOUT, opened.close()).await;
    }
}

#[cfg(not(target_family = "wasm"))]
fn empty_metrics_with_cached_system_info(
    timestamp_ms: u64,
    source: MetricsSource,
    cached_system_info: Option<&CachedSystemInfo>,
) -> ResourceMetrics {
    let mut metrics = ResourceMetrics::empty(timestamp_ms, source);
    // Preserve stable identity metadata when one live sample fails or becomes unsupported.
    metrics.system_info = cached_system_info.map(|cached| cached.snapshot_at(timestamp_ms));
    metrics
}

#[cfg(not(target_family = "wasm"))]
async fn open_resource_sample_shell(
    sampler: &dyn ResourceSampler,
    os_type: &str,
) -> Result<Box<dyn ResourceSampleShell>, String> {
    sampler
        .open_shell(shell_init_command(os_type), RESOURCE_CHANNEL_OPEN_TIMEOUT)
        .await
}

#[cfg(not(target_family = "wasm"))]
fn record_and_emit(
    registry: &ProfilerRegistry,
    update_tx: &Option<mpsc::Sender<()>>,
    connection_id: String,
    metrics: ResourceMetrics,
    tick: ResourceSamplingConfig,
    result: Option<(&Arc<Notify>, Option<ProfilerFailure>, bool)>,
) {
    let update = ProfilerUpdate {
        connection_id,
        metrics,
    };
    if registry.record_tick_for(update, tick, result)
        && let Some(update_tx) = update_tx
    {
        // The registry owns the latest sample and bounded history. A full notification
        // channel already guarantees a refresh, so slow consumers retain no payloads.
        let _ = update_tx.try_send(());
    }
}

#[cfg(not(target_family = "wasm"))]
fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use crate::MetricsSource;
    use crate::parse_resource_metrics;

    #[cfg(target_os = "macos")]
    #[test]
    fn native_disk_probe_reads_cumulative_byte_counters() {
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", METRICS_COMMAND_MACOS_DISK_IO])
            .output()
            .unwrap();
        assert!(output.status.success());
        let output = String::from_utf8(output.stdout).unwrap();
        let metrics = parse_resource_metrics(&output, None, 1);
        let baseline = crate::previous_sample_from_metrics(&metrics, &output).unwrap();
        assert!(baseline.disk_io.iter().any(|disk| disk.read_bytes > 0));
        assert!(
            baseline
                .disk_io
                .iter()
                .all(|disk| disk.id.starts_with("0x"))
        );
        // Reusing the same counters at a later timestamp represents an idle disk.
        let idle = parse_resource_metrics(&output, Some(&baseline), 1001);
        assert_eq!(
            (idle.disk_read_bytes_per_sec, idle.disk_write_bytes_per_sec),
            (Some(0), Some(0))
        );
    }

    #[test]
    fn independent_ticks_merge_live_metrics_without_repeating_system_history() {
        let registry = ProfilerRegistry::new();
        registry.start("conn");
        let mut first = ResourceMetrics::empty(100, MetricsSource::Full);
        first.cpu_percent = Some(37.0);
        first.memory_used = Some(4096);
        first.net_rx_bytes_per_sec = Some(128);
        first.top_processes = crate::parse_top_processes("===TOPPROCS===\n11\t1.0\told\n");
        let record = |metrics, tick| {
            registry.record_tick(
                ProfilerUpdate {
                    connection_id: "conn".into(),
                    metrics,
                },
                tick,
            );
        };
        record(first.clone(), ResourceSamplingConfig::default());
        let old_rows = registry.process_snapshot("conn").unwrap();
        record(
            parse_resource_metrics("===TOPPROCS===\n22\t3.0\tworker\n", None, 200),
            ResourceSamplingConfig {
                system: false,
                gpu: false,
                docker: false,
                ..Default::default()
            },
        );
        let live = registry.latest("conn").unwrap();
        assert_eq!(live.timestamp_ms, 200);
        assert_eq!(live.top_processes[0].pid, "22");
        let new_rows = registry.process_snapshot("conn").unwrap();
        assert_eq!(old_rows[0].pid, "11");
        assert_eq!(new_rows[0].pid, "22");
        assert_eq!(live.cpu_percent, Some(37.0));
        assert_eq!(live.memory_used, Some(4096));
        assert_eq!(live.net_rx_bytes_per_sec, Some(128));
        assert_eq!(registry.history("conn"), vec![first.clone()]);

        let mut next = ResourceMetrics::empty(300, MetricsSource::Partial);
        next.cpu_percent = Some(64.0);
        record(
            next.clone(),
            ResourceSamplingConfig {
                processes: false,
                ..Default::default()
            },
        );
        next.top_processes = live.top_processes;
        assert!(Arc::ptr_eq(
            &new_rows,
            &registry.process_snapshot("conn").unwrap()
        ));
        assert_eq!(registry.latest("conn"), Some(next.clone()));
        assert_eq!(registry.history("conn"), vec![first, next]);
    }

    #[test]
    fn profiler_registry_records_registered_samples_and_resets_degraded_history() {
        let registry = ProfilerRegistry::new();

        assert!(!registry.record_metrics(ProfilerUpdate {
            connection_id: "missing".into(),
            metrics: ResourceMetrics::empty(1, MetricsSource::Full),
        }));
        assert!(registry.start("conn-1"));
        assert!(!registry.start("conn-1"));
        assert_eq!(registry.state("conn-1"), Some(ProfilerState::Running));
        for timestamp_ms in 0..2 {
            assert!(registry.record_metrics(ProfilerUpdate {
                connection_id: "conn-1".into(),
                metrics: ResourceMetrics::empty(timestamp_ms, MetricsSource::Full),
            }));
        }
        assert!(registry.record_metrics(ProfilerUpdate {
            connection_id: "conn-1".into(),
            metrics: ResourceMetrics::empty(2, MetricsSource::Partial),
        }));
        assert_eq!(
            registry.latest("conn-1"),
            Some(ResourceMetrics::empty(2, MetricsSource::Partial))
        );
        assert_eq!(
            registry.current("conn-1"),
            Some((
                Some(ResourceMetrics::empty(2, MetricsSource::Partial)),
                ProfilerState::Running,
            ))
        );
        assert_eq!(registry.history("conn-1").len(), 3);
        registry.mark_degraded("conn-1");

        assert!(registry.start("conn-1"));
        assert_eq!(registry.state("conn-1"), Some(ProfilerState::Running));
        assert!(registry.latest("conn-1").is_none());
        assert!(registry.history("conn-1").is_empty());
    }

    #[test]
    fn slow_ui_does_not_accumulate_samples_and_stop_releases_history() {
        let registry = ProfilerRegistry::new();
        registry.start("conn-1");
        let (tx, mut rx) = mpsc::channel(1);
        let tx = Some(tx);
        for timestamp in 0..5_000 {
            let mut metrics = ResourceMetrics::empty(timestamp, MetricsSource::Full);
            metrics.cpu_percent = Some((timestamp % 100) as f64);
            metrics.system_info = Some(ResourceSystemInfo {
                system_version: Some("v".repeat(2_048)),
                ..Default::default()
            });
            record_and_emit(
                &registry,
                &tx,
                "conn-1".into(),
                metrics,
                ResourceSamplingConfig::default(),
                None,
            );
        }
        assert_eq!(
            rx.len(),
            1,
            "a stalled UI needs only one refresh notification"
        );
        let expected_times: Vec<_> = (4_940..5_000).collect();
        assert_eq!(
            registry
                .history("conn-1")
                .iter()
                .map(|sample| sample.timestamp_ms)
                .collect::<Vec<_>>(),
            expected_times
        );
        assert_eq!(
            registry
                .trend_history("conn-1")
                .iter()
                .map(|sample| sample.timestamp_ms)
                .collect::<Vec<_>>(),
            expected_times
        );
        assert_eq!(registry.latest("conn-1").unwrap().cpu_percent, Some(99.0));
        rx.try_recv().unwrap();
        assert!(matches!(
            rx.try_recv(),
            Err(mpsc::error::TryRecvError::Empty)
        ));
        registry.stop("conn-1");
        assert_eq!(registry.current("conn-1"), None);
        assert_eq!(registry.trend_history("conn-1"), Vec::new());
        assert!(registry.connection_ids().is_empty());
    }

    #[test]
    fn sampling_command_includes_only_enabled_recurring_probes() {
        let processes_only = build_sample_command_for(
            "Linux",
            ResourceSamplingConfig {
                system: false,
                gpu: false,
                processes: true,
                docker: false,
                containers: false,
                ..ResourceSamplingConfig::default()
            },
        );

        assert!(processes_only.contains("===TOPPROCS==="));
        assert!(!processes_only.contains("===STAT==="));
        assert!(!processes_only.contains("===GPUS==="));
        assert!(!processes_only.contains("===DOCKER==="));
        assert!(!processes_only.contains("===PORTS==="));

        let docker_only = build_sample_command_for(
            "Windows",
            ResourceSamplingConfig {
                system: false,
                gpu: false,
                processes: false,
                docker: true,
                containers: false,
                ..ResourceSamplingConfig::default()
            },
        );
        use base64::Engine as _;
        let encoded = docker_only
            .split_once("FromBase64String('")
            .unwrap()
            .1
            .split_once('\'')
            .unwrap()
            .0;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .unwrap();
        let script = String::from_utf8(bytes).unwrap();
        assert!(script.contains("===DOCKER==="));
        assert!(script.contains("{{json `Image`}}:{{json .Config.Image}}"));
        assert!(!script.contains("Win32_OperatingSystem"));
        assert!(!script.contains("===TOPPROCS==="));
        assert!(!script.contains("===PORTS==="));
        assert!(
            build_sample_command("Windows").len() <= 8191,
            "cmd.exe must accept the full probe"
        );
        let full = build_sample_command("Windows");
        let encoded = full
            .split_once("FromBase64String('")
            .unwrap()
            .1
            .split_once('\'')
            .unwrap()
            .0;
        let full_script = String::from_utf8(
            base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .unwrap(),
        )
        .unwrap();
        // A metrics section ends at the next `===MARKER===` line, so the
        // CPU_DIRECT section must be emitted before TOPPROCS; a marker nested
        // between the TOPPROCS marker and its rows empties the process table.
        let cpu_direct = full_script.find("===CPU_DIRECT===").unwrap();
        let topprocs = full_script.find("===TOPPROCS===").unwrap();
        assert!(
            cpu_direct < topprocs,
            "CPU_DIRECT must precede TOPPROCS in the generated script"
        );
    }

    #[test]
    #[cfg_attr(
        not(windows),
        ignore = "Requires pwsh; run explicitly on non-Windows hosts"
    )]
    fn windows_gpu_probe_distinguishes_measured_and_unavailable_utilization() {
        use base64::Engine as _;
        let command = build_sample_command_for(
            "Windows",
            ResourceSamplingConfig {
                system: false,
                gpu: true,
                processes: false,
                docker: false,
                containers: false,
                ..ResourceSamplingConfig::default()
            },
        );
        let encoded = command
            .split_once("FromBase64String('")
            .unwrap()
            .1
            .split_once('\'')
            .unwrap()
            .0;
        let script = String::from_utf8(
            base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .unwrap(),
        )
        .unwrap();
        for (counter, expected) in [
            (
                "[pscustomobject]@{CounterSamples=@([pscustomobject]@{InstanceName='pid_42_phys_0_eng_0';CookedValue=42.5})}",
                Some(42.5),
            ),
            ("throw 'Counter unavailable'", None),
        ] {
            let fixture = format!(
                r#"
function Get-CimInstance {{
    param($ClassName, $Property)
    if ($ClassName -eq 'Win32_VideoController') {{
        [pscustomobject]@{{Name='Fixture GPU';AdapterRAM=1073741824}}
    }} else {{
        [pscustomobject]@{{Name='phys_0';DedicatedUsage=268435456}}
    }}
}}
function Get-Counter {{ {counter} }}
{script}
"#
            );
            let output =
                std::process::Command::new(if cfg!(windows) { "powershell" } else { "pwsh" })
                    .args(["-NoProfile", "-NonInteractive", "-Command", &fixture])
                    .output()
                    .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            let gpus = crate::metrics::parse_gpus(&String::from_utf8(output.stdout).unwrap());
            assert_eq!(gpus.len(), 1);
            assert_eq!(gpus[0].name, "Fixture GPU");
            assert_eq!(gpus[0].utilization_percent, expected);
            assert_eq!(gpus[0].memory_used, Some(268435456));
        }
    }

    #[cfg(unix)]
    #[test]
    fn linux_field_filters_preserve_consumed_counters() {
        use std::io::Write;
        use std::process::{Command, Stdio};

        for (section, args, input, expected) in [
            (
                "STAT",
                vec![],
                "cpu 10 20 30 40 50 60 70 80 900 1000\ncpu0 1 2 3 4 5 6 7 8 90 100\nintr 123\n",
                "cpu 10 20 30 40 50 60 70 80\ncpu0 1 2 3 4 5 6 7 8\n",
            ),
            (
                "LOADAVG",
                vec![],
                "0.25 0.50 0.75 2/500 12345\n",
                "0.25 0.50 0.75\n",
            ),
            (
                "NETDEV",
                vec!["-F:"],
                concat!(
                    "Inter-| Receive | Transmit\n",
                    " eth0: 100 1 2 3 4 5 6 7 200 8 9 10 11 12 13 14\n",
                    " lo: 300 0 0 0 0 0 0 0 400\n",
                    " veth123: 300 0 0 0 0 0 0 0 400\n",
                    " docker0: 300 0 0 0 0 0 0 0 400\n",
                    " br-123: 300 0 0 0 0 0 0 0 400\n",
                    " virbr0: 300 0 0 0 0 0 0 0 400\n",
                    " cni0: 300 0 0 0 0 0 0 0 400\n",
                    " flannel.1: 300 0 0 0 0 0 0 0 400\n",
                    " wlan0: 9007199254740993 0 0 0 0 0 0 0 8007199254740993\n",
                ),
                "eth0: 100 0 0 0 0 0 0 0 200\nwlan0: 9007199254740993 0 0 0 0 0 0 0 8007199254740993\n",
            ),
            (
                "DISKS",
                vec![],
                concat!(
                    "Filesystem 1024-blocks Used Available Capacity Mounted on\n",
                    "/dev/vda1 41943040 10485760 31457280 25% /\n",
                    "/dev/vdb1 8589934592 4294967296 4294967296 50% /data\n",
                    "tmpfs 2097152 0 2097152 0% /run\n",
                ),
                "/\t10737418240\t42949672960\t25\n/data\t4398046511104\t8796093022208\t50\n",
            ),
        ] {
            let marker = format!("echo '==={section}==='; ");
            let command = METRICS_COMMAND_LINUX_SYSTEM.split_once(&marker).unwrap().1;
            let program = command
                .split_once('\'')
                .unwrap()
                .1
                .split_once('\'')
                .unwrap()
                .0;
            let mut child = Command::new("awk")
                .args(args)
                .arg(program)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success());
            assert_eq!(
                String::from_utf8(output.stdout).unwrap(),
                expected,
                "{section}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn unix_sampling_commands_have_valid_posix_shell_syntax() {
        for os_type in ["Linux", "Darwin", "FreeBSD"] {
            let command = build_sample_command(os_type);
            assert!(command.starts_with("/bin/sh -c "), "{os_type}");
            assert!(command.ends_with('\n'), "{os_type}");
            let inner = crate::shell::decoded_posix_script(command.trim_end_matches('\n'));
            for script in [command.as_str(), inner.as_str()] {
                let status = std::process::Command::new("sh")
                    .args(["-n", "-c", script])
                    .status()
                    .expect("run POSIX shell syntax check");
                assert!(status.success(), "{os_type} sample command should parse");
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn first_sample_sections_survive_an_unterminated_shell_prompt() {
        for system in [false, true] {
            let command = build_sample_command_for(
                "Linux",
                ResourceSamplingConfig {
                    system,
                    processes: !system,
                    gpu: false,
                    docker: false,
                    containers: false,
                    ..Default::default()
                },
            );
            let script = crate::shell::decoded_posix_script(command.trim_end());
            let fixture = format!(
                "ps() {{ echo '42 1 user R 3.0 1.0 512 1024 00:01 worker /bin/worker'; }}; \
                 uname() {{ echo fixture-arch; }}; printf 'host$ '; {script}"
            );
            let output = std::process::Command::new("/bin/sh")
                .args(["-c", &fixture])
                .output()
                .unwrap();
            assert!(output.status.success());
            let metrics =
                parse_resource_metrics(&String::from_utf8(output.stdout).unwrap(), None, 1);
            if system {
                assert_eq!(
                    metrics.system_info.unwrap().architecture.as_deref(),
                    Some("fixture-arch")
                );
            } else {
                let process = &metrics.top_processes[0];
                assert_eq!(
                    (process.pid.as_str(), process.command.as_str()),
                    ("42", "worker")
                );
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn sampling_command_runs_repeatedly_under_persistent_fish_shell() {
        use std::io::Write as _;
        use std::os::unix::fs::PermissionsExt;

        let stub_dir =
            std::env::temp_dir().join(format!("oxide-profiler-fish-stub-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&stub_dir);
        std::fs::create_dir_all(&stub_dir).unwrap();
        let docker_stub = stub_dir.join("docker");
        std::fs::write(
            &docker_stub,
            r#"#!/bin/sh
if [ "$1" = ps ] && [ "$2" = -a ]; then
  printf '%s\n' '{"ID":"abc123def456","Names":"web","Image":"nginx:alpine","Status":"Up 2 hours","Ports":"80/tcp"}'
elif [ "$1" = ps ] && [ "$2" = -aq ]; then
  printf '%s\n' 'abc123def456'
elif [ "$1" = inspect ]; then
  printf '%s\n' '{"Id":"abc123def456","Name":"/web","Config":{"Image":"nginx:alpine"},"State":{"Status":"running"}}'
fi
"#,
        )
        .unwrap();
        std::fs::set_permissions(&docker_stub, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!(
            "{}:{}",
            stub_dir.display(),
            std::env::var_os("PATH")
                .unwrap_or_default()
                .to_string_lossy()
        );
        let first = build_sample_command_for("Linux", ResourceSamplingConfig::default());
        let second = build_sample_command_with_system_info(
            "Linux",
            ResourceSamplingConfig::default(),
            false,
        );
        let session_input = format!(
            "{}exit\n",
            format!("{}{first}{second}", shell_init_command("Linux"))
        );

        for shell in ["/bin/sh", "fish"] {
            let mut process = std::process::Command::new(shell);
            if shell == "fish" {
                process.arg("--no-config");
            }
            let mut child = match process
                .env("PATH", &path)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
            {
                Err(error) if shell == "fish" && error.kind() == std::io::ErrorKind::NotFound => {
                    continue;
                }
                result => result.unwrap(),
            };
            child
                .stdin
                .take()
                .unwrap()
                .write_all(session_input.as_bytes())
                .unwrap();
            let output = child.wait_with_output().unwrap();
            assert!(
                output.status.success(),
                "{shell}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let stdout = String::from_utf8(output.stdout).unwrap();
            let samples: Vec<&str> = stdout
                .split("===END===")
                .filter(|chunk| chunk.contains("===DOCKER==="))
                .collect();
            assert_eq!(samples.len(), 2, "{shell}: {stdout}");
            for (sample_index, chunk) in samples.into_iter().enumerate() {
                let docker = crate::parse_docker_snapshot(chunk);
                assert_eq!(
                    docker.status,
                    crate::ResourceDockerStatus::Available,
                    "{shell} sample {sample_index}: {chunk}"
                );
                assert_eq!(docker.containers.len(), 1, "{shell} sample {sample_index}");
                assert_eq!(docker.containers[0].name, "web", "{shell}");
                assert_eq!(docker.containers[0].state, "running", "{shell}");
            }
        }
        let _ = std::fs::remove_dir_all(&stub_dir);
    }

    #[test]
    fn cached_system_information_advances_uptime_and_survives_empty_samples() {
        let cached = CachedSystemInfo {
            value: ResourceSystemInfo {
                system_name: Some("Ubuntu".to_string()),
                system_version: Some("24.04.3 LTS".to_string()),
                architecture: Some("x86_64".to_string()),
                boot_time_ms: Some(1_000),
                uptime_seconds: Some(60),
            },
            sampled_at_ms: 10_000,
        };

        let metrics =
            empty_metrics_with_cached_system_info(15_500, MetricsSource::Failed, Some(&cached));
        let system_info = metrics.system_info.expect("cached system info");

        assert_eq!(system_info.system_name.as_deref(), Some("Ubuntu"));
        assert_eq!(system_info.uptime_seconds, Some(65));
        assert_eq!(metrics.source, MetricsSource::Failed);
    }

    #[tokio::test]
    async fn sampler_open_failure_degrades_and_emits_rtt_only() {
        let registry = ProfilerRegistry::new();
        let (tx, mut rx) = mpsc::channel(1);

        assert!(
            registry.start_with_sampler("conn-1", Arc::new(FailingSampler), "Linux", Some(tx),)
        );

        tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .expect("degraded update should be emitted")
            .expect("update channel should stay open");

        assert_eq!(registry.state("conn-1"), Some(ProfilerState::Degraded));
        assert_eq!(
            registry.failure("conn-1"),
            Some(ProfilerFailure::OpenSession)
        );
        assert_eq!(
            registry.latest("conn-1").map(|metrics| metrics.source),
            Some(MetricsSource::RttOnly)
        );
        registry.start("conn-1");
        assert_eq!(registry.failure("conn-1"), None);
    }

    #[test]
    fn start_with_sampler_without_current_tokio_runtime_does_not_panic() {
        let registry = ProfilerRegistry::new();

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            registry.start_with_sampler("conn-1", Arc::new(FailingSampler), "Linux", None)
        }));

        assert!(matches!(result, Ok(true)));
        assert!(matches!(
            registry.state("conn-1"),
            Some(ProfilerState::Running | ProfilerState::Degraded)
        ));
        registry.stop("conn-1");
    }

    struct FailingSampler;

    #[tokio::test(start_paused = true)]
    async fn missing_system_info_is_requested_until_cached_without_losing_live_samples() {
        let registry = ProfilerRegistry::new();
        let (requests, mut samples) = mpsc::unbounded_channel();
        let (tx, mut updates) = mpsc::channel(1);
        registry.start_test_profiler(
            "metadata",
            Arc::new(ControlledSampler {
                requests,
                opens: Default::default(),
            }),
            Some(tx),
        );

        let info = "===SYSTEM_INFO===\nsystem_name\tUbuntu\n";
        let mut expected_tick = Instant::now();
        for (cpu, requested, section, expected) in [
            (10, true, "", None),
            (20, true, info, Some("Ubuntu")),
            (30, false, "", Some("Ubuntu")),
        ] {
            let (command, reply) =
                tokio::time::timeout_at(expected_tick + Duration::from_secs(1), samples.recv())
                    .await
                    .unwrap()
                    .unwrap();
            assert_eq!(Instant::now(), expected_tick);
            expected_tick += RESOURCE_SAMPLE_INTERVAL;
            assert_eq!(
                command.contains("===SYSTEM_INFO==="),
                requested,
                "cpu={cpu}"
            );
            reply
                .send(Ok(format!("{section}===CPU_DIRECT===\n{cpu}\n===END===\n")))
                .unwrap();
            updates.recv().await.unwrap();
            let metrics = registry.latest("metadata").unwrap();
            assert_eq!(metrics.cpu_percent, Some(cpu as f64));
            assert_eq!(
                metrics
                    .system_info
                    .and_then(|info| info.system_name)
                    .as_deref(),
                expected
            );
        }
        registry.stop("metadata");
    }

    #[tokio::test(start_paused = true)]
    async fn refresh_reuses_shell_and_preserves_samples_until_replacement_arrives() {
        let registry = ProfilerRegistry::new();
        let (requests, mut samples) = mpsc::unbounded_channel();
        let (updates, mut updated) = mpsc::channel(1);
        let opens = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        registry.start_test_profiler(
            "conn-1",
            Arc::new(ControlledSampler {
                requests,
                opens: opens.clone(),
            }),
            Some(updates),
        );

        for (index, cpu) in [12.5, 37.5, 62.5].into_iter().enumerate() {
            let (_, response) = tokio::time::timeout(Duration::from_secs(1), samples.recv())
                .await
                .expect("initial and requested samples must not wait for the periodic tick")
                .expect("sampler must stay alive");
            if index == 1 {
                assert_eq!(registry.latest("conn-1").unwrap().cpu_percent, Some(12.5));
                assert_eq!(
                    registry
                        .history("conn-1")
                        .iter()
                        .map(|sample| sample.cpu_percent)
                        .collect::<Vec<_>>(),
                    vec![Some(12.5)],
                );
                // A click while reading must not enqueue work behind this reply.
                for _ in 0..3 {
                    assert!(!registry.request_refresh("conn-1"));
                }
                tokio::time::advance(RESOURCE_SAMPLE_INTERVAL * 2).await;
            }
            response
                .send(Ok(format!("===CPU_DIRECT===\n{cpu}\n===END===")))
                .unwrap();
            tokio::time::timeout(Duration::from_secs(1), updated.recv())
                .await
                .unwrap()
                .unwrap();
            if index == 1 {
                assert!(
                    tokio::time::timeout(Duration::from_millis(100), samples.recv())
                        .await
                        .is_err()
                );
            }
            if index < 2 {
                assert!(registry.request_refresh("conn-1"));
            }
        }
        assert_eq!(
            registry
                .history("conn-1")
                .iter()
                .map(|sample| sample.cpu_percent)
                .collect::<Vec<_>>(),
            vec![Some(12.5), Some(37.5), Some(62.5)],
        );
        assert_eq!(registry.latest("conn-1").unwrap().cpu_percent, Some(62.5));
        assert_eq!(opens.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(
            tokio::time::timeout(Duration::from_millis(100), samples.recv())
                .await
                .is_err()
        );

        // Manual refresh must leave periodic sampling active on the same shell.
        let (_, response) = tokio::time::timeout(RESOURCE_SAMPLE_INTERVAL, samples.recv())
            .await
            .unwrap()
            .unwrap();
        response
            .send(Ok("===CPU_DIRECT===\n87.5\n===END===".into()))
            .unwrap();
        tokio::time::timeout(Duration::from_secs(1), updated.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(registry.latest("conn-1").unwrap().cpu_percent, Some(87.5));
        assert_eq!(opens.load(std::sync::atomic::Ordering::SeqCst), 1);
        registry.stop("conn-1");
        assert!(!registry.request_refresh("conn-1"));
    }

    #[tokio::test(start_paused = true)]
    async fn transient_failures_back_off_before_degrading() {
        let registry = ProfilerRegistry::new();
        let (requests, mut samples) = mpsc::unbounded_channel();
        let (updates, mut updated) = mpsc::channel(1);
        let sampler = Arc::new(ControlledSampler {
            requests,
            opens: Default::default(),
        });
        let mount = |owner: &ProfilerRegistry| {
            owner.start_test_profiler("backoff", sampler.clone(), Some(updates.clone()))
        };
        let mut owner = registry.clone();
        assert!(mount(&owner));
        let start = tokio::time::Instant::now();
        for second in [0, 10, 30] {
            let (_, reply) = samples.recv().await.unwrap();
            assert_eq!(start.elapsed(), Duration::from_secs(second));
            reply.send(Ok("===END===\n".into())).unwrap();
            updated.recv().await.unwrap();
            assert!(!owner.request_refresh("backoff"));
            if second == 0 {
                owner.stop("backoff");
                owner = registry.with_shared_sampling_sessions();
                assert!(mount(&owner));
            }
        }
        assert_eq!(owner.state("backoff"), Some(ProfilerState::Degraded));
        owner.stop("backoff");
        assert!(mount(&registry));
        assert!(!registry.request_refresh("backoff"));
        assert!(
            tokio::time::timeout(Duration::from_secs(600), samples.recv())
                .await
                .is_err()
        );
        for healthy in [false, true] {
            assert!(registry.request_reprobe("backoff", SamplingTarget::Monitor));
            let (_, reply) = samples.recv().await.unwrap();
            assert!(!registry.request_reprobe("backoff", SamplingTarget::Monitor));
            let output = if healthy {
                "===CPU_DIRECT===\n42\n===END===\n"
            } else {
                "===END===\n"
            };
            reply.send(Ok(output.into())).unwrap();
            updated.recv().await.unwrap();
            let status = registry.sampling_status("backoff", SamplingTarget::Monitor);
            assert_eq!(status.stopped, !healthy);
            assert_eq!(status.failures, if healthy { 0 } else { 3 });
        }
        assert_eq!(registry.latest("backoff").unwrap().cpu_percent, Some(42.0));
        registry.stop("backoff");
    }

    #[tokio::test(start_paused = true)]
    async fn interrupted_read_keeps_one_frozen_deadline_across_remounts() {
        let registry = ProfilerRegistry::new();
        let (requests, mut samples) = mpsc::unbounded_channel();
        let sampler = Arc::new(ControlledSampler {
            requests,
            opens: Default::default(),
        });
        let mount = |period| {
            registry.start_with_sampler_on_config(
                "node",
                sampler.clone(),
                "Linux",
                ResourceSamplingConfig {
                    system: false,
                    gpu: false,
                    docker: false,
                    containers: false,
                    processes_interval_secs: period,
                    ..Default::default()
                },
                None,
                Handle::current(),
            )
        };
        registry.set_background_throttled(true);
        assert!(mount(10));
        let start = Instant::now();
        let (_, first) = samples.recv().await.unwrap();
        tokio::time::advance(Duration::from_secs(3)).await;
        registry.interrupt_sampling("node");
        registry.interrupt_sampling("node");
        registry.stop("node");
        registry.set_background_throttled(false);
        assert!(mount(2));
        let status = registry.sampling_status("node", SamplingTarget::Processes);
        assert_eq!(status.failures, 1);
        assert_eq!(status.retry_after, Duration::from_secs(27));
        assert!(!registry.request_refresh("node"));
        let second = samples.recv().await.unwrap();
        assert_eq!(start.elapsed(), Duration::from_secs(30));
        assert!(first.is_closed());
        registry.stop("node");
        drop(second);
        assert_eq!(
            registry
                .sampling_status("node", SamplingTarget::Processes)
                .failures,
            1
        );
        registry.forget_sampling_session("node");
        assert_eq!(
            registry.sampling_status("node", SamplingTarget::Processes),
            crate::SamplingStatus::default()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn sampling_failures_identify_the_stage_and_clear_after_recovery() {
        let registry = ProfilerRegistry::new();
        let (requests, mut samples) = mpsc::unbounded_channel();
        let (updates, mut updated) = mpsc::channel(1);
        registry.start_test_profiler(
            "failure-stages",
            Arc::new(ControlledSampler {
                requests,
                opens: Default::default(),
            }),
            Some(updates),
        );
        for (output, failure, cpu) in [
            (
                Err(ResourceSampleError::Failed(
                    "synthetic-private-error-content".into(),
                )),
                Some(ProfilerFailure::ReadSample),
                None,
            ),
            (
                Ok("===END===\n".into()),
                Some(ProfilerFailure::NoMetrics),
                None,
            ),
            (
                Ok("===CPU_DIRECT===\n42.5\n===END===\n".into()),
                None,
                Some(42.5),
            ),
        ] {
            let (_, response) = tokio::time::timeout(Duration::from_secs(1), samples.recv())
                .await
                .unwrap()
                .unwrap();
            response.send(output).unwrap();
            tokio::time::timeout(Duration::from_secs(1), updated.recv())
                .await
                .unwrap()
                .unwrap();
            let snapshot = registry.snapshot("failure-stages").unwrap();
            assert_eq!(snapshot.failure, failure);
            assert_eq!(snapshot.metrics.unwrap().cpu_percent, cpu);
            assert_eq!(snapshot.state, ProfilerState::Running);
            assert!(
                !format!("{:?}", registry.snapshot("failure-stages"))
                    .contains("synthetic-private-error-content")
            );
            if let Some(stage) = failure {
                assert!(!registry.request_refresh("failure-stages"));
                let delay = if stage == ProfilerFailure::ReadSample {
                    10
                } else {
                    20
                };
                tokio::time::advance(Duration::from_secs(delay)).await;
            }
        }
        registry.stop("failure-stages");
    }

    #[tokio::test(start_paused = true)]
    async fn denied_monitor_summaries_recover_together_without_stopping_cpu() {
        use SamplingTarget::{Containers, Gpu, Monitor, MonitorDocker, MonitorGpu};
        let registry = ProfilerRegistry::new();
        let (requests, mut samples) = mpsc::unbounded_channel();
        let (tx, mut updates) = mpsc::channel(1);
        registry.start_with_sampler_on_config(
            "node",
            Arc::new(ControlledSampler {
                requests,
                opens: Default::default(),
            }),
            "Linux",
            ResourceSamplingConfig {
                processes: false,
                containers: false,
                ..Default::default()
            },
            Some(tx),
            Handle::current(),
        );
        let sections = [MonitorGpu, MonitorDocker];
        let healthy = "===GPUS===\n0\tA100\t76\t20480\t40960\n===DOCKER===\n===DOCKER_END===";
        let denied =
            "===GPUS===\n===DOCKER===\n__OXIDE_DOCKER_ERROR__\tpermission denied\n===DOCKER_END===";
        for (cpu, summary, stopped) in [
            (20, denied, true),
            (21, healthy, true),
            (22, healthy, false),
        ] {
            let (_, reply) = tokio::time::timeout(Duration::from_secs(1), samples.recv())
                .await
                .unwrap()
                .unwrap();
            reply
                .send(Ok(format!("===CPU_DIRECT===\n{cpu}\n{summary}\n===END===")))
                .unwrap();
            updates.recv().await.unwrap();
            assert_eq!(
                registry.latest("node").unwrap().cpu_percent,
                Some(cpu as f64)
            );
            for target in sections {
                assert_eq!(registry.sampling_status("node", target).stopped, stopped);
            }
            for target in [Monitor, Gpu, Containers] {
                assert_eq!(
                    registry.sampling_status("node", target),
                    crate::SamplingStatus::default()
                );
            }
            match cpu {
                20 => assert!(registry.request_refresh("node")),
                21 => assert!(registry.request_reprobes("node", &sections)),
                _ => assert!(!registry.request_reprobes("node", &sections)),
            }
        }
        registry.stop("node");
    }

    #[tokio::test(start_paused = true)]
    async fn oversized_docker_samples_report_failure_and_recover() {
        let registry = ProfilerRegistry::new();
        let (requests, mut samples) = mpsc::unbounded_channel();
        let (updates, mut updated) = mpsc::channel(1);
        let opens = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        registry.start_with_sampler_on_config(
            "docker-limit",
            Arc::new(ControlledSampler {
                requests,
                opens: opens.clone(),
            }),
            "Linux",
            ResourceSamplingConfig {
                docker: true,
                // The metrics docker section is under test; the inventory
                // sampler must not open a second scripted shell.
                containers: false,
                ..ResourceSamplingConfig::default()
            },
            Some(updates),
            Handle::current(),
        );
        for (output, expected) in [
            (
                Err(ResourceSampleError::OutputLimit {
                    channel_reusable: true,
                }),
                crate::ResourceDockerStatus::OutputLimit,
            ),
            (
                Ok("===DOCKER===\n===DOCKER_END===\n===END===\n".into()),
                crate::ResourceDockerStatus::Available,
            ),
        ] {
            let (_, response) = tokio::time::timeout(Duration::from_secs(1), samples.recv())
                .await
                .unwrap()
                .unwrap();
            response.send(output).unwrap();
            tokio::time::timeout(Duration::from_secs(1), updated.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                registry
                    .snapshot("docker-limit")
                    .unwrap()
                    .metrics
                    .unwrap()
                    .docker
                    .status,
                expected
            );
            if expected == crate::ResourceDockerStatus::OutputLimit {
                assert!(!registry.request_refresh("docker-limit"));
                tokio::time::advance(RESOURCE_SAMPLE_INTERVAL).await;
            } else {
                // A valid Docker section cannot heal missing core metrics.
                assert_eq!(
                    registry
                        .sampling_status("docker-limit", SamplingTarget::Monitor)
                        .failures,
                    2
                );
                assert_eq!(
                    registry
                        .sampling_status("docker-limit", SamplingTarget::MonitorDocker)
                        .failures,
                    0
                );
            }
        }
        registry.stop("docker-limit");
        assert_eq!(
            opens.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "a drained sample must reuse its channel"
        );
    }

    impl ProfilerRegistry {
        /// Existing profiler tests mock the metrics shell; the container
        /// sampler would open a second one and consume their scripted
        /// responses, so test profilers opt out of container sampling.
        fn start_test_profiler(
            &self,
            connection_id: &str,
            sampler: Arc<dyn ResourceSampler>,
            update_tx: Option<mpsc::Sender<()>>,
        ) -> bool {
            let config = ResourceSamplingConfig {
                docker: false,
                containers: false,
                ..ResourceSamplingConfig::default()
            };
            self.start_with_sampler_on_config(
                connection_id,
                sampler,
                "Linux",
                config,
                update_tx,
                Handle::current(),
            )
        }
    }

    #[tokio::test(start_paused = true)]
    async fn quick_monitor_accelerates_only_system_reads_and_preserves_page_deadlines_on_retry() {
        let page = ProfilerRegistry::new();
        let (requests, mut samples) = mpsc::unbounded_channel();
        let (tx, mut updates) = mpsc::channel(1);
        let sampler = Arc::new(ControlledSampler {
            requests,
            opens: Default::default(),
        });
        let config = ResourceSamplingConfig {
            sample_interval_secs: 60,
            processes: false,
            containers: false,
            ..Default::default()
        };
        page.start_with_sampler_on_config(
            "host",
            sampler.clone(),
            "Linux",
            config,
            Some(tx),
            Handle::current(),
        );
        let mut demand = None;
        let start = Instant::now();
        for second in [0, 2, 4, 6, 60] {
            let (command, reply) = tokio::time::timeout(Duration::from_secs(61), samples.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(start.elapsed(), Duration::from_secs(second));
            let full = second == 0 || second == 60;
            assert_eq!(command.contains("===GPUS==="), full);
            assert_eq!(command.contains("===DOCKER==="), full);
            if second == 4 {
                reply.send(Ok("===END===\n".into())).unwrap();
                updates.recv().await.unwrap();
                demand = None;
                continue;
            }
            let extra = if full {
                "===GPUS===\n0\tA100\t76\t20480\t40960\n===DOCKER===\n===DOCKER_END===\n"
            } else {
                ""
            };
            reply
                .send(Ok(format!("===CPU_DIRECT===\n{second}\n{extra}===END===")))
                .unwrap();
            updates.recv().await.unwrap();
            let sample = page.latest("host").unwrap();
            assert_eq!(sample.cpu_percent, Some(second as f64));
            assert_eq!(sample.gpus[0].name, "A100");
            if second == 0 {
                page.share_monitor_interval("host", 2, &mut demand);
            }
        }
        assert_eq!(sampler.opens.load(Ordering::SeqCst), 1);
        page.stop("host");
    }

    #[tokio::test]
    async fn changing_either_monitor_or_process_interval_restarts_sampling() {
        let registry = ProfilerRegistry::new();
        let (requests, mut samples) = mpsc::unbounded_channel();
        let opens = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let sampler = Arc::new(ControlledSampler {
            requests,
            opens: opens.clone(),
        });
        let start = |sample_interval_secs, processes_interval_secs| {
            registry.start_with_sampler_on_config(
                "conn",
                sampler.clone(),
                "Linux",
                ResourceSamplingConfig {
                    sample_interval_secs,
                    processes_interval_secs,
                    containers: false,
                    ..Default::default()
                },
                None,
                Handle::current(),
            )
        };
        assert!(start(10, 10));
        let first = tokio::time::timeout(Duration::from_secs(1), samples.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(!start(10, 10));
        assert!(start(5, 10));
        let second = tokio::time::timeout(Duration::from_secs(1), samples.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(opens.load(Ordering::SeqCst), 2);
        assert!(start(5, 15));
        let third = tokio::time::timeout(Duration::from_secs(1), samples.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(opens.load(Ordering::SeqCst), 3);
        registry.stop("conn");
        drop((first, second, third));
    }

    type SampleRequest = (String, oneshot::Sender<Result<String, ResourceSampleError>>);

    struct ControlledSampler {
        requests: mpsc::UnboundedSender<SampleRequest>,
        opens: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl ResourceSampler for ControlledSampler {
        fn open_shell<'a>(
            &'a self,
            _: &'a str,
            _: Duration,
        ) -> ResourceSamplerFuture<'a, Result<Box<dyn ResourceSampleShell>, String>> {
            Box::pin(async move {
                self.opens.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(Box::new(ControlledShell(self.requests.clone()))
                    as Box<dyn ResourceSampleShell>)
            })
        }
    }

    struct ControlledShell(mpsc::UnboundedSender<SampleRequest>);

    impl ResourceSampleShell for ControlledShell {
        fn sample_until<'a>(
            &'a mut self,
            command: &'a str,
            _: &'a str,
            _: Duration,
            _: usize,
        ) -> ResourceSamplerFuture<'a, Result<String, ResourceSampleError>> {
            Box::pin(async move {
                let (tx, rx) = oneshot::channel();
                self.0.send((command.to_owned(), tx)).unwrap();
                rx.await.unwrap()
            })
        }

        fn close<'a>(&'a mut self) -> ResourceSamplerFuture<'a, Result<(), String>> {
            Box::pin(async { Ok(()) })
        }
    }

    #[tokio::test]
    async fn stopping_cancels_in_flight_open_and_sample_and_releases_the_owner() {
        for block_open in [true, false] {
            let registry = ProfilerRegistry::new();
            let entered = Arc::new(tokio::sync::Notify::new());
            let closed = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let (dropped_tx, dropped_rx) = oneshot::channel();
            let sampler = Arc::new(BlockingSampler {
                block_open,
                entered: entered.clone(),
                closed: closed.clone(),
                dropped: Some(dropped_tx),
            });
            let owner = Arc::downgrade(&sampler);
            registry.start_test_profiler("conn-1", sampler, None);
            tokio::time::timeout(Duration::from_secs(1), entered.notified())
                .await
                .expect(
                    "sampler must enter the blocked operation without waiting for a periodic tick",
                );
            registry.stop("conn-1");
            tokio::time::timeout(Duration::from_secs(1), dropped_rx)
                .await
                .expect("stop must interrupt the blocked operation")
                .expect("sampler owner must be dropped");
            assert!(owner.upgrade().is_none());
            assert_eq!(
                closed.load(std::sync::atomic::Ordering::SeqCst),
                !block_open
            );
            assert!(registry.connection_ids().is_empty());
        }
    }

    struct BlockingSampler {
        block_open: bool,
        entered: Arc<tokio::sync::Notify>,
        closed: Arc<std::sync::atomic::AtomicBool>,
        dropped: Option<oneshot::Sender<()>>,
    }

    impl Drop for BlockingSampler {
        fn drop(&mut self) {
            let _ = self.dropped.take().unwrap().send(());
        }
    }

    impl ResourceSampler for BlockingSampler {
        fn open_shell<'a>(
            &'a self,
            _: &'a str,
            _: Duration,
        ) -> ResourceSamplerFuture<'a, Result<Box<dyn ResourceSampleShell>, String>> {
            Box::pin(async move {
                if self.block_open {
                    self.entered.notify_one();
                    std::future::pending::<()>().await;
                }
                Ok(Box::new(BlockingShell {
                    entered: self.entered.clone(),
                    closed: self.closed.clone(),
                }) as Box<dyn ResourceSampleShell>)
            })
        }
    }

    struct BlockingShell {
        entered: Arc<tokio::sync::Notify>,
        closed: Arc<std::sync::atomic::AtomicBool>,
    }

    impl ResourceSampleShell for BlockingShell {
        fn sample_until<'a>(
            &'a mut self,
            _: &'a str,
            _: &'a str,
            _: Duration,
            _: usize,
        ) -> ResourceSamplerFuture<'a, Result<String, ResourceSampleError>> {
            Box::pin(async move {
                self.entered.notify_one();
                std::future::pending().await
            })
        }

        fn close<'a>(&'a mut self) -> ResourceSamplerFuture<'a, Result<(), String>> {
            Box::pin(async move {
                self.closed.store(true, std::sync::atomic::Ordering::SeqCst);
                Ok(())
            })
        }
    }

    impl ResourceSampler for FailingSampler {
        fn open_shell<'a>(
            &'a self,
            _init_command: &'a str,
            _timeout: Duration,
        ) -> ResourceSamplerFuture<'a, Result<Box<dyn ResourceSampleShell>, String>> {
            Box::pin(async { Err("open failed".to_string()) })
        }
    }
}
