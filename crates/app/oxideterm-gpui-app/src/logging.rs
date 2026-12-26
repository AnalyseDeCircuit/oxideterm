use std::{
    backtrace::Backtrace,
    cell::Cell,
    collections::VecDeque,
    fmt::Write as _,
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    panic::PanicHookInfo,
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context as _, Result};
use oxideterm_settings::{DiagnosticsLogLevel, PersistedSettings};
use tracing::{
    Subscriber,
    field::{Field, Visit},
    metadata::LevelFilter,
    span,
    subscriber::Interest,
};
use tracing_appender::non_blocking::{ErrorCounter, NonBlockingBuilder, WorkerGuard};
use tracing_subscriber::{
    EnvFilter, Layer, Registry, fmt,
    layer::{Context as LayerContext, Filter, SubscriberExt},
    registry::LookupSpan,
    reload,
    util::SubscriberInitExt,
};
use zeroize::{Zeroize, Zeroizing};

const LOG_FILE_NAME: &str = "oxideterm-native.log";
const CRASH_LOG_FILE_NAME: &str = "oxideterm-native-crash.log";
const LEGACY_LOG_FILE_PREFIX: &str = "oxideterm-native.";
const MAX_LOG_FILE_BYTES: u64 = 10 * 1024 * 1024;
// The bounded channel initializes every slot, even before the first log event.
const LOG_QUEUE_CAPACITY: usize = 8_192;
const MAX_CRASH_LOG_BYTES: u64 = 2 * 1024 * 1024;
const MAX_REDACT_LINE_BYTES: usize = 64 * 1024;
const FLIGHT_RECORDER_CAPACITY: usize = 256;
const FLIGHT_RECORDER_MAX_ENTRY_BYTES: usize = 512;
const FLIGHT_RECORDER_DUMP_LIMIT: usize = 128;
const OVERSIZED_LOG_ENTRY_MARKER: &[u8] = b"[oversized log entry omitted]\n";
const DEFAULT_LOG_FILTER: &str = "warn,\
oxideterm_flight_recorder_dump=info,\
oxideterm_gpui_app=info,\
oxideterm_ssh=info,\
oxideterm_terminal=info,\
oxideterm_forwarding=info,\
oxideterm_sftp=info,\
oxideterm_ftp=info,\
oxideterm_mosh=info,\
oxideterm_ble=info,\
oxideterm_docker=info,\
oxideterm_discovery=info,\
oxideterm_remote_desktop=info,\
oxideterm_connections=info,\
oxideterm_settings=info,\
oxideterm_secret_store=info,\
oxideterm_portable_runtime=info,\
oxideterm_connection_monitor=info,\
oxideterm_network_proxy=info,\
oxideterm_public_mcp_host=info,\
oxideterm_x11_forwarding=info,\
oxideterm_trzsz=info,\
oxideterm_pcm_audio=info,\
oxideterm_desktop_presence=info,\
oxideterm_plugin_host_api=info,\
oxideterm_plugin_registry=info,\
oxideterm_plugin_wasm_runtime=info,\
oxideterm_cloud_sync=info,\
oxideterm_ai=info,\
oxideterm_update=info,\
oxideterm_gpui_connections=info,\
oxideterm_gpui_remote_desktop=info,\
oxideterm_gpui_sftp=info,\
oxideterm_gpui_terminal=info";
const DEBUG_LOG_FILTER: &str = "warn,\
oxideterm_flight_recorder_dump=info,\
oxideterm_gpui_app=debug,\
oxideterm_gpui_platform=debug,\
oxideterm_gpui_terminal=debug,\
oxideterm_gpui_terminal_view=debug,\
oxideterm_gpui_connections=debug,\
oxideterm_gpui_sftp=debug,\
oxideterm_gpui_remote_desktop=debug,\
oxideterm_gpui_file_manager=debug,\
oxideterm_gpui_forwards=debug,\
oxideterm_gpui_editor=debug,\
oxideterm_gpui_ide=debug,\
oxideterm_gpui_ai=debug,\
oxideterm_gpui_audit=debug,\
oxideterm_gpui_cloud_sync=debug,\
oxideterm_gpui_background=debug,\
oxideterm_gpui_host_tools=debug,\
oxideterm_gpui_markdown=debug,\
oxideterm_gpui_onboarding=debug,\
oxideterm_gpui_quick_commands=debug,\
oxideterm_gpui_command_sender=debug,\
oxideterm_gpui_settings_view=debug,\
oxideterm_gpui_shell=debug,\
oxideterm_gpui_ui=debug,\
oxideterm_ssh=debug,\
oxideterm_ssh_launch=debug,\
oxideterm_terminal=debug,\
oxideterm_terminal_emulator=debug,\
oxideterm_forwarding=debug,\
oxideterm_x11_forwarding=debug,\
oxideterm_wsl_graphics=debug,\
oxideterm_sftp=debug,\
oxideterm_ftp=debug,\
oxideterm_mosh=debug,\
oxideterm_et=debug,\
oxideterm_ble=debug,\
oxideterm_docker=debug,\
oxideterm_discovery=debug,\
oxideterm_remote_desktop=debug,\
oxideterm_connections=debug,\
oxideterm_connection_monitor=debug,\
oxideterm_network_proxy=debug,\
oxideterm_ai=debug,\
oxideterm_public_mcp=debug,\
oxideterm_public_mcp_host=debug,\
oxideterm_plugin_manifest=debug,\
oxideterm_plugin_protocol=debug,\
oxideterm_plugin_registry=debug,\
oxideterm_plugin_host_api=debug,\
oxideterm_plugin_wasm_runtime=debug,\
oxideterm_ide_core=debug,\
oxideterm_ide_fs=debug,\
oxideterm_local_files=debug,\
oxideterm_modem_transfer=debug,\
oxideterm_trzsz=debug,\
oxideterm_tmux=debug,\
oxideterm_quick_commands=debug,\
oxideterm_audit=debug,\
oxideterm_settings=debug,\
oxideterm_portable_runtime=debug,\
oxideterm_secret_store=debug,\
oxideterm_security_key=debug,\
oxideterm_pcm_audio=debug,\
oxideterm_desktop_presence=debug,\
oxideterm_background_media=debug,\
oxideterm_image_decoder=debug,\
oxideterm_cloud_sync=debug,\
oxideterm_update=debug,\
russh=info,\
gpui=info,\
gpui_platform_apple=info,\
gpui_platform_macos=info,\
gpui_platform_windows=info,\
gpui_platform_linux=info,\
gpui_renderer_wgpu=info,\
gpui_renderer_d3d11=info,\
zed_xim=info";

/// Local RFC 3339 millisecond timestamp matching `oxideterm-native-crash.log` so
/// users and maintainers can correlate main logs with crash reports and local clock time.
struct LocalRfc3339Timer;

impl fmt::time::FormatTime for LocalRfc3339Timer {
    fn format_time(&self, writer: &mut fmt::format::Writer<'_>) -> std::fmt::Result {
        let now = chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, false);
        writer.write_str(&now)
    }
}

static CRASH_LOG_DIR: OnceLock<PathBuf> = OnceLock::new();
static CRASH_LOG_WRITE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static PANIC_HOOK_INSTALLED: OnceLock<()> = OnceLock::new();
static LOG_INIT_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static FILTER_RELOAD_HANDLE: OnceLock<reload::Handle<EnvFilter, Registry>> = OnceLock::new();
static FILE_LOG_GUARD: OnceLock<Mutex<Option<WorkerGuard>>> = OnceLock::new();
static FILE_LOG_ERRORS: OnceLock<ErrorCounter> = OnceLock::new();
static ENV_FILTER_OVERRIDDEN: OnceLock<bool> = OnceLock::new();
static LOGGING_ENABLED: AtomicBool = AtomicBool::new(false);
static FLIGHT_RECORDER_ENABLED: AtomicBool = AtomicBool::new(false);
static FLIGHT_RECORDER: OnceLock<Mutex<FlightRecorderRing>> = OnceLock::new();

/// Flushes the background file-logging worker on clean process exit, whether
/// file logging was initialized at startup or activated lazily mid-session.
pub(crate) struct LoggingGuard;

impl Drop for LoggingGuard {
    fn drop(&mut self) {
        if let Some(slot) = FILE_LOG_GUARD.get()
            && let Ok(mut guard) = slot.lock()
        {
            guard.take();
        }
    }
}

#[derive(Default)]
struct FlightRecorderRing {
    entries: VecDeque<String>,
    capacity: usize,
}

impl FlightRecorderRing {
    fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    fn push(&mut self, entry: FlightEntry) {
        if self.capacity == 0 {
            return;
        }
        if self.entries.len() >= self.capacity {
            self.entries.pop_front();
        }
        self.entries.push_back(entry.0);
    }

    fn snapshot_tail(&self, limit: usize) -> Vec<String> {
        let skip = self.entries.len().saturating_sub(limit);
        self.entries.iter().skip(skip).cloned().collect()
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.entries.shrink_to_fit();
    }
}

fn flight_recorder() -> &'static Mutex<FlightRecorderRing> {
    FLIGHT_RECORDER.get_or_init(|| Mutex::new(FlightRecorderRing::new(FLIGHT_RECORDER_CAPACITY)))
}

struct FlightEntry(String);

impl FlightEntry {
    fn prepare(line: String) -> Self {
        let mut safe = oxideterm_audit::redact_owned(line);
        if safe.len() > FLIGHT_RECORDER_MAX_ENTRY_BYTES {
            safe.truncate(safe.floor_char_boundary(FLIGHT_RECORDER_MAX_ENTRY_BYTES));
            safe.push_str("...[truncated]");
        }
        Self(safe)
    }
}

struct FlightSpanFields(String);

#[derive(Default)]
struct CompactFieldVisitor {
    message: Option<Zeroizing<String>>,
    fields: Zeroizing<String>,
}

impl Visit for CompactFieldVisitor {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = Some(Zeroizing::new(value.to_owned()));
        } else {
            if !self.fields.is_empty() {
                self.fields.push(' ');
            }
            let _ = write!(self.fields, "{}={}", field.name(), value);
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.message = Some(Zeroizing::new(format!("{value:?}")));
        } else {
            if !self.fields.is_empty() {
                self.fields.push(' ');
            }
            let _ = write!(self.fields, "{}={:?}", field.name(), value);
        }
    }
}

/// In-memory ring buffer capturing recent OxideTerm events (including `debug!`
/// breadcrumbs and active span context) whenever logging is enabled, and disabled
/// completely when logging is turned off.
struct FlightRecorderLayer;

struct FlightRecorderFilter(EnvFilter);

impl<S> Filter<S> for FlightRecorderFilter {
    fn enabled(&self, meta: &tracing::Metadata<'_>, cx: &LayerContext<'_, S>) -> bool {
        FLIGHT_RECORDER_ENABLED.load(Ordering::Relaxed)
            && <EnvFilter as Filter<S>>::enabled(&self.0, meta, cx)
    }

    fn callsite_enabled(&self, meta: &'static tracing::Metadata<'static>) -> Interest {
        if !FLIGHT_RECORDER_ENABLED.load(Ordering::Relaxed) {
            return Interest::never();
        }
        <EnvFilter as Filter<S>>::callsite_enabled(&self.0, meta)
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
        if !FLIGHT_RECORDER_ENABLED.load(Ordering::Relaxed) {
            return Some(LevelFilter::OFF);
        }
        <EnvFilter as Filter<S>>::max_level_hint(&self.0)
    }
}

impl<S> Layer<S> for FlightRecorderLayer
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attrs: &span::Attributes<'_>, id: &span::Id, ctx: LayerContext<'_, S>) {
        if !FLIGHT_RECORDER_ENABLED.load(Ordering::Relaxed) {
            return;
        }
        if let Some(span) = ctx.span(id) {
            let mut visitor = CompactFieldVisitor::default();
            attrs.record(&mut visitor);
            let mut formatted = span.name().to_owned();
            if !visitor.fields.is_empty() {
                formatted.push('{');
                formatted.push_str(&visitor.fields);
                formatted.push('}');
            }
            let redacted = oxideterm_audit::redact_owned(formatted);
            span.extensions_mut().insert(FlightSpanFields(redacted));
        }
    }

    fn on_event(&self, event: &tracing::Event<'_>, ctx: LayerContext<'_, S>) {
        if !FLIGHT_RECORDER_ENABLED.load(Ordering::Relaxed) {
            return;
        }
        let meta = event.metadata();
        let target = meta.target();
        // Skip our own flight-recorder dump lines to prevent feedback loops.
        if target == "oxideterm_flight_recorder_dump" {
            return;
        }
        let timestamp = chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, false);
        let thread = std::thread::current();
        let thread_name = thread.name().unwrap_or("<unnamed>");

        let mut spans = String::new();
        if let Some(scope) = ctx.event_scope(event) {
            for span in scope.from_root() {
                if !spans.is_empty() {
                    spans.push_str(" > ");
                }
                if let Some(fields) = span.extensions().get::<FlightSpanFields>() {
                    spans.push_str(&fields.0);
                } else {
                    spans.push_str(span.name());
                }
            }
        }

        let mut visitor = CompactFieldVisitor::default();
        event.record(&mut visitor);

        let mut line = String::with_capacity(192);
        let _ = write!(line, "{timestamp} {} [{thread_name}] ", meta.level());
        if !spans.is_empty() {
            let _ = write!(line, "[{spans}] ");
        }
        let _ = write!(line, "{target}:");
        if let Some(message) = visitor.message.as_deref() {
            let _ = write!(line, " {message}");
        }
        if !visitor.fields.is_empty() {
            let _ = write!(line, " {}", visitor.fields.as_str());
        }

        let entry = FlightEntry::prepare(line);
        if let Ok(mut ring) = flight_recorder().try_lock() {
            ring.push(entry);
        }
    }
}

/// Line-buffered sink wrapper that runs every formatted log line through
/// `oxideterm_audit::redact` before it reaches disk, ensuring dependency errors
/// or unexpected tokens never leak into `oxideterm-native.log`.
struct RedactingLogWriter<W: Write> {
    inner: W,
    pending: Zeroizing<Vec<u8>>,
    discarding: bool,
}

impl<W: Write> RedactingLogWriter<W> {
    fn new(inner: W) -> Self {
        Self {
            inner,
            pending: Zeroizing::default(),
            discarding: false,
        }
    }

    fn write_record(inner: &mut W, bytes: &[u8]) -> io::Result<()> {
        let text = String::from_utf8_lossy(bytes);
        let mut safe = oxideterm_audit::redact(&text);
        // Redaction may discard the suffix including the record delimiter.
        if bytes.ends_with(b"\n") && !safe.ends_with('\n') {
            safe.push('\n');
        }
        inner.write_all(safe.as_bytes())
    }
}

impl<W: Write> Write for RedactingLogWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        for part in bytes.split_inclusive(|&byte| byte == b'\n') {
            let complete = part.ends_with(b"\n");
            if self.discarding {
                self.discarding = !complete;
            } else if part.len() > MAX_REDACT_LINE_BYTES - self.pending.len() {
                // Never redact a prefix and resume in the middle of a credential.
                self.pending.zeroize();
                self.discarding = !complete;
                self.inner.write_all(OVERSIZED_LOG_ENTRY_MARKER)?;
            } else if complete && self.pending.is_empty() {
                Self::write_record(&mut self.inner, part)?;
            } else {
                self.pending.extend_from_slice(part);
                if complete {
                    let result = Self::write_record(&mut self.inner, &self.pending);
                    self.pending.zeroize();
                    result?;
                }
            }
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        // A flush is not a record boundary. The formatter owns one writer per event.
        self.inner.flush()
    }
}

impl<W: Write> Drop for RedactingLogWriter<W> {
    fn drop(&mut self) {
        if !self.pending.is_empty() {
            let _ = Self::write_record(&mut self.inner, &self.pending);
        }
    }
}

thread_local! {
    static IN_PANIC_HOOK: Cell<bool> = const { Cell::new(false) };
}

struct PanicHookReentrancyGuard;

impl Drop for PanicHookReentrancyGuard {
    fn drop(&mut self) {
        IN_PANIC_HOOK.with(|flag| flag.set(false));
    }
}

struct SizeLimitedLogWriter {
    file: File,
    current_len: u64,
    max_len: u64,
}

impl SizeLimitedLogWriter {
    fn open(path: &Path, max_len: u64) -> io::Result<Self> {
        if max_len == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "log file size limit must be greater than zero",
            ));
        }
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(path)?;
        let current_len = file.metadata()?.len();
        let mut writer = Self {
            file,
            current_len,
            max_len,
        };
        if current_len > max_len {
            writer.compact_for(0)?;
        }
        writer.file.seek(SeekFrom::End(0))?;
        Ok(writer)
    }

    fn compact_for(&mut self, incoming_len: u64) -> io::Result<()> {
        let history_budget = (self.max_len / 2).min(self.max_len.saturating_sub(incoming_len));
        let tail_start = self.current_len.saturating_sub(history_budget);
        self.file.seek(SeekFrom::Start(tail_start))?;

        let mut recent_log = Vec::with_capacity(history_budget as usize);
        self.file.read_to_end(&mut recent_log)?;
        if tail_start > 0 {
            // Drop the partial line at the compaction boundary so the retained
            // file always begins with a complete UTF-8 log record.
            match recent_log.iter().position(|byte| *byte == b'\n') {
                Some(first_line_end) => {
                    recent_log.drain(..=first_line_end);
                }
                None => recent_log.clear(),
            }
        }

        self.file.set_len(0)?;
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&recent_log)?;
        self.current_len = recent_log.len() as u64;
        Ok(())
    }
}

impl Write for SizeLimitedLogWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.is_empty() {
            return Ok(0);
        }

        let original_len = bytes.len();
        let bytes = if bytes.len() as u64 > self.max_len {
            let marker_start = OVERSIZED_LOG_ENTRY_MARKER
                .len()
                .saturating_sub(self.max_len as usize);
            &OVERSIZED_LOG_ENTRY_MARKER[marker_start..]
        } else {
            bytes
        };
        let incoming_len = bytes.len() as u64;
        if self.current_len.saturating_add(incoming_len) > self.max_len {
            self.compact_for(incoming_len)?;
        }
        self.file.write_all(bytes)?;
        self.current_len += incoming_len;
        Ok(original_len)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

pub(crate) fn init_file_logging(
    settings: &PersistedSettings,
    settings_path: Option<&Path>,
) -> Result<LoggingGuard> {
    let log_dir = log_directory_from_settings_path(settings_path);
    let _ = CRASH_LOG_DIR.set(log_dir.clone());
    let env_filter = EnvFilter::try_from_default_env().ok();
    let _ = ENV_FILTER_OVERRIDDEN.set(env_filter.is_some());

    // When configured as Off without an explicit RUST_LOG override, skip creating
    // the log directory, opening files, spawning the background worker thread, and
    // allocating the 8,192-slot log queue.
    if settings.diagnostics.log_level == DiagnosticsLogLevel::Off && env_filter.is_none() {
        LOGGING_ENABLED.store(false, Ordering::Release);
        FLIGHT_RECORDER_ENABLED.store(false, Ordering::Release);
        return Ok(LoggingGuard);
    }

    activate_file_logging(settings, &log_dir, env_filter)?;
    Ok(LoggingGuard)
}

fn activate_file_logging(
    settings: &PersistedSettings,
    log_dir: &Path,
    env_filter: Option<EnvFilter>,
) -> Result<bool> {
    let lock = LOG_INIT_LOCK.get_or_init(|| Mutex::new(()));
    let _init_guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if FILTER_RELOAD_HANDLE.get().is_some() {
        return Ok(false);
    }

    std::fs::create_dir_all(log_dir)
        .with_context(|| format!("failed to create log directory at {}", log_dir.display()))?;
    if let Err(error) = remove_legacy_daily_logs(log_dir) {
        // A stale file cleanup failure must not disable current-session logs.
        eprintln!("failed to remove legacy OxideTerm daily logs: {error}");
    }

    let log_path = log_dir.join(LOG_FILE_NAME);
    let file_writer = SizeLimitedLogWriter::open(&log_path, MAX_LOG_FILE_BYTES)
        .with_context(|| format!("failed to open log file at {}", log_path.display()))?;
    let (writer, guard) = NonBlockingBuilder::default()
        .buffered_lines_limit(LOG_QUEUE_CAPACITY)
        .finish(file_writer);
    let errors = writer.error_counter();
    let filter = env_filter.unwrap_or_else(|| build_log_filter(settings.diagnostics.log_level));
    let (filter_layer, reload_handle) = reload::Layer::new(filter);

    LOGGING_ENABLED.store(true, Ordering::Release);
    FLIGHT_RECORDER_ENABLED.store(true, Ordering::Release);

    let file_layer = fmt::layer()
        .with_timer(LocalRfc3339Timer)
        // The bounded async queue must only ever own redacted bytes.
        .with_writer(move || RedactingLogWriter::new(writer.clone()))
        .with_ansi(false)
        .with_target(true)
        .with_thread_names(true)
        .with_thread_ids(true)
        .with_file(true)
        .with_line_number(true)
        .with_filter(filter_layer);
    let flight_recorder_layer =
        FlightRecorderLayer.with_filter(FlightRecorderFilter(EnvFilter::new(DEBUG_LOG_FILTER)));

    let subscriber = tracing_subscriber::registry()
        .with(file_layer)
        .with(flight_recorder_layer);

    // Tests or embedding hosts may already have installed a global subscriber.
    // In that case OxideTerm should keep running and simply skip its file sink.
    if subscriber.try_init().is_err() {
        return Ok(false);
    }
    let _ = FILTER_RELOAD_HANDLE.set(reload_handle);
    let _ = FILE_LOG_ERRORS.set(errors);
    let slot = FILE_LOG_GUARD.get_or_init(|| Mutex::new(None));
    if let Ok(mut stored) = slot.lock() {
        *stored = Some(guard);
    }

    tracing::info!(
        log_path = %log_path.display(),
        max_log_file_bytes = MAX_LOG_FILE_BYTES,
        log_level = ?settings.diagnostics.log_level,
        "OxideTerm native file logging initialized"
    );
    log_environment_summary(settings, "startup");
    Ok(true)
}

fn dropped_log_lines() -> usize {
    FILE_LOG_ERRORS.get().map_or(0, ErrorCounter::dropped_lines)
}

fn log_environment_summary(settings: &PersistedSettings, trigger: &'static str) {
    let portable = oxideterm_portable_runtime::is_portable_mode().unwrap_or(false);
    tracing::info!(
        trigger,
        log_queue_capacity = LOG_QUEUE_CAPACITY,
        dropped_log_lines = dropped_log_lines(),
        version = oxideterm_environment::app_version(),
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
        portable,
        language = ?settings.general.language,
        render_profile = ?settings.appearance.render_profile,
        terminal_renderer = ?settings.terminal.renderer,
        adaptive_renderer = ?settings.terminal.adaptive_renderer,
        frosted_glass = ?settings.appearance.frosted_glass,
        update_channel = ?settings.general.update_channel,
        update_source = ?settings.general.update_source,
        update_proxy_mode = ?settings.general.update_proxy.mode,
        upstream_proxy_configured = settings.network.upstream_proxy.is_some(),
        log_level = ?settings.diagnostics.log_level,
        "OxideTerm runtime environment"
    );
}

fn build_log_filter(level: DiagnosticsLogLevel) -> EnvFilter {
    EnvFilter::new(match level {
        DiagnosticsLogLevel::Off => "off",
        DiagnosticsLogLevel::Standard => DEFAULT_LOG_FILTER,
        DiagnosticsLogLevel::Debug => DEBUG_LOG_FILTER,
    })
}

pub(crate) fn set_log_level(level: DiagnosticsLogLevel, settings: &PersistedSettings) {
    // Explicit RUST_LOG takes precedence over settings-driven log level changes.
    if ENV_FILTER_OVERRIDDEN.get().copied().unwrap_or(false) {
        return;
    }

    if level == DiagnosticsLogLevel::Off {
        LOGGING_ENABLED.store(false, Ordering::Release);
        FLIGHT_RECORDER_ENABLED.store(false, Ordering::Release);
        if let Some(handle) = FILTER_RELOAD_HANDLE.get() {
            let _ = handle.reload(build_log_filter(DiagnosticsLogLevel::Off));
        }
        if let Some(ring) = FLIGHT_RECORDER.get()
            && let Ok(mut ring) = ring.lock()
        {
            ring.clear();
        }
        return;
    }

    let Some(handle) = FILTER_RELOAD_HANDLE.get() else {
        // Started in Off mode; lazily initialize file logging now that the user turned it on.
        if let Some(log_dir) = CRASH_LOG_DIR.get()
            && let Err(error) = activate_file_logging(settings, log_dir, None)
        {
            LOGGING_ENABLED.store(false, Ordering::Release);
            FLIGHT_RECORDER_ENABLED.store(false, Ordering::Release);
            eprintln!("failed to activate OxideTerm file logging: {error:#}");
        }
        return;
    };

    LOGGING_ENABLED.store(true, Ordering::Release);
    FLIGHT_RECORDER_ENABLED.store(true, Ordering::Release);
    let next_filter = build_log_filter(level);
    if handle.reload(next_filter).is_ok() {
        tracing::info!(log_level = ?level, "Updated OxideTerm native log filter");
        if level == DiagnosticsLogLevel::Debug {
            // Re-emit the environment fingerprint and recent pre-debug flight
            // recorder breadcrumbs so mid-session bug logs stay self-contained.
            log_environment_summary(settings, "debug_enabled");
            dump_flight_recorder_to_log("debug_enabled");
        }
    }
}

/// Flushes the environment summary and recent in-memory flight-recorder events
/// into `oxideterm-native.log` when the user opens the logs directory while
/// Standard logging is active, preserving pre-failure breadcrumbs without constant disk I/O.
pub(crate) fn dump_diagnostic_snapshot_on_open_logs(settings: &PersistedSettings) {
    let env_overridden = ENV_FILTER_OVERRIDDEN.get().copied().unwrap_or(false);
    if settings.diagnostics.log_level == DiagnosticsLogLevel::Off && !env_overridden {
        return;
    }
    log_environment_summary(settings, "open_logs");
    if settings.diagnostics.log_level != DiagnosticsLogLevel::Debug {
        dump_flight_recorder_to_log("open_logs");
    }
}

fn dump_flight_recorder_to_log(trigger: &'static str) {
    let entries = flight_recorder()
        .try_lock()
        .map(|ring| ring.snapshot_tail(FLIGHT_RECORDER_DUMP_LIMIT))
        .unwrap_or_default();
    if entries.is_empty() {
        return;
    }
    tracing::info!(
        target: "oxideterm_flight_recorder_dump",
        trigger,
        count = entries.len(),
        "=== Recent in-memory flight recorder snapshot (begin) ==="
    );
    for entry in &entries {
        tracing::info!(
            target: "oxideterm_flight_recorder_dump",
            "{entry}"
        );
    }
    tracing::info!(
        target: "oxideterm_flight_recorder_dump",
        trigger,
        count = entries.len(),
        "=== Recent in-memory flight recorder snapshot (end) ==="
    );
}

fn log_directory_from_settings_path(settings_path: Option<&Path>) -> PathBuf {
    settings_path
        .and_then(Path::parent)
        .map(|parent| parent.join("logs"))
        .unwrap_or_else(|| PathBuf::from("logs"))
}

pub(crate) fn install_panic_hook(settings: &PersistedSettings, settings_path: Option<&Path>) {
    let log_dir = log_directory_from_settings_path(settings_path);
    let _ = CRASH_LOG_DIR.set(log_dir);
    let _ = CRASH_LOG_WRITE_LOCK.get_or_init(|| Mutex::new(()));
    let enabled = settings.diagnostics.log_level != DiagnosticsLogLevel::Off
        || EnvFilter::try_from_default_env().is_ok();
    LOGGING_ENABLED.store(enabled, Ordering::Release);

    PANIC_HOOK_INSTALLED.get_or_init(|| {
        let previous_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let already_active = IN_PANIC_HOOK.with(|flag| flag.replace(true));
            if !already_active && LOGGING_ENABLED.load(Ordering::Acquire) {
                let _guard = PanicHookReentrancyGuard;
                record_panic_to_logs(info);
            }
            previous_hook(info);
        }));
    });
}

fn panic_payload_message(info: &PanicHookInfo<'_>) -> String {
    if let Some(text) = info.payload().downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = info.payload().downcast_ref::<String>() {
        text.clone()
    } else {
        "<non-string panic payload>".to_owned()
    }
}

fn format_panic_report(
    timestamp: &str,
    thread_name: &str,
    location: &str,
    raw_payload: &str,
    raw_backtrace: &str,
    recent_events: &[String],
) -> String {
    let redacted_payload = oxideterm_audit::redact(raw_payload);
    let redacted_backtrace = oxideterm_audit::redact(raw_backtrace);
    let mut report = format!(
        "=== OxideTerm Panic Report ===\n\
         timestamp: {timestamp}\n\
         version: {}\n\
         target: {}/{}\n\
         dropped_log_lines: {}\n\
         thread: {thread_name}\n\
         location: {location}\n\
         message: {}\n\
         backtrace:\n{}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        dropped_log_lines(),
        redacted_payload.as_str(),
        redacted_backtrace.as_str().trim_end(),
    );
    if !recent_events.is_empty() {
        let _ = writeln!(
            report,
            "recent_flight_recorder_events ({}):",
            recent_events.len()
        );
        for event in recent_events {
            let redacted_event = oxideterm_audit::redact(event);
            let _ = writeln!(report, "  {}", redacted_event.as_str());
        }
    }
    report
}

fn write_panic_report_to_dir(log_dir: &Path, report: &str, max_len: u64) -> io::Result<()> {
    std::fs::create_dir_all(log_dir)?;
    let crash_log_path = log_dir.join(CRASH_LOG_FILE_NAME);
    let lock = CRASH_LOG_WRITE_LOCK.get_or_init(|| Mutex::new(()));
    let _guard = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut writer = SizeLimitedLogWriter::open(&crash_log_path, max_len)?;
    writer.write_all(report.as_bytes())?;
    writer.flush()
}

fn record_panic_to_logs(info: &PanicHookInfo<'_>) {
    let timestamp = chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, false);
    let current_thread = std::thread::current();
    let thread_name = current_thread.name().unwrap_or("<unnamed>");
    let location = info.location().map_or_else(
        || "<unknown>".to_owned(),
        |loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()),
    );
    let raw_payload = panic_payload_message(info);
    let redacted_payload = oxideterm_audit::redact(&raw_payload);
    let raw_backtrace = Backtrace::force_capture().to_string();
    let recent_events = flight_recorder()
        .try_lock()
        .map(|ring| ring.snapshot_tail(FLIGHT_RECORDER_CAPACITY))
        .unwrap_or_default();
    let report = format_panic_report(
        &timestamp,
        thread_name,
        &location,
        &raw_payload,
        &raw_backtrace,
        &recent_events,
    );

    if let Some(log_dir) = CRASH_LOG_DIR.get() {
        let _ = write_panic_report_to_dir(log_dir, &report, MAX_CRASH_LOG_BYTES);
    }

    tracing::error!(
        thread = thread_name,
        location = %location,
        message = %redacted_payload.as_str(),
        "Unhandled Rust panic recorded"
    );
}

fn remove_legacy_daily_logs(log_dir: &Path) -> io::Result<()> {
    for entry in std::fs::read_dir(log_dir)? {
        let entry = entry?;
        if entry.file_type()?.is_file()
            && entry
                .file_name()
                .to_str()
                .is_some_and(is_legacy_daily_log_name)
        {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

fn is_legacy_daily_log_name(file_name: &str) -> bool {
    let Some(date) = file_name.strip_prefix(LEGACY_LOG_FILE_PREFIX) else {
        return false;
    };
    let bytes = date.as_bytes();
    bytes.len() == 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| matches!(index, 4 | 7) || byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new(test_name: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "oxideterm-logging-{test_name}-{}",
                uuid::Uuid::new_v4()
            ));
            std::fs::create_dir_all(&path).expect("create test directory");
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn size_limited_writer_compacts_history_and_replaces_oversized_entries() {
        let directory = TestDirectory::new("bounded-file");
        let log_path = directory.0.join(LOG_FILE_NAME);
        let mut writer = SizeLimitedLogWriter::open(&log_path, 64).expect("open bounded log");

        writer
            .write_all(b"old-entry-one\nold-entry-two\nold-entry-three\n")
            .expect("write old entries");
        writer
            .write_all(b"new-entry-that-must-remain-after-size-compaction\n")
            .expect("write newest entry");
        writer.flush().expect("flush bounded log");

        let contents = std::fs::read_to_string(&log_path).expect("read bounded log");
        assert!(contents.len() <= 64);
        assert!(contents.contains("new-entry-that-must-remain-after-size-compaction"));
        assert!(!contents.contains("old-entry-one"));
        assert_eq!(std::fs::read_dir(&directory.0).unwrap().count(), 1);

        writer.write_all(&[b'x'; 128]).unwrap();
        writer.flush().unwrap();
        let contents = std::fs::read_to_string(log_path).unwrap();
        assert_eq!(contents, "[oversized log entry omitted]\n");
        assert!(contents.len() <= 64);
    }

    #[test]
    fn legacy_cleanup_only_removes_daily_log_files() {
        let directory = TestDirectory::new("legacy-cleanup");
        let legacy_log = directory.0.join("oxideterm-native.2026-07-17");
        let current_log = directory.0.join(LOG_FILE_NAME);
        let unrelated_log = directory.0.join("oxideterm-native.backup");
        std::fs::write(&legacy_log, "legacy").unwrap();
        std::fs::write(&current_log, "current").unwrap();
        std::fs::write(&unrelated_log, "unrelated").unwrap();

        remove_legacy_daily_logs(&directory.0).expect("remove legacy logs");

        assert!(!legacy_log.exists());
        assert!(current_log.exists());
        assert!(unrelated_log.exists());
    }

    #[test]
    fn panic_report_redacts_secrets_and_writes_bounded_crash_log() {
        let directory = TestDirectory::new("panic-report");
        let report = format_panic_report(
            "2026-11-20T21:20:00.000+08:00",
            "tokio-worker",
            "crates/example/src/lib.rs:42:9",
            "dial failed for ssh://alice:super-secret@host.example:22 with password=topsecret",
            "   0: std::panicking::begin_panic",
            &[
                "2026-11-20T21:19:59.500+08:00 DEBUG [main] [ssh_connect{node_id=n1}] oxideterm_ssh: auth failed password=breadcrumb-secret".to_string(),
            ],
        );

        assert!(report.contains("thread: tokio-worker"));
        assert!(report.contains("location: crates/example/src/lib.rs:42:9"));
        assert!(!report.contains("super-secret"));
        assert!(!report.contains("topsecret"));
        assert!(!report.contains("breadcrumb-secret"));
        assert!(report.contains("ssh://alice:[REDACTED]@host.example:22"));
        assert!(report.contains("recent_flight_recorder_events (1):"));
        assert!(report.contains("[ssh_connect{node_id=n1}]"));

        write_panic_report_to_dir(&directory.0, &report, MAX_CRASH_LOG_BYTES)
            .expect("write crash report");
        let crash_path = directory.0.join(CRASH_LOG_FILE_NAME);
        let written = std::fs::read_to_string(&crash_path).expect("read crash report");
        assert_eq!(written, report);
        assert!(written.len() as u64 <= MAX_CRASH_LOG_BYTES);
    }

    #[test]
    fn redacting_log_writer_scrubs_credentials_across_chunked_writes() {
        let mut sink = Vec::new();
        {
            let mut writer = RedactingLogWriter::new(&mut sink);
            writer
                .write_all(b"2026-12-05T19:00:00.000+08:00 WARN dial ssh://alice:chunk-")
                .unwrap();
            writer
                .write_all(b"secret@host.example:22 token=ghp_1234567890abcdef\n")
                .unwrap();
            writer.write_all(b"token=first-secret").unwrap();
            writer
                .write_all(&vec![b'x'; MAX_REDACT_LINE_BYTES])
                .unwrap();
            writer.write_all(b"secret-tail\nnext record\n").unwrap();
            writer.flush().unwrap();
        }
        let written = String::from_utf8(sink).unwrap();
        assert!(written.ends_with("\n[oversized log entry omitted]\nnext record\n"));
        assert!(!written.contains("first-secret"));
        assert!(!written.contains("secret-tail"));
        assert!(!written.contains("chunk-secret"));
        assert!(!written.contains("ghp_1234567890abcdef"));
        assert!(written.contains("ssh://alice:[REDACTED]@host.example:22"));
    }

    #[test]
    fn flight_recorder_ring_bounds_capacity_and_redacts_entries() {
        let mut ring = FlightRecorderRing::new(2);
        ring.push(FlightEntry::prepare("event-1 password=alpha".to_string()));
        ring.push(FlightEntry::prepare("event-2 password=beta".to_string()));
        ring.push(FlightEntry::prepare(
            "event-3 ssh://bob:gamma@db.internal:22".to_string(),
        ));

        let snapshot = ring.snapshot_tail(5);
        assert_eq!(snapshot.len(), 2);
        assert!(snapshot[0].starts_with("event-2 "));
        assert!(!snapshot[0].contains("beta"));
        assert!(snapshot[1].contains("ssh://bob:[REDACTED]@db.internal:22"));
        assert!(!snapshot[1].contains("gamma"));
    }

    #[test]
    fn default_and_debug_filters_parse_cleanly_with_platform_and_runtime_targets() {
        assert_eq!(
            build_log_filter(DiagnosticsLogLevel::Off).to_string(),
            "off"
        );

        let default_directives = build_log_filter(DiagnosticsLogLevel::Standard).to_string();
        assert!(default_directives.contains("oxideterm_ssh=info"));
        assert!(default_directives.contains("oxideterm_terminal=info"));
        assert!(default_directives.contains("oxideterm_remote_desktop=info"));
        assert!(default_directives.contains("oxideterm_plugin_host_api=info"));
        assert!(default_directives.contains("oxideterm_sftp=info"));

        let debug_directives = build_log_filter(DiagnosticsLogLevel::Debug).to_string();
        assert!(debug_directives.contains("oxideterm_gpui_app=debug"));
        assert!(debug_directives.contains("oxideterm_forwarding=debug"));
        assert!(debug_directives.contains("oxideterm_docker=debug"));
        assert!(debug_directives.contains("oxideterm_plugin_wasm_runtime=debug"));
        assert!(debug_directives.contains("russh=info"));
        assert!(debug_directives.contains("gpui=info"));
        assert!(debug_directives.contains("gpui_renderer_wgpu=info"));
        assert!(debug_directives.contains("gpui_platform_windows=info"));
        assert!(!debug_directives.contains(",gpui_pre="));
    }
}
