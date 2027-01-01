use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    env,
    ops::Range,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::Result;
use async_channel::Sender;
use futures::future::{Either, pending, select};
use gpui::{
    App, Bounds, ClipboardItem, Context, EventEmitter, FocusHandle, PathPromptOptions, Pixels,
    Point, SharedString, Subscription, Timer, Window, px,
};
use oxideterm_ssh::SshConnectionHandle;
use oxideterm_terminal::{
    BleConnectionStatus, BleSessionConfig, GraphicsOptions, KittyFileTransmissionControl,
    KittyFileTransmissionPrompt, LocalPtyConfig, SerialControlLine, SerialControlState,
    SerialDisplayMode, SerialLineEnding, SerialRuntimeOptions, SerialSendMode, SerialSessionConfig,
    ShellIntegrationLifecycleState, ShellIntegrationStatus, SshSessionConfig, TelnetSessionConfig,
    TermMode, TerminalCommandMark, TerminalCommandMarkClosedBy, TerminalCommandMarkConfidence,
    TerminalCommandMarkDetectionSource, TerminalCommandMarkEvent,
    TerminalCwdIntegrationLaunchState, TerminalDrainBudget, TerminalDrainReport,
    TerminalEditorApplication, TerminalEditorClipboardOperation, TerminalEditorIntegrationEvent,
    TerminalEvent, TerminalLifecycle, TerminalOutputProcessor, TerminalProcessInfo,
    TerminalProcessProbe, TerminalSearchMatch, TerminalSession, TerminalSessionKind,
    TerminalSnapshot, TmuxSeparator, TmuxSeparatorDirection, TrzszTransferDirection,
    TrzszTransferSelection, serial_list_ports,
};
use oxideterm_trzsz::TrzszState;
use parking_lot::Mutex;
use zeroize::Zeroizing;

use crate::background_cache::BackgroundImageRenderCache;
use crate::command_facts::{
    CommandFactLedger, SharedTerminalCommandHistory, TerminalAiCommandRecord,
    TerminalAutosuggestCandidate, TerminalAutosuggestCommandRecord, TerminalAutosuggestInputState,
    TerminalCommandFact,
};
use crate::privilege_prompt::{
    PrivilegeInputObservation, PrivilegePromptMatch, PrivilegePromptSnapshot,
    PrivilegePromptTracker,
};
use crate::session_log::TerminalSessionLog;
use crate::terminal_ui::*;
use crate::terminal_view::*;
use oxideterm_terminal_recording::{
    TerminalRecorder, TerminalRecordingOptions, TerminalRecordingState, TerminalRecordingStatus,
    TerminalRecordingTheme,
};

mod command_folding;
mod command_inference;
mod command_outline;
mod image_animation;
mod image_cache;
mod ime;
mod interactions;
mod long_line_view;
mod mime;
mod paste;
mod render;
mod scrollbar;
mod timestamp_hover;
mod trigger_interaction;

use timestamp_hover::TerminalTextHover;

use crate::modem_worker::{
    ModemPromptSelection, ModemWorkerEvent, ModemWorkerJob, ModemWorkerProgress,
    format_modem_bytes, run_modem_worker_job,
};
use crate::trzsz_worker::{
    TrzszPromptRequest, TrzszPromptSelection, TrzszWorkerEvent, TrzszWorkerJob,
    run_trzsz_worker_job,
};
use image_cache::ImageRenderCache;
pub use image_cache::TerminalRenderedImage;
pub(crate) use ime::TerminalInputHandler;
use scrollbar::{
    HorizontalScrollbarDrag, HorizontalScrollbarGeometry, ScrollbarDrag, ScrollbarGeometry,
    ScrollbarMotionState,
};

#[derive(Clone, Debug)]
enum TmuxPromptKind {
    RenameSession(u64),
    RenameWindow(u64),
    Command,
}

#[derive(Clone, Debug)]
struct TmuxPromptState {
    kind: TmuxPromptKind,
    value: String,
}

#[derive(Clone, Copy, Debug)]
struct TmuxSeparatorDrag {
    separator: TmuxSeparator,
    last_point: TerminalPoint,
}

pub use oxideterm_gpui_terminal_view::input::{TerminalKeybindings, TerminalShortcut};

pub type SharedTerminalSession = Arc<Mutex<TerminalSession>>;
/// Input interceptors receive the raw bytes plus the owning terminal session
/// id (when the pane is bound to one), so hook handlers can attribute the
/// keystrokes to a concrete session instead of relying on focus heuristics.
pub type TerminalInputInterceptor =
    Arc<dyn Fn(&[u8], Option<&str>) -> TerminalInputInterceptorResult + Send + Sync>;
pub type TerminalInputBroadcaster = Rc<dyn Fn(TerminalBroadcastInputKind, &[u8], &mut App)>;
pub type RoutedInputBroadcaster =
    Rc<dyn Fn(TerminalBroadcastInputKind, &[u8], Option<BroadcastKey<'_>>, &mut App) -> bool>;

/// Only valid during synchronous fan-out. No queued input or pane ownership.
#[derive(Clone, Copy)]
pub struct BroadcastKey<'a> {
    stroke: &'a gpui::Keystroke,
    event: KittyKeyEventType,
    source: gpui::EntityId,
}

impl BroadcastKey<'_> {
    pub fn is_release(self) -> bool {
        self.event == KittyKeyEventType::Release
    }
}
pub type LinePasteBroadcast = Box<dyn FnMut(&[u8], &mut App) -> bool>;
pub type LinePasteBroadcastFactory = Rc<dyn Fn(&mut App) -> LinePasteBroadcast>;
const PRIVILEGE_PROMPT_DEBUG_ENV: &str = "OXIDETERM_PRIVILEGE_DEBUG";
const TERMINAL_ANIMATION_INTERVAL: Duration = Duration::from_millis(16);
const SMOOTH_SCROLL_ANIMATION_DURATION: Duration = Duration::from_millis(165);
const DRAIN_BOOST_POLL_INTERVAL: Duration = Duration::from_millis(8);
const SSH_DRAIN_BOOST_POLL_INTERVAL: Duration = Duration::from_millis(1);
const MAX_UI_TERMINAL_DRAIN_DURATION: Duration = Duration::from_millis(2);
const RECENT_TERMINAL_ACTIVITY_WINDOW: Duration = Duration::from_millis(600);
const TERMINAL_PERFORMANCE_SAMPLE_CAPACITY: usize = 256;
const RECENT_TERMINAL_INPUT_WINDOW: Duration = Duration::from_millis(220);
const ACTIVE_PROCESS_INFO_REFRESH_INTERVAL: Duration = Duration::from_secs(1);
const EDITOR_INTEGRATION_HEARTBEAT_TIMEOUT: Duration = Duration::from_millis(2500);
const EDITOR_CLIPBOARD_REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
const TERMINAL_SEARCH_DEBOUNCE: Duration = Duration::from_millis(24);
const AUTOSUGGEST_OPEN_DELAY: Duration = Duration::from_millis(120);

// Only automatic opening waits. Dropping the pane or changing the draft
// cancels the owned timer without retaining input text in an async task.
enum SuggestionPopup {
    Hidden,
    Pending,
    Waiting { _timer: gpui::Task<()> },
    Ready,
    Open,
}

// ToolbarActionInvoked carries an owned id, so the enum is Clone but not
// Copy; the workspace consumes it by value in one place.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TerminalPaneEvent {
    StandaloneConnected,
    InputActivity,
    LocalHistoryFile(oxideterm_terminal::LocalShellHistoryFile),
    X11ForwardingStatus(oxideterm_ssh::X11ForwardingStatus),
    SshShellFailed(oxideterm_ssh::ConnectionTraceStage),
    Exited {
        exit_code: Option<i32>,
    },
    // Output contents stay pane-owned; consumers only learn that the visible buffer changed.
    OutputActivity,
    // Connection-level Bell notifications highlight background tabs when opted in.
    BellActivity,
    NotificationRequested,
    ProgramActivity,
    // CWD payloads stay pane-owned; Workspace only recomputes the active metadata key.
    CurrentDirectoryChanged,
    CommandCompleted,
    // DEC alternate-screen entry (?1049h / ?47h / ?1047h) signals a full-screen TUI took over.
    AlternateScreenEntered,
    // Recording contents stay pane-owned; consumers only reschedule visible elapsed chrome.
    RecordingStatusChanged,
    // Session log contents and paths stay pane-owned; consumers only refresh log controls.
    SessionLogStatusChanged,
    // Prompt text and credentials stay pane-owned; consumers only recompute the active hint.
    PrivilegePromptStateChanged,
    // The event carries intent only; Workspace resolves any credential in the active scope.
    PrivilegePromptSubmitRequested,
    LoginCredentialRequested(uuid::Uuid),
    // The requested action remains pane-owned until the active Workspace consumes it.
    ContextActionRequested,
    // Match payloads remain pane-owned; Workspace drains them using the source pane identity.
    TriggerMatchesAvailable,
    TriggerInteractionRequested,
    // Dropped OS paths stay pane-owned until Workspace routes them to SFTP.
    ExternalPathsDropped,
    // Clipboard image payloads stay pane-owned until Workspace uploads them via SFTP.
    ClipboardImagePasted,
    // Search completion is asynchronous; Workspace reads the latest pane-owned status.
    SearchStatusChanged,
    // The pane retains the hovered value; Workspace owns tooltip timing and placement.
    HoverTooltipChanged,
    // Persistence stays workspace-owned because panes do not own saved connection profiles.
    SerialRuntimeOptionsChanged {
        options: SerialRuntimeOptions,
    },
    TelnetLineEndingsChanged {
        input: Option<SerialLineEnding>,
        output: Option<SerialLineEnding>,
    },
    // The pane only reports toolbar chips by id; the embedder owns their
    // semantics, state, and fan-out back to every open pane.
    ToolbarActionInvoked {
        id: SharedString,
    },
    // Quick commands requiring parameters, runtime tokens, or multi-line editing
    // route back to the workspace so dialogs and safety policies stay centralized.
    QuickCommandRequested(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TerminalClipboardImage {
    pub extension: &'static str,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalBroadcastInputKind {
    Protocol,
    Text,
    Paste,
    PasteLine,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalWorkingDirectorySource {
    ShellIntegration,
    SessionDefault,
    VisibleCommand,
    ConfirmedCommand,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DirectorySyncStatus {
    Ready,
    Busy,
    PromptUnknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalCwdShellIntegrationStatus {
    NotAttempted,
    Installing,
    Active,
    Failed,
    Disabled,
}

#[derive(Clone, Copy)]
struct ActiveTerminalEditorIntegration {
    state: TerminalEditorIntegrationEvent,
    last_seen: Instant,
}

#[derive(Clone, Copy)]
struct PendingTerminalEditorClipboard {
    application: TerminalEditorApplication,
    operation: TerminalEditorClipboardOperation,
    requested_at: Instant,
}

fn editor_integration_is_usable(
    free_type_mode: bool,
    terminal_mode: TermMode,
    integration: TerminalEditorIntegrationEvent,
    heartbeat_age: Duration,
    foreground_command: Option<&str>,
) -> bool {
    free_type_mode
        && terminal_mode.contains(TermMode::ALT_SCREEN)
        && integration.active
        && heartbeat_age <= EDITOR_INTEGRATION_HEARTBEAT_TIMEOUT
        && foreground_command
            .is_none_or(|command| integration.application.matches_process_command(command))
}

fn initial_cwd_shell_integration_status(
    enabled: bool,
    session_kind: TerminalSessionKind,
    launch_state: TerminalCwdIntegrationLaunchState,
) -> TerminalCwdShellIntegrationStatus {
    if !enabled {
        return TerminalCwdShellIntegrationStatus::Disabled;
    }
    if session_kind != TerminalSessionKind::LocalPty {
        return TerminalCwdShellIntegrationStatus::NotAttempted;
    }
    match launch_state {
        TerminalCwdIntegrationLaunchState::Prepared => {
            TerminalCwdShellIntegrationStatus::Installing
        }
        TerminalCwdIntegrationLaunchState::Unavailable => TerminalCwdShellIntegrationStatus::Failed,
        TerminalCwdIntegrationLaunchState::NotRequested => {
            TerminalCwdShellIntegrationStatus::NotAttempted
        }
    }
}

fn log_privilege_prompt_terminal_pane(args: std::fmt::Arguments<'_>) {
    if env::var_os(PRIVILEGE_PROMPT_DEBUG_ENV).is_some() {
        eprintln!("[oxideterm:privilege] {args}");
    }
}

fn privilege_input_observation_name(observation: PrivilegeInputObservation) -> &'static str {
    match observation {
        PrivilegeInputObservation::Normal => "normal",
        PrivilegeInputObservation::SecretEntry => "secret-entry",
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerminalCursorAnchor {
    pub x: f32,
    pub y: f32,
    pub line_height: f32,
    pub char_width: f32,
    pub container_width: f32,
    pub container_height: f32,
}

pub enum TerminalInputInterceptorResult {
    Continue(Vec<u8>),
    Suppress,
    /// Plugin-requested local display: `echo` renders on the pane screen only
    /// (never forwarded to the session, never recorded), while `send`, when
    /// present, is still written to the session transport afterwards.
    LocalEcho {
        echo: Vec<u8>,
        send: Option<Vec<u8>>,
    },
}

// Only a plugin can replace the caller's buffer. Keep replacements protected
// through dispatch and observation, including early returns after a hook.
enum InterceptedInput<'a> {
    Original(&'a [u8]),
    Plugin(Zeroizing<Vec<u8>>),
}

impl std::ops::Deref for InterceptedInput<'_> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match self {
            Self::Original(bytes) => bytes,
            Self::Plugin(bytes) => bytes,
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TerminalSearchStatus {
    pub query: Option<String>,
    pub active_match: Option<usize>,
    pub match_count: usize,
    pub invalid_regex: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TerminalSerialStatus {
    pub config: SerialSessionConfig,
    pub lifecycle: TerminalLifecycle,
    pub control_state: SerialControlState,
    pub runtime_options: SerialRuntimeOptions,
    pub port_available: Option<bool>,
    pub can_reconnect: bool,
}

#[derive(Clone, Debug)]
pub struct TerminalBleStatus {
    pub config: BleSessionConfig,
    pub lifecycle: TerminalLifecycle,
    pub connection_status: BleConnectionStatus,
    pub runtime_options: SerialRuntimeOptions,
    /// ATT MTU negotiated at runtime; `None` before the first worker event.
    pub negotiated_mtu: Option<u16>,
}

/// A serial operation requested by another application-owned surface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalSerialAction {
    RefreshPortPresence,
    SendBreak,
    SetDataTerminalReady(bool),
    SetRequestToSend(bool),
    SetLocalEcho(bool),
    SetLineEnding(SerialLineEnding),
    SetOutputLineEnding(SerialLineEnding),
    SetDisplayMode(SerialDisplayMode),
    SetSendMode(SerialSendMode),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Actions that must execute through the entity owning the live Telnet session.
pub enum TerminalTelnetAction {
    SendControl(oxideterm_terminal::TelnetControlCommand),
}

#[derive(Clone, Copy, Debug, Default)]
struct TerminalEventEffect {
    needs_notify: bool,
}

impl TerminalEventEffect {
    fn notify() -> Self {
        Self { needs_notify: true }
    }

    fn combine(&mut self, effect: Self) {
        self.needs_notify |= effect.needs_notify;
    }
}

fn terminal_maintenance_interval(
    startup_pending: bool,
    drain_budget_exhausted: bool,
    drain_boost_interval: Duration,
    smooth_scroll_active: bool,
    cursor_blink_remaining: Option<Duration>,
    process_refresh_remaining: Option<Duration>,
    pending_cwd_remaining: Option<Duration>,
    editor_expiry_remaining: Option<Duration>,
    pending_output_flush_delay: Option<Duration>,
) -> Option<Duration> {
    if drain_budget_exhausted {
        return Some(drain_boost_interval);
    }
    [
        startup_pending.then_some(TERMINAL_ANIMATION_INTERVAL),
        // Active visible frames are driven on VSync via window.request_animation_frame();
        // keep only a coarse deadline so hidden panes expire cleanly.
        smooth_scroll_active.then_some(SMOOTH_SCROLL_ANIMATION_DURATION),
        cursor_blink_remaining,
        process_refresh_remaining,
        pending_cwd_remaining,
        editor_expiry_remaining,
        pending_output_flush_delay,
    ]
    .into_iter()
    .flatten()
    .min()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TerminalSchedulerWake {
    BackendActivity,
    BackendClosed,
    PaneActivity,
    PaneClosed,
    Maintenance,
}

fn background_drain(kind: TerminalSessionKind) -> bool {
    matches!(
        kind,
        TerminalSessionKind::Serial
            | TerminalSessionKind::Ble
            | TerminalSessionKind::Telnet
            | TerminalSessionKind::Mosh
            | TerminalSessionKind::ContainerExec
            | TerminalSessionKind::Et
            | TerminalSessionKind::SftpConsole
    )
}

fn terminal_output_coalescing_delay(
    kind: TerminalSessionKind,
    wake: TerminalSchedulerWake,
    since_last_tick: Duration,
) -> Duration {
    if kind == TerminalSessionKind::Serial && wake == TerminalSchedulerWake::BackendActivity {
        TERMINAL_ANIMATION_INTERVAL.saturating_sub(since_last_tick)
    } else {
        Duration::ZERO
    }
}

fn viewport_needs_live_output_restore(
    display_offset: usize,
    smooth_scroll_offset_px: Pixels,
    smooth_scroll_animation_active: bool,
) -> bool {
    display_offset > 0
        || f32::from(smooth_scroll_offset_px).abs() > f32::EPSILON
        || smooth_scroll_animation_active
}

fn populate_default_session_log_context(
    context: &mut crate::session_log::TerminalSessionLogContext,
    session_kind: TerminalSessionKind,
) {
    let protocol = match session_kind {
        TerminalSessionKind::LocalPty => "local",
        TerminalSessionKind::SshPty => "ssh",
        TerminalSessionKind::Telnet => "telnet",
        TerminalSessionKind::Mosh => "mosh",
        TerminalSessionKind::Et => "et",
        TerminalSessionKind::Serial => "serial",
        TerminalSessionKind::Ble => "ble",
        TerminalSessionKind::ContainerExec => "container",
        TerminalSessionKind::SftpConsole => "sftp_console",
    };
    if context.protocol.is_empty() {
        context.protocol = protocol.to_string();
    }
    if context.session.is_empty() {
        context.session = protocol.to_string();
    }
    if context.host.is_empty() {
        context.host = if session_kind == TerminalSessionKind::LocalPty {
            "localhost".to_string()
        } else {
            "unknown".to_string()
        };
    }
    if context.username.is_empty() {
        // Environment-derived identity is metadata only and never includes authentication input.
        context.username = if session_kind == TerminalSessionKind::LocalPty {
            env::var("USER")
                .or_else(|_| env::var("USERNAME"))
                .unwrap_or_else(|_| "unknown".to_string())
        } else {
            "unknown".to_string()
        };
    }
}

fn terminal_latency_percentiles(samples: &VecDeque<u64>) -> (u64, u64, u64) {
    if samples.is_empty() {
        return (0, 0, 0);
    }
    let mut storage = [0; TERMINAL_PERFORMANCE_SAMPLE_CAPACITY];
    let sorted = &mut storage[..samples.len()];
    let (front, back) = samples.as_slices();
    sorted[..front.len()].copy_from_slice(front);
    sorted[front.len()..].copy_from_slice(back);
    sorted.sort_unstable();
    let percentile = |numerator: usize| {
        let rank = (sorted.len() * numerator).div_ceil(100).max(1);
        sorted[rank.saturating_sub(1).min(sorted.len() - 1)]
    };
    (percentile(50), percentile(95), percentile(99))
}

struct TerminalThemeTransition {
    from: TerminalUiTheme,
    to: TerminalUiTheme,
    started_at: Instant,
    duration: Duration,
}

#[derive(Clone, Copy)]
enum LeftMouseGesture {
    Application { modifiers: gpui::Modifiers },
    LocalSelection,
}

#[derive(Default)]
struct PaneShell {
    facts: crate::command_facts::PaneFacts,
    command_marks: Vec<TerminalCommandMark>,
    command_mark_id_aliases: HashMap<String, String>,
    mark_window: CommandMarkWindow,
    command_folding: command_folding::CommandFolding,
    command_reflow_pending: bool,
    selected_command_mark_id: Option<String>,
    hovered_command_mark_id: Option<String>,
    ai_command_prompt: Option<AiCommandPrompt>,
    cwd: Option<String>,
    cwd_host: Option<String>,
    cwd_source: Option<TerminalWorkingDirectorySource>,
    pending_cwd: Option<PendingTerminalCwd>,
    shell_properties: HashMap<String, Zeroizing<String>>,
    input_tracker: TerminalInputTracker,
    autosuggest_prompt_active: bool,
    autosuggest_input_start: Option<oxideterm_terminal::TerminalCommandPosition>,
    last_shell_prompt_start_line: Option<usize>,
    status: Option<ShellIntegrationStatus>,
    cwd_status: Option<TerminalCwdShellIntegrationStatus>,
}

pub struct TerminalPane {
    mux_focus: u64,
    mux_shells: HashMap<u64, PaneShell>,
    terminal: Arc<Mutex<TerminalSession>>,
    // The backend kind is immutable for the pane's full lifetime.
    session_kind: TerminalSessionKind,
    serial_session_config: Option<SerialSessionConfig>,
    ble_session_config: Option<BleSessionConfig>,
    serial_port_available: Option<bool>,
    serial_presence_scan: Option<gpui::Task<()>>,
    control_bar_expanded: bool,
    focus_handle: FocusHandle,
    recording_playback: bool,
    cast_grid: bool,
    preference_overrides: TerminalUiPreferenceOverrides,
    // The pane owns only its live-session highlight choice. Saved connection
    // defaults remain connection-store data and never affect node ownership.
    session_highlight_override: Option<TerminalHighlightRuleSetOverride>,
    // This optional override belongs only to the pane and never mutates the
    // application setting or the lifetime of its backing terminal session.
    session_semantic_coloring_override: Option<bool>,
    // Temporary per-pane encoding override. Survives global preference pushes
    // without mutating application defaults or saved connection profiles.
    session_encoding_override: Option<oxideterm_terminal::TerminalEncoding>,
    // Temporary per-pane local emulation override. Applies immediately without
    // clearing screen contents or mutating saved connection profiles.
    session_emulation_override: Option<oxideterm_terminal::TerminalEmulationMode>,
    // Temporary per-pane TERM override applied when the session reconnects or reopens.
    session_term_type_override: Option<Option<String>>,
    term_type_override_pending_reconnect: bool,
    encoding_hint: Option<oxideterm_terminal::EncodingHint>,
    encoding_hint_dismissed: bool,
    // Command-derived query highlighting is session-only and never becomes a
    // persisted keyword rule or shared backend state.
    command_context_highlighting_enabled: bool,
    session_selection_highlighting_override: Option<bool>,
    selection_highlight_cache: Option<SelectionHighlightCache>,
    preferences: TerminalUiPreferences,
    sheet_corners: oxideterm_gpui_terminal_view::surface::TerminalSheetCorners,
    native_backdrop: bool,
    settings: TerminalUiSettings,
    theme: TerminalUiTheme,
    theme_transition: Option<TerminalThemeTransition>,
    theme_dilation_settle_row: Option<usize>,
    cursor_trail: Rc<RefCell<crate::cursor_trail::CursorTrailState>>,
    snapshot: TerminalSnapshot,
    render_mode: TermMode,
    render_transport: render::RenderTransport,
    render_retry: std::cell::Cell<bool>,
    snapshot_dirty: bool,
    render_cache_visible: bool,
    snapshot_deferred_since: Option<Instant>,
    snapshot_generation: u64,
    context_tail: std::cell::RefCell<(u64, zeroize::Zeroizing<String>)>,
    next_snapshot_line_id: u64,
    terminal_timestamps_enabled: bool,
    terminal_line_numbers_enabled: bool,
    // Visual-only metadata keyed by stable snapshot line identity; never write this
    // into the PTY buffer, copied text, or search/indexed terminal content.
    row_timestamps: TerminalRowTimestampStore,
    awaiting_transport: bool,
    visible_timestamps: Option<(u64, Arc<TerminalRowTimestampStore>)>,
    metrics: TerminalMetrics,
    metrics_dirty: bool,
    metrics_scale_factor_bits: u32,
    selection: Option<TerminalSelection>,
    paste_editor: Option<paste::PasteEditor>,
    line_paste_task: Option<gpui::Task<()>>,
    line_paste_submitted: usize,
    // The pane observes only its session's capability and never stores the sandbox path.
    kitty_file_transmission: Option<KittyFileTransmissionControl>,
    kitty_file_transmission_prompt: Option<KittyFileTransmissionPrompt>,
    // Control-mode prompts stay pane-owned so text never reaches the hosted shell.
    tmux_prompt: Option<TmuxPromptState>,
    dismissed_tmux_message_generation: u64,
    context_menu: Option<TerminalContextMenu>,
    context_menu_presence: oxideterm_gpui_ui::motion::ExitPresence,
    context_action_requested: Option<TerminalContextAction>,
    archive_path_requested: Option<Zeroizing<String>>,
    plugin_text_actions: Vec<TerminalPluginTextAction>,
    // Embedder-pushed toolbar chips (e.g. plugin surfaces). Pane-owned render
    // state outside the preferences snapshot: a wholesale preference push
    // (theme or language refresh) must not clear them.
    toolbar_actions: Vec<TerminalToolbarActionSpec>,
    pending_plugin_text: Option<(TerminalPluginTextAction, zeroize::Zeroizing<String>)>,
    pending_trigger_matches: VecDeque<oxideterm_terminal_triggers::TriggerMatched>,
    plugin_input_interceptor: Option<TerminalInputInterceptor>,
    // Owning terminal session id, stamped by the workspace at pane
    // registration; interceptors use it to attribute input to a session.
    plugin_session_id: Option<String>,
    reported_keys: ReportedKeys,
    input_broadcaster: Option<RoutedInputBroadcaster>,
    line_paste_broadcast_factory: Option<LinePasteBroadcastFactory>,
    #[cfg(test)]
    test_accepts_input: bool,
    input_locked: bool,
    shell_ide_preparing: bool,
    shell_ide_progress: Option<(String, Option<f32>)>,
    marked_text: Option<Arc<TerminalPreedit>>,
    /// IME caret inside `marked_text`, in UTF-16 units; only read while composing.
    marked_text_caret_utf16: Option<usize>,
    privilege_prompt_inline_hint: Option<String>,
    login_notice: Option<Box<oxideterm_terminal::login::Notice>>,
    privilege_prompt_submit_requested: bool,
    search_query: Option<String>,
    search_options: oxideterm_terminal::TerminalSearchOptions,
    search_pattern: Option<Arc<oxideterm_terminal::TerminalSearchQuery>>,
    search_invalid_regex: bool,
    terminal_content_revision: u64,
    search_cache: Option<TerminalSearchCache>,
    search_generation: Arc<AtomicU64>,
    search_task: Option<gpui::Task<()>>,
    selected_search_match: Option<usize>,
    search_navigation_needs_viewport_anchor: bool,
    pending_search_reveal: Option<SearchReveal>,
    hovered_link: Option<TerminalLinkRange>,
    hovered_privacy_cell: Option<(usize, usize)>,
    timestamp_hover: Option<TerminalTextHover>,
    archive_hover: Option<TerminalTextHover>,
    interactive_trigger_rules: Option<Arc<oxideterm_terminal_triggers::CompiledTriggerSet>>,
    trigger_line: std::cell::RefCell<Option<trigger_interaction::CachedLine>>,
    interactive_trigger_hover: Option<trigger_interaction::TriggerHover>,
    trigger_interaction_requested:
        Option<(oxideterm_terminal_triggers::TriggerMatched, Option<usize>)>,
    hovered_command_mark_id: Option<String>,
    command_folding: command_folding::CommandFolding,
    long_line_view: long_line_view::LongLineViewState,
    command_reflow_pending: bool,
    selecting: bool,
    free_type_drag: Option<FreeTypeDragState>,
    last_mouse_report_point: Option<TerminalPoint>,
    left_mouse_gesture: Option<LeftMouseGesture>,
    tracked_right_application_modifiers: Option<gpui::Modifiers>,
    mouse_paste_button: Option<gpui::MouseButton>,
    title: SharedString,
    pub program_activity: oxideterm_terminal::signals::Activity,
    mime_grant: Option<mime::Grant>,
    mime_sender: Option<mime::Sender>,
    cwd: Option<String>,
    cwd_source: Option<TerminalWorkingDirectorySource>,
    pending_cwd: Option<PendingTerminalCwd>,
    cwd_host: Option<String>,
    cwd_shell_integration_status: TerminalCwdShellIntegrationStatus,
    shell_integration_status: ShellIntegrationStatus,
    shell_properties: std::collections::HashMap<String, Zeroizing<String>>,
    editor_integration: Option<ActiveTerminalEditorIntegration>,
    pending_editor_clipboard: Option<PendingTerminalEditorClipboard>,
    command_marks: Vec<TerminalCommandMark>,
    mark_window: CommandMarkWindow,
    command_marks_render_cache: Arc<[CommandMarkAnnotation]>,
    command_marks_render_cache_dirty: bool,
    selected_command_mark_id: Option<String>,
    command_outline_open: bool,
    command_outline_rail_hovered: bool,
    command_outline_popover_hovered: bool,
    command_outline_filter: oxideterm_terminal_tools::outline::OutlineFilter,
    command_outline_hover_generation: u64,
    command_outline_scroll: gpui::ScrollHandle,
    command_mark_id_aliases: HashMap<String, String>,
    input_tracker: TerminalInputTracker,
    command_history: SharedTerminalCommandHistory,
    quick_commands: Arc<[crate::command_facts::TerminalQuickCommandSuggestion]>,
    // Shell integration opens this boundary at a prompt and command submission closes it.
    autosuggest_prompt_active: bool,
    autosuggest_input_start: Option<oxideterm_terminal::TerminalCommandPosition>,
    last_shell_prompt_start_line: Option<usize>,
    autosuggest_selected_index: Option<usize>,
    autosuggest_scroll: gpui::ScrollHandle,
    autosuggest_dismissed_query: Option<String>,
    suggestion_popup: SuggestionPopup,
    suggestion_cache: crate::command_facts::SuggestionCache,
    privilege_prompt_tracker: PrivilegePromptTracker,
    privilege_prompt_expiry_generation: u64,
    privilege_prompt_expiry_task: Option<gpui::Task<()>>,
    command_fact_ledger: CommandFactLedger,
    broadcast_parent_id: Option<String>,
    last_broadcast_mark_id: Option<String>,
    ai_command_prompt: Option<AiCommandPrompt>,
    recorder: Option<TerminalRecorder>,
    session_log: Option<TerminalSessionLog>,
    session_log_selection_pending: bool,
    last_session_log_path: Option<std::path::PathBuf>,
    bell_flash_started_at: Option<Instant>,
    bell_flash_generation: u64,
    terminal_exited: bool,
    last_alt_screen: bool,
    crt_power_off_started_at: Option<Instant>,
    ssh_reconnect_state: SshReconnectState,
    discovery_reopen_label: Option<String>,
    scroll_input_remainder_px: Pixels,
    smooth_scroll_offset_px: Pixels,
    smooth_scroll_animation: Option<SmoothScrollAnimation>,
    smooth_scroll_snapshot_cache: Option<SmoothScrollSnapshotCache>,
    scrollbar_drag: Option<ScrollbarDrag>,
    scrollbar_visible: bool,
    scrollbar_hovered: bool,
    scrollbar_motion: ScrollbarMotionState,
    scrollbar_hide_deadline: Option<Instant>,
    scrollbar_hide_task: Option<gpui::Task<()>>,
    // Horizontal panning never changes the backing PTY grid or remote window size.
    horizontal_scroll_offset_px: Pixels,
    horizontal_scrollbar_drag: Option<HorizontalScrollbarDrag>,
    tmux_separator_drag: Option<TmuxSeparatorDrag>,
    pending_tmux_mouse: std::collections::VecDeque<interactions::DeferredTmuxMouse>,
    tmux_selection_pending: bool,
    completed_tmux_selection: Option<bool>,
    selection_autoscroll_position: Option<Point<Pixels>>,
    selection_autoscroll_scheduled: bool,
    copy_on_select_generation: u64,
    focused: bool,
    window_active: bool,
    window_visible: bool,
    cursor_visible: bool,
    cursor_layer: Option<gpui::PaintVisibility>,
    cursor_blink_terminal_enabled: bool,
    last_cursor_blink: Instant,
    last_terminal_input: Instant,
    last_transport_warning: Option<Instant>,
    last_terminal_activity: Instant,
    terminal_output_generation: u64,
    /// Paths dropped from the OS onto an SSH pane. The workspace drains this
    /// after `ExternalPathsDropped` so the terminal crate never owns SFTP policy.
    dropped_external_paths: Vec<std::path::PathBuf>,
    /// Clipboard image pasted into an SSH pane. The workspace drains this after
    /// `ClipboardImagePasted` so the terminal crate never owns SFTP policy.
    pending_clipboard_image: Option<TerminalClipboardImage>,
    ssh_reconnect_generation: u64,
    last_drain_budget_exhausted: bool,
    scheduler_wake_sender: Sender<()>,
    process_info_refresh_in_flight: bool,
    last_process_info_refresh_requested: Instant,
    render_stats: TerminalRenderStats,
    performance_overlay_expanded: bool,
    memory_stats_dirty: bool,
    last_memory_sample_at: Option<Instant>,
    #[cfg(feature = "bench")]
    benchmark_performance_metrics_enabled: bool,
    #[cfg(feature = "bench")]
    benchmark_backend_snapshot_micros: u64,
    #[cfg(feature = "bench")]
    benchmark_snapshot_state_micros: u64,
    render_stats_window_start: Instant,
    render_stats_window_writes: usize,
    drain_duration_samples_micros: VecDeque<u64>,
    input_latency_samples_micros: VecDeque<u64>,
    last_latency_sampled_input: Option<Instant>,
    image_cache: ImageRenderCache,
    layout_cache: Rc<std::cell::RefCell<TerminalLayoutCache>>,
    background_image_cache: BackgroundImageRenderCache,
    background_image_completion: Option<gpui::Task<()>>,
    bounds: Option<Bounds<Pixels>>,
    viewport_scale_factor_bits: Option<u32>,
    viewport_gutter_cells: usize,
    last_pty_resize: Option<(usize, usize, u16, u16)>,
    last_pixel_area: Option<(u32, u32)>,
    pending_pty_resize: Option<(usize, usize, u16, u16)>,
    pty_resize_generation: u64,
    pty_resize_task: Option<gpui::Task<()>>,
    trzsz_state: Arc<TrzszState>,
    trzsz_owner_id: String,
    trzsz_audit_connection_lost: Arc<std::sync::atomic::AtomicBool>,
    modem_audit_connection_lost: Arc<std::sync::atomic::AtomicBool>,
    trzsz_audit_operation_id: Option<String>,
    modem_audit_operation_id: Option<String>,
    trzsz_prompt_active: bool,
    trzsz_connection_lost: bool,
    modem_prompt_active: bool,
    modem_connection_lost: bool,
    modem_transfer_generation: u64,
    modem_progress: Option<ModemProgressState>,
    modem_transfer: Option<oxideterm_modem_transfer::ModemTransfer>,
    modem_worker_running: bool,
    drop_fallback_prompt: Option<DropFallbackPrompt>,
    pending_drop_upload: Option<PendingDropUpload>,
    drop_upload_generation: u64,
    drop_upload_timeout_task: Option<gpui::Task<()>>,
    observed_window: gpui::WindowId,
    window_subscriptions: [Subscription; 4],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TerminalContextSubmenu {
    CopyEdit,
    Commands,
    SessionView,
}

#[derive(Clone, Debug)]
pub(crate) struct TerminalContextMenu {
    pub x: f32,
    pub y: f32,
    pub command_copy: bool,
    pub serial_transfer_menu: bool,
    pub encoding_menu: bool,
    pub trigger: Option<trigger_interaction::TriggerMenu>,
    pub link: Option<TerminalLinkRange>,
    pub target: TerminalPoint,
    pub has_selection: bool,
    pub reference_line: usize,
    pub command_mark_id: Option<String>,
    pub has_previous_command: bool,
    pub has_next_command: bool,
    pub active_submenu: Option<TerminalContextSubmenu>,
}

#[derive(Clone, Debug)]
pub(crate) struct FreeTypeDragState {
    pub start_position: Point<Pixels>,
    pub text: String,
    pub source_selection: Option<TerminalSelection>,
    pub action: FreeTypeDragAction,
    pub active: bool,
}

/// Describes the remote editing intent chosen for a Free Type drag.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FreeTypeDragAction {
    MoveSelection,
    CopySelection,
    ReplaceCommand,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalContextAction {
    ConvertToShellIde,
    Reconnect,
    PluginTextTool,
    SendSelectionToAi,
    FillCommandBarFromSelection,
    OpenSearch,
    OpenSessionTriggers,
    ToggleCommandBar,
    SaveOutputToFile,
    PreviewArchiveCommand,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SshReconnectState {
    Idle,
    WaitingForConnection,
    StartingShell,
}

#[derive(Clone, PartialEq)]
pub struct TerminalPluginTextAction {
    pub plugin_id: String,
    pub tab_id: String,
    pub control_id: String,
    pub label: String,
}

#[derive(Clone, Debug)]
pub(crate) struct ModemProgressState {
    pub file_name: Option<String>,
    pub transferred_text: String,
    pub total_text: Option<String>,
    pub percent: Option<f32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TerminalCommandNavigationDirection {
    Previous,
    Next,
}

#[derive(Clone, Debug)]
struct PendingTerminalCwd {
    path: String,
    command: String,
    created_at: Instant,
}

pub use oxideterm_gpui_terminal_view::timestamps::{
    TerminalRowTimestamp, TerminalRowTimestampStore,
};
use oxideterm_gpui_terminal_view::timestamps::{
    record_timestampable_rows, trim_row_timestamp_history,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum SearchReveal {
    Nearest,
    Selected,
}

#[derive(Clone)]
struct TerminalSearchCache {
    query: String,
    // Explicit advanced searches remain navigable as output arrives.
    content_revision: Option<u64>,
    matches: Arc<[oxideterm_terminal::TerminalSearchMatch]>,
}

struct SelectionHighlightCache {
    selection: TerminalSelection,
    query: Option<Arc<Zeroizing<String>>>,
}

struct SmoothScrollSnapshotCache {
    source_generation: u64,
    display_offset: usize,
    rows: usize,
    snapshot: TerminalSnapshot,
}

#[derive(Clone, Copy)]
struct SmoothScrollAnimation {
    started_at: Instant,
    start_offset_px: Pixels,
}

impl SmoothScrollAnimation {
    fn offset_at(self, now: Instant) -> (Pixels, bool) {
        let elapsed = now.saturating_duration_since(self.started_at);
        if elapsed >= SMOOTH_SCROLL_ANIMATION_DURATION {
            return (px(0.0), false);
        }
        let progress = elapsed.as_secs_f32() / SMOOTH_SCROLL_ANIMATION_DURATION.as_secs_f32();
        let remaining = 1.0 - progress.clamp(0.0, 1.0);
        // Ease out toward the target so delayed frames catch up without extending the animation.
        let offset = f32::from(self.start_offset_px) * remaining * remaining * remaining;
        (px(offset), true)
    }
}

impl TerminalSearchCache {
    fn is_current(&self, query: &str, content_revision: u64) -> bool {
        self.query == query
            && self
                .content_revision
                .is_none_or(|rev| rev == content_revision)
    }
}

const PTY_RESIZE_DEBOUNCE: Duration = Duration::from_millis(100);
const THEME_DILATION_SETTLE_ROWS_PER_FRAME: usize = 8;
const PENDING_CWD_TIMEOUT: Duration = Duration::from_secs(8);
const MAX_COMMAND_MARKS_PER_PANE: usize = 2000;
const COMMAND_MARK_DEDUP_WINDOW_MS: u64 = 2000;
const COMMAND_MARK_DEDUP_LINE_DISTANCE: usize = 2;
static NEXT_TRZSZ_OWNER_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_COMMAND_MARK_ID: AtomicU64 = AtomicU64::new(1);

fn command_mark_ui_available(enabled: bool, mode: TermMode) -> bool {
    // Command marks describe normal-screen scrollback. A full-screen application or terminal
    // mouse protocol owns the active grid, so stale shell ranges must not remain interactive.
    enabled && !mode.contains(TermMode::ALT_SCREEN) && !mode.intersects(TermMode::MOUSE_MODE)
}

fn privilege_prompt_input_tracking_available(mode: TermMode) -> bool {
    // Full-screen applications own input; their navigation is not shell history.
    !mode.contains(TermMode::ALT_SCREEN)
}

fn shell_history_input_mode(mode: TermMode) -> bool {
    !mode.intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE | TermMode::FOCUS_IN_OUT)
}

fn ssh_history_secret_prompt(prompt: &str) -> bool {
    let prompt = Zeroizing::new(prompt.trim_end().to_ascii_lowercase());
    oxideterm_terminal::detect_terminal_privilege_prompt(&prompt).is_some()
        || prompt
            .split(|ch: char| !ch.is_alphanumeric())
            .any(|word| matches!(word, "password" | "passphrase" | "pin" | "otp" | "totp"))
        || prompt.contains("verification code")
        || prompt.contains("one-time code")
}

fn ssh_history_input_echoed(snapshot: &TerminalSnapshot, input: &str) -> bool {
    if snapshot.display_offset != 0 || input.is_empty() || input.starts_with([' ', '\t']) {
        return false;
    }
    let Some(row) = snapshot.lines.get(snapshot.cursor_row) else {
        return false;
    };
    if !row.active_input {
        return false;
    }
    let mut first = snapshot.cursor_row;
    while first > 0 && snapshot.lines[first - 1].wrapped {
        first -= 1;
    }
    let mut line = Zeroizing::new(String::new());
    for (index, row) in snapshot.lines[first..=snapshot.cursor_row]
        .iter()
        .enumerate()
    {
        let mut end = row.cells.len();
        if first + index == snapshot.cursor_row {
            end = snapshot.cursor_col.min(end);
            // With a pending wrap the cursor stays on the last printed cell.
            if end + 1 == row.cells.len() && row.cells[end].ch != ' ' {
                end += 1;
            }
        }
        let mut column = 0;
        while column < end {
            let cell = &row.cells[column];
            line.push(cell.ch);
            line.push_str(cell.zerowidth());
            column += if cell.wide { 2 } else { 1 };
        }
    }
    let Some(prompt) = line.strip_suffix(input) else {
        return false;
    };
    if ssh_history_secret_prompt(prompt) {
        return false;
    }
    // Some challenges place the answer on a line of its own.
    !prompt.trim().is_empty()
        || first == 0
        || !ssh_history_secret_prompt(&Zeroizing::new(snapshot.lines[first - 1].text()))
}

fn take_snapshot_line_id(next_line_id: &mut u64) -> u64 {
    let line_id = (*next_line_id).max(1);
    *next_line_id = line_id.wrapping_add(1).max(1);
    line_id
}

fn assign_initial_snapshot_line_ids(snapshot: &mut TerminalSnapshot, next_line_id: &mut u64) {
    for row in &mut snapshot.lines {
        row.line_id = take_snapshot_line_id(next_line_id);
    }
}

fn reconcile_snapshot_line_ids_from_sources(
    snapshot: &mut TerminalSnapshot,
    previous_sources: &[&TerminalSnapshot],
    next_line_id: &mut u64,
) {
    let Some(missing) = snapshot.lines.iter().position(|row| row.line_id == 0) else {
        return;
    };
    // A one-row scroll normally exposes just the last row. Resolve that
    // single identity without building two viewport maps and a used-ID set.
    if let [previous] = previous_sources
        && snapshot.lines[missing + 1..]
            .iter()
            .all(|row| row.line_id != 0)
    {
        let next = &snapshot.lines[missing];
        let moved = (next.source_id != 0)
            .then(|| {
                previous
                    .lines
                    .iter()
                    .rev()
                    .find(|old| old.line_id != 0 && old.source_id == next.source_id)
            })
            .flatten()
            .filter(|old| old.absolute_line > next.absolute_line);
        let inherited = moved
            .or_else(|| {
                previous
                    .lines
                    .iter()
                    .rev()
                    .find(|old| old.line_id != 0 && old.absolute_line == next.absolute_line)
                    .filter(|old| old.source_id == next.source_id)
            })
            .map(|old| old.line_id)
            .filter(|id| !snapshot.lines.iter().any(|row| row.line_id == *id));
        snapshot.lines[missing].line_id =
            inherited.unwrap_or_else(|| take_snapshot_line_id(next_line_id));
        return;
    }

    let mut previous_by_source = HashMap::new();
    let mut previous_by_grid_line = HashMap::new();
    for previous in previous_sources.iter().rev() {
        for row in &previous.lines {
            if row.line_id == 0 {
                continue;
            }
            if row.source_id != 0 {
                previous_by_source.insert(row.source_id, row);
            }
            previous_by_grid_line.insert(row.absolute_line, row);
        }
    }
    let mut used_line_ids = snapshot
        .lines
        .iter()
        .filter_map(|row| (row.line_id != 0).then_some(row.line_id))
        .collect::<HashSet<_>>();

    for row in &mut snapshot.lines {
        if row.line_id != 0 {
            continue;
        }

        // A backing row moving toward a lower grid line is retained output. Rows recycled into
        // the bottom move in the opposite direction and therefore receive a new identity.
        let moved_line_id = previous_by_source
            .get(&row.source_id)
            .filter(|previous_row| previous_row.absolute_line > row.absolute_line)
            .map(|previous_row| previous_row.line_id);
        let stationary_line_id = previous_by_grid_line
            .get(&row.absolute_line)
            .filter(|previous_row| previous_row.source_id == row.source_id)
            .map(|previous_row| previous_row.line_id);
        let inherited_line_id = moved_line_id
            .or(stationary_line_id)
            .filter(|line_id| !used_line_ids.contains(line_id));
        row.line_id = inherited_line_id.unwrap_or_else(|| take_snapshot_line_id(next_line_id));
        used_line_ids.insert(row.line_id);
    }
}

#[cfg(test)]
fn reconcile_snapshot_line_ids(
    snapshot: &mut TerminalSnapshot,
    previous: &TerminalSnapshot,
    next_line_id: &mut u64,
) {
    reconcile_snapshot_line_ids_from_sources(snapshot, &[previous], next_line_id);
}

include!("app_recording.rs");
include!("app_session_log.rs");
include!("app_command_marks.rs");
include!("app_modem.rs");
include!("app_trzsz.rs");
include!("app_drop_fallback.rs");

impl TerminalPane {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Result<Self> {
        Self::new_with_preferences(TerminalUiPreferences::default(), window, cx)
    }

    pub fn new_with_preferences(
        preferences: TerminalUiPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Self> {
        Self::new_local_with_config_and_preferences(
            LocalPtyConfig::default(),
            preferences,
            window,
            cx,
        )
    }

    pub fn new_local_with_config_and_preferences(
        config: LocalPtyConfig,
        preferences: TerminalUiPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Self> {
        let terminal = Self::local_shared_session(config, &preferences)?;
        Self::from_session(terminal, preferences, window, cx)
    }

    pub fn measured_grid(&self) -> Option<(usize, usize)> {
        self.bounds.map(|bounds| {
            let (cols, rows, _, _) = self.grid_size_for_viewport(
                bounds,
                self.viewport_scale_factor_bits
                    .map(f32::from_bits)
                    .unwrap_or(1.),
            );
            (cols, rows)
        })
    }

    pub fn prepare_local_session(
        preferences: &TerminalUiPreferences,
        grid: Option<(usize, usize)>,
    ) -> impl FnOnce(LocalPtyConfig) -> Result<SharedTerminalSession> + Send + 'static {
        let awareness = preferences.current_directory_awareness_enabled;
        let width = preferences.unicode_width_policy;
        let graphics = graphics_options_from_preferences(preferences);
        let encoding = preferences.terminal_encoding;
        let scrollback = preferences.scrollback_lines;
        let (cols, rows) = grid.unwrap_or((DEFAULT_COLS, DEFAULT_ROWS));
        move |mut config| {
            config.current_directory_shell_integration = awareness;
            config.command_integration_enabled = true;
            config.unicode_width_policy = width;
            Ok(Arc::new(Mutex::new(
                TerminalSession::local_with_previous_pty(
                    cols, rows, config, graphics, encoding, scrollback, None,
                )?,
            )))
        }
    }

    pub fn local_shared_session(
        config: LocalPtyConfig,
        preferences: &TerminalUiPreferences,
    ) -> Result<SharedTerminalSession> {
        Self::local_shared_session_with_previous(config, preferences, None)
    }

    fn local_shared_session_with_previous(
        mut config: LocalPtyConfig,
        preferences: &TerminalUiPreferences,
        previous: Option<&TerminalSession>,
    ) -> Result<SharedTerminalSession> {
        config.current_directory_shell_integration =
            preferences.current_directory_awareness_enabled;
        config.command_integration_enabled = true;
        config.unicode_width_policy = preferences.unicode_width_policy;
        Ok(Arc::new(Mutex::new(
            TerminalSession::local_with_previous_pty(
                DEFAULT_COLS,
                DEFAULT_ROWS,
                config,
                graphics_options_from_preferences(preferences),
                preferences.terminal_encoding,
                preferences.scrollback_lines,
                previous,
            )?,
        )))
    }

    pub fn new_ssh(
        config: SshSessionConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Self> {
        Self::new_ssh_with_preferences(config, TerminalUiPreferences::default(), window, cx)
    }

    pub fn new_ssh_with_preferences(
        config: SshSessionConfig,
        preferences: TerminalUiPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Self> {
        let terminal = Self::ssh_shared_session(config, &preferences);
        Self::from_fresh_ssh(terminal, preferences, window, cx)
    }

    pub fn ssh_shared_session(
        config: SshSessionConfig,
        preferences: &TerminalUiPreferences,
    ) -> SharedTerminalSession {
        Arc::new(Mutex::new(TerminalSession::ssh_with_graphics_and_encoding(
            config,
            DEFAULT_COLS,
            DEFAULT_ROWS,
            graphics_options_from_preferences(preferences),
            preferences.terminal_encoding,
            preferences.scrollback_lines,
            preferences.theme.palette(),
            preferences.unicode_width_policy,
        )))
    }

    pub fn new_telnet_with_preferences(
        config: TelnetSessionConfig,
        preferences: TerminalUiPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Self> {
        Self::new_telnet_with_login_preferences(config, None, None, preferences, window, cx)
    }

    pub fn new_telnet_with_login_preferences(
        config: TelnetSessionConfig,
        login: Option<oxideterm_terminal::TelnetLoginCredentials>,
        upstream_proxy: Option<oxideterm_ssh::UpstreamProxyConfig>,
        preferences: TerminalUiPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Self> {
        let terminal = Arc::new(Mutex::new(TerminalSession::telnet_with_login_and_encoding(
            config,
            login,
            upstream_proxy,
            DEFAULT_COLS,
            DEFAULT_ROWS,
            graphics_options_from_preferences(&preferences),
            preferences.terminal_encoding,
            preferences.scrollback_lines,
        )));
        Self::from_session(terminal, preferences, window, cx)
    }

    pub fn new_container_exec_with_preferences(
        config: oxideterm_terminal::DockerExecSessionConfig,
        preferences: TerminalUiPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Self> {
        let terminal = Arc::new(Mutex::new(
            TerminalSession::container_exec_with_graphics_and_encoding(
                config,
                DEFAULT_COLS,
                DEFAULT_ROWS,
                graphics_options_from_preferences(&preferences),
                preferences.terminal_encoding,
                preferences.scrollback_lines,
            ),
        ));
        Self::from_session(terminal, preferences, window, cx)
    }

    pub fn new_mosh_with_preferences(
        config: oxideterm_terminal::MoshTerminalConfig,
        mut preferences: TerminalUiPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Self> {
        // Mosh state is always UTF-8 regardless of the application default.
        preferences.terminal_encoding = oxideterm_terminal::TerminalEncoding::Utf8;
        let terminal = Arc::new(Mutex::new(TerminalSession::mosh_with_graphics(
            config,
            DEFAULT_COLS,
            DEFAULT_ROWS,
            graphics_options_from_preferences(&preferences),
            preferences.scrollback_lines,
        )));
        Self::from_session(terminal, preferences, window, cx)
    }

    pub fn new_et_with_preferences(
        config: oxideterm_terminal::EtTerminalConfig,
        mut preferences: TerminalUiPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Self> {
        // Eternal Terminal carries a UTF-8 remote PTY stream.
        preferences.terminal_encoding = oxideterm_terminal::TerminalEncoding::Utf8;
        let terminal = Arc::new(Mutex::new(TerminalSession::et(
            config,
            DEFAULT_COLS,
            DEFAULT_ROWS,
            graphics_options_from_preferences(&preferences),
            preferences.scrollback_lines,
        )));
        Self::from_session(terminal, preferences, window, cx)
    }

    pub fn et_status(&self) -> Option<oxideterm_terminal::EtTerminalStatus> {
        self.terminal.lock().et_status()
    }

    pub fn new_serial_with_preferences(
        config: SerialSessionConfig,
        preferences: TerminalUiPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Self> {
        let session_config = config.clone();
        let terminal = Self::open_serial_session_with_preferences(config, &preferences)?;
        let mut pane = Self::from_session(terminal, preferences, window, cx)?;
        pane.serial_session_config = Some(session_config);
        Ok(pane)
    }

    pub fn new_ble_with_preferences(
        config: BleSessionConfig,
        adapter_guard: Option<oxideterm_terminal::BleAdapterGuard>,
        resolved_link: Option<oxideterm_terminal::BleResolvedLink>,
        preferences: TerminalUiPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
        i18n: oxideterm_i18n::I18n,
    ) -> Result<Self> {
        let session_config = config.clone();
        let terminal = Arc::new(Mutex::new(TerminalSession::ble_with_graphics_and_encoding(
            config,
            adapter_guard,
            resolved_link,
            DEFAULT_COLS,
            DEFAULT_ROWS,
            graphics_options_from_preferences(&preferences),
            preferences.terminal_encoding,
            preferences.scrollback_lines,
            i18n,
        )));
        let mut pane = Self::from_session(terminal, preferences, window, cx)?;
        pane.ble_session_config = Some(session_config);
        Ok(pane)
    }

    pub fn open_serial_session_with_preferences(
        config: SerialSessionConfig,
        preferences: &TerminalUiPreferences,
    ) -> Result<SharedTerminalSession> {
        Self::open_checked_serial_session(config.check_port()?, preferences)
    }

    pub fn open_checked_serial_session(
        config: oxideterm_terminal::CheckedSerialConfig,
        preferences: &TerminalUiPreferences,
    ) -> Result<SharedTerminalSession> {
        Ok(Arc::new(Mutex::new(TerminalSession::serial_checked(
            config,
            DEFAULT_COLS,
            DEFAULT_ROWS,
            graphics_options_from_preferences(preferences),
            preferences.terminal_encoding,
            preferences.scrollback_lines,
        )?)))
    }

    pub fn from_shared_session(
        terminal: SharedTerminalSession,
        preferences: TerminalUiPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Self> {
        terminal
            .lock()
            .set_graphics_limits(graphics_limits(&preferences));
        Self::from_session(terminal, preferences, window, cx)
    }

    pub fn new_recording_playback(
        cols: usize,
        rows: usize,
        mut preferences: TerminalUiPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Self> {
        // Playback is not a live terminal connection and must never create an automatic audit log.
        preferences.session_log_automatic = false;
        preferences.session_log_options = None;
        preferences.terminal_encoding = oxideterm_terminal::TerminalEncoding::Utf8;
        let terminal = Arc::new(Mutex::new(TerminalSession::recording_playback(
            cols,
            rows,
            graphics_options_from_preferences(&preferences),
            preferences.scrollback_lines,
        )));
        let mut pane = Self::from_session(terminal, preferences, window, cx)?;
        pane.recording_playback = true;
        pane.command_fact_ledger.disable_audit();
        Ok(pane)
    }

    pub fn from_fresh_ssh(
        terminal: SharedTerminalSession,
        preferences: TerminalUiPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Self> {
        Self::attach_session(terminal, preferences, true, window, cx)
    }

    fn from_session(
        terminal: SharedTerminalSession,
        preferences: TerminalUiPreferences,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Self> {
        Self::attach_session(terminal, preferences, false, window, cx)
    }

    fn attach_session(
        terminal: SharedTerminalSession,
        mut preferences: TerminalUiPreferences,
        initialized: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Self> {
        let (
            (mut snapshot, deferred),
            session_kind,
            cwd_integration_launch_state,
            render_mode,
            kitty_file_transmission,
            audit_context,
        ) = {
            let mut terminal = terminal.lock();
            // Fresh SSH workers were seeded before scheduling. Reattached panes
            // still own the current theme and Unicode policy.
            if !initialized {
                terminal.set_palette(preferences.theme.palette());
                terminal.set_unicode_width_policy(preferences.unicode_width_policy);
            }
            terminal.set_legacy_keys(oxideterm_gpui_terminal_view::input::legacy_keys(
                preferences.backspace_sequence,
                preferences.delete_sequence,
            ));
            if preferences.emulation_mode != oxideterm_terminal::TerminalEmulationMode::Auto {
                terminal.set_emulation_mode(preferences.emulation_mode);
            }
            (
                terminal.initial_frame(&preferences.theme.palette(), DEFAULT_COLS, DEFAULT_ROWS),
                terminal.kind(),
                terminal.cwd_integration_launch_state(),
                terminal.mode(),
                terminal.kitty_file_transmission_control(),
                terminal.audit_context(),
            )
        };
        snapshot.generation = 1;
        let mut next_snapshot_line_id = 1;
        assign_initial_snapshot_line_ids(&mut snapshot, &mut next_snapshot_line_id);
        let cwd_shell_integration_status = initial_cwd_shell_integration_status(
            preferences.current_directory_awareness_enabled,
            session_kind,
            cwd_integration_launch_state,
        );
        if let Some(options) = preferences.session_log_options.as_mut() {
            populate_default_session_log_context(&mut options.context, session_kind);
        }
        let focus_handle = cx.focus_handle();
        let metrics = TerminalMetrics::measure_with_preferences(window, &preferences);
        let metrics_scale_factor_bits = window.scale_factor().to_bits();
        window.focus(&focus_handle, cx);
        let trzsz_owner_id = format!(
            "gpui-terminal-{}",
            NEXT_TRZSZ_OWNER_ID.fetch_add(1, Ordering::Relaxed)
        );

        let window_subscriptions = Self::observe_host_window(&focus_handle, window, cx);
        let initial_window_active = window.is_window_active();
        let initial_window_visible = window.is_visible();
        // GPUI unit tests use a deterministic single-thread scheduler, so real PTY threads must
        // not wake its local executor directly. Production builds keep the activity-driven path.
        let backend_activity_enabled = !cfg!(test);
        let terminal_activity = {
            let mut terminal = terminal.lock();
            terminal.set_focused(true)?;
            if !initial_window_visible {
                terminal.set_background_output(true);
            }
            backend_activity_enabled.then(|| terminal.activity_receiver())
        };
        let (scheduler_wake_sender, scheduler_wake_receiver) = async_channel::bounded(1);
        // Backend output drives steady-state work. The startup deadline keeps GPUI layout and
        // deferred PTY sizing moving before a remote session can emit its first activity edge.
        cx.spawn(async move |weak, cx| {
            let mut activity_receiver = terminal_activity;
            let mut maintenance_interval = Some(TERMINAL_ANIMATION_INTERVAL);
            let mut backend_activity_closed = false;
            let mut last_tick = Instant::now();
            loop {
                let activity = Box::pin(async {
                    match activity_receiver.as_ref() {
                        Some(receiver) => receiver.notified().await,
                        None => pending::<bool>().await,
                    }
                });
                let pane_activity = Box::pin(scheduler_wake_receiver.recv());
                let terminal_wake = Box::pin(async {
                    match select(activity, pane_activity).await {
                        Either::Left((true, _)) => TerminalSchedulerWake::BackendActivity,
                        Either::Left((false, _)) => TerminalSchedulerWake::BackendClosed,
                        Either::Right((Ok(()), _)) => TerminalSchedulerWake::PaneActivity,
                        Either::Right((Err(_), _)) => TerminalSchedulerWake::PaneClosed,
                    }
                });
                let maintenance = Box::pin(async {
                    match maintenance_interval {
                        Some(interval) => cx.background_executor().timer(interval).await,
                        None => pending::<()>().await,
                    }
                });
                let mut wake = match select(terminal_wake, maintenance).await {
                    Either::Left((wake, _)) => wake,
                    Either::Right(((), _)) => TerminalSchedulerWake::Maintenance,
                };
                let mut delay =
                    terminal_output_coalescing_delay(session_kind, wake, last_tick.elapsed());
                if !delay.is_zero()
                    && weak
                        .update(cx, |pane, _| {
                            pane.is_presented()
                                && pane.last_terminal_input.elapsed()
                                    <= RECENT_TERMINAL_INPUT_WINDOW
                        })
                        .unwrap_or(false)
                {
                    delay = Duration::ZERO;
                }
                if !delay.is_zero() {
                    // Keep serial bytes in the bounded backend queue until the next
                    // frame. User input and pane closure interrupt this wait.
                    wake = match select(
                        Box::pin(scheduler_wake_receiver.recv()),
                        Box::pin(cx.background_executor().timer(delay)),
                    )
                    .await
                    {
                        Either::Left((Ok(()), _)) => TerminalSchedulerWake::PaneActivity,
                        Either::Left((Err(_), _)) => TerminalSchedulerWake::PaneClosed,
                        Either::Right(((), _)) => wake,
                    };
                }
                if wake == TerminalSchedulerWake::PaneClosed {
                    break;
                }
                backend_activity_closed = match wake {
                    TerminalSchedulerWake::BackendClosed => true,
                    TerminalSchedulerWake::PaneActivity => false,
                    _ => backend_activity_closed,
                };

                // One bounded turn per pane. Await it before consuming its
                // events or taking another wake; never keep an idle session alive.
                let drained = if background_drain(session_kind) {
                    let Ok((session, budget)) = weak.update(cx, |this, _| {
                        (Arc::downgrade(&this.terminal), this.next_drain_budget())
                    }) else {
                        break;
                    };
                    cx.background_executor()
                        .spawn(async move {
                            let owner = session.upgrade()?;
                            let mut terminal = owner.lock();
                            let generation = terminal.backend_generation();
                            let report = terminal.read_pending_with_budget(budget);
                            Some((session, generation, report))
                        })
                        .await
                } else {
                    None
                };
                let Ok((next_maintenance_interval, next_activity_receiver)) =
                    weak.update(cx, |this, cx| {
                        if let Some((owner, generation, report)) = drained {
                            if owner.as_ptr() == Arc::as_ptr(&this.terminal)
                                && generation == this.terminal.lock().backend_generation()
                            {
                                this.finish_tick(report, cx);
                            } else {
                                this.wake_terminal_scheduler();
                            }
                        } else if background_drain(session_kind) {
                            this.wake_terminal_scheduler();
                        } else {
                            this.tick(cx);
                        }
                        let listen_for_backend = backend_activity_enabled
                            && !backend_activity_closed
                            && (!this.terminal_exited
                                || this.session_kind == TerminalSessionKind::SshPty)
                            && !this.last_drain_budget_exhausted;
                        (
                            this.next_maintenance_interval(),
                            listen_for_backend.then(|| this.terminal.lock().activity_receiver()),
                        )
                    })
                else {
                    break;
                };
                last_tick = Instant::now();
                maintenance_interval = next_maintenance_interval;
                activity_receiver = next_activity_receiver;
            }
        })
        .detach();

        let session_log = if preferences.session_log_automatic {
            preferences.session_log_options.clone().and_then(|options| {
                match TerminalSessionLog::start(options) {
                    Ok(log) => Some(log),
                    Err(_) => {
                        if let Some(sink) = &preferences.notice_sink
                            && !preferences.session_log_labels.start_failed.is_empty()
                        {
                            sink(TerminalNotice {
                                title: preferences.session_log_labels.start_failed.clone(),
                                description: None,
                                status_text: None,
                                progress: None,
                                variant: TerminalNoticeVariant::Error,
                            });
                        }
                        None
                    }
                }
            })
        } else {
            None
        };

        let initialized = Instant::now();
        let mut pane = Self {
            terminal,
            session_kind,
            serial_session_config: None,
            ble_session_config: None,
            serial_port_available: None,
            serial_presence_scan: None,
            control_bar_expanded: true,
            focus_handle,
            recording_playback: false,
            cast_grid: false,
            preference_overrides: TerminalUiPreferenceOverrides::default(),
            session_highlight_override: None,
            session_semantic_coloring_override: None,
            session_encoding_override: None,
            session_emulation_override: None,
            session_term_type_override: None,
            term_type_override_pending_reconnect: false,
            encoding_hint: None,
            encoding_hint_dismissed: false,
            command_context_highlighting_enabled: true,
            session_selection_highlighting_override: None,
            selection_highlight_cache: None,
            settings: TerminalUiSettings::from_preferences(&preferences),
            theme: preferences.theme.clone(),
            theme_transition: None,
            theme_dilation_settle_row: None,
            cursor_trail: Rc::default(),
            snapshot,
            render_mode,
            render_transport: Default::default(),
            render_retry: Default::default(),
            snapshot_dirty: deferred,
            render_cache_visible: true,
            snapshot_deferred_since: None,
            snapshot_generation: 1,
            context_tail: Default::default(),
            next_snapshot_line_id,
            terminal_timestamps_enabled: false,
            terminal_line_numbers_enabled: false,
            row_timestamps: TerminalRowTimestampStore::default(),
            awaiting_transport: matches!(
                session_kind,
                TerminalSessionKind::Telnet
                    | TerminalSessionKind::Serial
                    | TerminalSessionKind::Mosh
                    | TerminalSessionKind::Et
            ),
            visible_timestamps: None,
            metrics,
            metrics_dirty: false,
            metrics_scale_factor_bits,
            selection: None,
            paste_editor: None,
            line_paste_task: None,
            line_paste_submitted: 0,
            kitty_file_transmission,
            kitty_file_transmission_prompt: None,
            tmux_prompt: None,
            dismissed_tmux_message_generation: 0,
            context_menu: None,
            context_menu_presence: oxideterm_gpui_ui::motion::ExitPresence::visible(),
            context_action_requested: None,
            archive_path_requested: None,
            plugin_text_actions: Vec::new(),
            toolbar_actions: Vec::new(),
            pending_plugin_text: None,
            pending_trigger_matches: VecDeque::new(),
            plugin_input_interceptor: None,
            plugin_session_id: None,
            reported_keys: Default::default(),
            input_broadcaster: None,
            line_paste_broadcast_factory: None,
            #[cfg(test)]
            test_accepts_input: false,
            input_locked: false,
            shell_ide_preparing: false,
            shell_ide_progress: None,
            marked_text: None,
            marked_text_caret_utf16: None,
            privilege_prompt_inline_hint: None,
            login_notice: None,
            privilege_prompt_submit_requested: false,
            search_query: None,
            search_options: Default::default(),
            search_pattern: None,
            search_invalid_regex: false,
            terminal_content_revision: 1,
            search_cache: None,
            search_generation: Arc::new(AtomicU64::new(0)),
            search_task: None,
            selected_search_match: None,
            search_navigation_needs_viewport_anchor: false,
            pending_search_reveal: None,
            hovered_link: None,
            hovered_privacy_cell: None,
            timestamp_hover: None,
            archive_hover: None,
            interactive_trigger_rules: None,
            trigger_line: Default::default(),
            interactive_trigger_hover: None,
            trigger_interaction_requested: None,
            hovered_command_mark_id: None,
            command_folding: command_folding::CommandFolding::default(),
            long_line_view: Default::default(),
            command_reflow_pending: false,
            selecting: false,
            free_type_drag: None,
            last_mouse_report_point: None,
            left_mouse_gesture: None,
            tracked_right_application_modifiers: None,
            mouse_paste_button: None,
            title: SharedString::from("OxideTerm"),
            program_activity: Default::default(),
            mime_grant: None,
            mime_sender: None,
            cwd: None,
            cwd_source: None,
            pending_cwd: None,
            cwd_host: None,
            cwd_shell_integration_status,
            shell_properties: Default::default(),
            shell_integration_status: ShellIntegrationStatus {
                detected: false,
                state: ShellIntegrationLifecycleState::Idle,
                integration_source: None,
                last_seen_at: None,
            },
            editor_integration: None,
            pending_editor_clipboard: None,
            command_marks: Vec::new(),
            mark_window: CommandMarkWindow::default(),
            command_marks_render_cache: Arc::from([]),
            command_marks_render_cache_dirty: false,
            selected_command_mark_id: None,
            command_outline_open: false,
            command_outline_rail_hovered: false,
            command_outline_popover_hovered: false,
            command_outline_filter: oxideterm_terminal_tools::outline::OutlineFilter::All,
            command_outline_hover_generation: 0,
            command_outline_scroll: gpui::ScrollHandle::new(),
            mux_focus: 0,
            mux_shells: HashMap::new(),
            command_mark_id_aliases: HashMap::new(),
            input_tracker: TerminalInputTracker::default(),
            command_history: preferences.command_history.clone(),
            quick_commands: Arc::from([]),
            autosuggest_prompt_active: false,
            autosuggest_input_start: None,
            last_shell_prompt_start_line: None,
            autosuggest_selected_index: None,
            autosuggest_scroll: gpui::ScrollHandle::new(),
            autosuggest_dismissed_query: None,
            suggestion_popup: SuggestionPopup::Hidden,
            suggestion_cache: Default::default(),
            privilege_prompt_tracker: PrivilegePromptTracker::default(),
            privilege_prompt_expiry_generation: 0,
            privilege_prompt_expiry_task: None,
            command_fact_ledger: CommandFactLedger::with_audit(audit_context),
            broadcast_parent_id: None,
            last_broadcast_mark_id: None,
            ai_command_prompt: None,
            recorder: None,
            session_log,
            session_log_selection_pending: false,
            last_session_log_path: None,
            bell_flash_started_at: None,
            bell_flash_generation: 0,
            terminal_exited: false,
            last_alt_screen: false,
            crt_power_off_started_at: None,
            ssh_reconnect_state: SshReconnectState::Idle,
            discovery_reopen_label: None,
            scroll_input_remainder_px: px(0.0),
            smooth_scroll_offset_px: px(0.0),
            smooth_scroll_animation: None,
            smooth_scroll_snapshot_cache: None,
            scrollbar_drag: None,
            scrollbar_visible: false,
            scrollbar_hovered: false,
            scrollbar_motion: ScrollbarMotionState::default(),
            scrollbar_hide_deadline: None,
            scrollbar_hide_task: None,
            horizontal_scroll_offset_px: px(0.0),
            horizontal_scrollbar_drag: None,
            tmux_separator_drag: None,
            pending_tmux_mouse: Default::default(),
            tmux_selection_pending: false,
            completed_tmux_selection: None,
            selection_autoscroll_position: None,
            selection_autoscroll_scheduled: false,
            copy_on_select_generation: 0,
            focused: true,
            window_active: initial_window_active,
            window_visible: initial_window_visible,
            cursor_visible: true,
            cursor_layer: None,
            cursor_blink_terminal_enabled: false,
            last_cursor_blink: Instant::now(),
            last_terminal_input: initialized,
            last_transport_warning: None,
            last_terminal_activity: Instant::now(),
            terminal_output_generation: 0,
            dropped_external_paths: Vec::new(),
            pending_clipboard_image: None,
            ssh_reconnect_generation: 0,
            last_drain_budget_exhausted: false,
            scheduler_wake_sender,
            process_info_refresh_in_flight: false,
            last_process_info_refresh_requested: Instant::now()
                .checked_sub(ACTIVE_PROCESS_INFO_REFRESH_INTERVAL)
                .unwrap_or_else(Instant::now),
            render_stats: TerminalRenderStats::default(),
            performance_overlay_expanded: false,
            memory_stats_dirty: true,
            last_memory_sample_at: None,
            #[cfg(feature = "bench")]
            benchmark_performance_metrics_enabled: false,
            #[cfg(feature = "bench")]
            benchmark_backend_snapshot_micros: 0,
            #[cfg(feature = "bench")]
            benchmark_snapshot_state_micros: 0,
            render_stats_window_start: Instant::now(),
            render_stats_window_writes: 0,
            drain_duration_samples_micros: VecDeque::new(),
            input_latency_samples_micros: VecDeque::new(),
            last_latency_sampled_input: Some(initialized),
            image_cache: {
                let mut cache = ImageRenderCache::default();
                cache.set_byte_limit(preferences.render_policy.image_cache_bytes);
                cache
            },
            layout_cache: Rc::default(),
            background_image_cache: {
                let mut cache = BackgroundImageRenderCache::default();
                cache.set_byte_limit(preferences.render_policy.image_cache_bytes);
                cache
            },
            background_image_completion: None,
            bounds: None,
            viewport_scale_factor_bits: None,
            viewport_gutter_cells: 0,
            last_pty_resize: None,
            last_pixel_area: None,
            pending_pty_resize: None,
            pty_resize_generation: 0,
            pty_resize_task: None,
            trzsz_state: TrzszState::new(),
            trzsz_owner_id,
            trzsz_audit_connection_lost: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            modem_audit_connection_lost: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            trzsz_audit_operation_id: None,
            modem_audit_operation_id: None,
            trzsz_prompt_active: false,
            trzsz_connection_lost: false,
            modem_prompt_active: false,
            modem_connection_lost: false,
            modem_transfer_generation: 0,
            modem_progress: None,
            modem_transfer: None,
            modem_worker_running: false,
            drop_fallback_prompt: None,
            pending_drop_upload: None,
            drop_upload_generation: 0,
            drop_upload_timeout_task: None,
            observed_window: window.window_handle().window_id(),
            window_subscriptions,
            preferences,
            sheet_corners: Default::default(),
            native_backdrop: false,
        };
        pane.sync_terminal_output_events_enabled();
        cx.on_release(|pane, cx| {
            // Drop any remaining atlas textures if the pane entity is released
            // without first transitioning through hidden-tab suspension.
            let images = pane.suspend_render_caches(false);
            if !images.is_empty() {
                cx.defer(move |cx| {
                    for image in images {
                        cx.drop_image(image, None);
                    }
                });
            }
        })
        .detach();
        Ok(pane)
    }

    pub fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn set_selection(&mut self, selection: Option<TerminalSelection>) {
        self.command_folding.select_all = false;
        let range = selection.map(|selection| {
            let (start, end) = selection.normalized();
            let is_block = selection.mode == TerminalSelectionMode::Block;
            oxideterm_terminal::TerminalSelectionRange {
                start_line: start.line,
                end_line: end.line,
                start_col: if is_block {
                    start.col.min(end.col)
                } else {
                    start.col
                },
                end_col: if is_block {
                    start.col.max(end.col)
                } else {
                    end.col
                },
                is_block,
            }
        });
        self.terminal.lock().set_selection(range);
        self.selection = selection;
        self.selection_highlight_cache = None;
    }

    fn sync_selection_from_range(
        &mut self,
        range: Option<oxideterm_terminal::TerminalSelectionRange>,
    ) {
        let Some(previous) = self.selection else {
            return;
        };
        self.selection = range.map(|range| {
            let mut start = TerminalGridPoint {
                line: range.start_line,
                col: range.start_col,
            };
            let mut end = TerminalGridPoint {
                line: range.end_line,
                col: range.end_col,
            };
            let reversed = (previous.anchor.line, previous.anchor.col)
                > (previous.head.line, previous.head.col);
            if previous.mode == TerminalSelectionMode::Block
                && ((previous.anchor.col > previous.head.col) != reversed)
            {
                std::mem::swap(&mut start.col, &mut end.col);
            }
            TerminalSelection {
                anchor: if reversed { end } else { start },
                head: if reversed { start } else { end },
                mode: previous.mode,
            }
        });
        if self.selection != Some(previous) {
            self.selection_highlight_cache = None;
            // A drag payload refers to its original range; do not apply it after
            // output changes that range while the pointer gesture is in flight.
            self.free_type_drag = None;
        }
        if self.selection.is_none() {
            self.selecting = false;
            self.selection_autoscroll_position = None;
        }
    }

    pub fn render_cache_visible(&self) -> bool {
        self.render_cache_visible
    }

    fn suspend_render_caches(&mut self, keep_layout: bool) -> Vec<Arc<gpui::RenderImage>> {
        // Protocol pixels and animation clocks survive; display resources can be rebuilt.
        if keep_layout {
            self.layout_cache.borrow_mut().release_paint();
        } else {
            self.layout_cache.borrow_mut().clear();
        }
        self.cursor_layer = None;
        self.snapshot_deferred_since = None;
        self.smooth_scroll_snapshot_cache = None;
        self.visible_timestamps = None;
        self.command_folding.release_snapshot();
        if !self.command_marks_render_cache.is_empty() {
            self.command_marks_render_cache = Arc::from([]);
            self.command_marks_render_cache_dirty = true;
        }
        self.suggestion_cache = Default::default();
        self.long_line_view.release_search();
        self.selection_highlight_cache = None;
        self.memory_stats_dirty = true;
        let mut images = self.image_cache.suspend();
        self.background_image_completion = None;
        images.extend(self.background_image_cache.suspend());
        images
    }

    pub fn is_presented(&self) -> bool {
        self.render_cache_visible && self.window_visible
    }

    pub fn set_render_cache_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.render_cache_visible == visible {
            return;
        }
        self.render_cache_visible = visible;
        if self.window_visible {
            self.presentation_changed(false, cx);
        }
    }

    pub fn discard_hidden_layout(&mut self) {
        if !self.is_presented() {
            self.layout_cache.borrow_mut().clear();
            self.memory_stats_dirty = true;
        }
    }

    pub fn hide_render_cache(&mut self, keep_layout: bool, cx: &mut Context<Self>) {
        if !self.render_cache_visible {
            return;
        }
        self.render_cache_visible = false;
        if self.window_visible {
            self.presentation_changed(keep_layout, cx);
        }
    }

    fn presentation_changed(&mut self, keep_layout: bool, cx: &mut Context<Self>) {
        let presented = self.is_presented();
        if !presented {
            self.close_suggestion_popup();
            self.mime_sender = None;
            self.mime_grant = None;
        }
        self.terminal.lock().set_background_output(!presented);
        self.wake_terminal_scheduler();
        if presented {
            // A background SSH redraw may still be pending when the tab is selected.
            if self.session_kind == TerminalSessionKind::SshPty
                && self.terminal.lock().has_pending_display_change()
            {
                self.snapshot_dirty = true;
            }
            self.schedule_search_refresh(cx);
            cx.notify();
        } else {
            self.cancel_search_refresh();
            // The grid has already scrolled. A hidden pane needs no more
            // interpolation frames, but retains unsent touchpad input.
            self.clear_smooth_scroll_animation();
            let images = self.suspend_render_caches(keep_layout);
            if !images.is_empty() {
                // Defer until the current window is back in App.windows too.
                cx.defer(move |cx| {
                    for image in images {
                        cx.drop_image(image, None);
                    }
                });
            }
        }
    }

    fn stamp_snapshot(&mut self, snapshot: TerminalSnapshot) -> TerminalSnapshot {
        let selection = {
            let terminal = self.terminal.lock();
            self.render_mode = terminal.mode();
            self.selection.and_then(|_| terminal.selection())
        };
        self.stamp_snapshot_with_selection(snapshot, selection)
    }

    fn stamp_snapshot_with_selection(
        &mut self,
        mut snapshot: TerminalSnapshot,
        selection: Option<oxideterm_terminal::TerminalSelectionRange>,
    ) -> TerminalSnapshot {
        self.snapshot_deferred_since = None;
        if self.long_line_view_active()
            && snapshot.display_offset == 0
            && self.snapshot.display_offset != 0
        {
            self.long_line_view.anchor = oxideterm_terminal::LogicalViewportAnchor::FollowBottom;
        }
        self.sync_selection_from_range(selection);
        // Only the live renderer can retire an assigned viewport. Its
        // in-place edits preserve line IDs; synthesized views still reconcile.
        let retired = self.snapshot.lines.is_empty()
            && snapshot.generation != 0
            && snapshot.generation == self.snapshot.generation
            && snapshot
                .lines
                .layout_edit(&(0..snapshot.lines.len()))
                .is_some();
        let backend_reused_rows = retired || snapshot.lines.iter().any(|row| row.line_id != 0);
        // A full scroll can replace every source. There is then no previous
        // identity or cell buffer to recover, even at the same grid line.
        let replaced = !backend_reused_rows
            && self.smooth_scroll_snapshot_cache.is_none()
            && snapshot.display_offset == 0
            && snapshot.lines.disjoint_sources(&self.snapshot.lines);
        if replaced {
            assign_initial_snapshot_line_ids(&mut snapshot, &mut self.next_snapshot_line_id);
            snapshot.lines.mark_replacement();
        } else if !retired {
            if let Some(cached) = &self.smooth_scroll_snapshot_cache {
                reconcile_snapshot_line_ids_from_sources(
                    &mut snapshot,
                    &[&self.snapshot, &cached.snapshot],
                    &mut self.next_snapshot_line_id,
                );
            } else {
                reconcile_snapshot_line_ids_from_sources(
                    &mut snapshot,
                    &[&self.snapshot],
                    &mut self.next_snapshot_line_id,
                );
            }
        }
        // Raw backend snapshots are stateless; the pane owns frame generation
        // so future render caches can invalidate without changing backends.
        if !backend_reused_rows && !replaced {
            // Incremental backends already carry shared cell buffers and line identities. Full
            // snapshots still receive the equality fallback used by reset and resize paths.
            snapshot.reuse_unchanged_rows_from(&self.snapshot);
        }
        self.visible_timestamps = None;
        if self.terminal_timestamps_enabled {
            self.record_snapshot_row_timestamps(&snapshot, retired);
        }
        self.snapshot_generation = self.snapshot_generation.wrapping_add(1);
        if self.snapshot_generation == 0 {
            self.snapshot_generation = 1;
        }
        snapshot.with_generation(self.snapshot_generation)
    }

    fn record_snapshot_row_timestamps(&mut self, snapshot: &TerminalSnapshot, retired: bool) {
        if retired && let Some(edit) = snapshot.lines.layout_edit(&(0..snapshot.lines.len())) {
            for range in edit.ranges.iter() {
                record_timestampable_rows(&mut self.row_timestamps, &snapshot.lines[range.clone()]);
            }
        } else {
            record_timestampable_rows(&mut self.row_timestamps, &snapshot.lines);
        }
        self.trim_row_timestamps(snapshot);
    }

    fn trim_row_timestamps(&mut self, snapshot: &TerminalSnapshot) {
        let store = &mut self.row_timestamps;
        if snapshot.lines.is_empty() {
            store.entries.clear();
            return;
        }
        let retained_rows = self
            .preferences
            .scrollback_lines
            .saturating_add(snapshot.rows)
            .saturating_add(1024)
            .max(2048);
        trim_row_timestamp_history(&mut store.entries, retained_rows);
    }

    pub fn terminal_timestamps_enabled(&self) -> bool {
        self.terminal_timestamps_enabled
    }

    pub fn toggle_terminal_timestamps(&mut self, cx: &mut Context<Self>) {
        self.terminal_timestamps_enabled = !self.terminal_timestamps_enabled;
        self.visible_timestamps = None;
        if self.terminal_timestamps_enabled {
            record_timestampable_rows(&mut self.row_timestamps, &self.snapshot.lines);
        } else {
            self.row_timestamps.entries.clear();
        }
        self.set_horizontal_offset(px(0.0));
        self.horizontal_scrollbar_drag = None;
        self.command_folding.release_snapshot();
        cx.notify();
    }

    pub fn terminal_line_numbers_enabled(&self) -> bool {
        self.terminal_line_numbers_enabled
    }

    pub fn toggle_terminal_line_numbers(&mut self, cx: &mut Context<Self>) {
        self.terminal_line_numbers_enabled = !self.terminal_line_numbers_enabled;
        self.set_horizontal_offset(px(0.0));
        self.horizontal_scrollbar_drag = None;
        self.command_folding.release_snapshot();
        cx.notify();
    }

    pub fn shared_session(&self) -> SharedTerminalSession {
        self.terminal.clone()
    }

    pub fn process_info(&self) -> TerminalProcessInfo {
        self.terminal.lock().process_info()
    }

    fn active_editor_integration(&self, mode: TermMode) -> Option<TerminalEditorIntegrationEvent> {
        let integration = self.editor_integration?;
        let process_info = self.process_info();
        editor_integration_is_usable(
            self.settings.free_type_mode,
            mode,
            integration.state,
            integration.last_seen.elapsed(),
            process_info.command.as_deref(),
        )
        .then_some(integration.state)
    }

    pub fn process_info_probe(&self) -> Option<TerminalProcessProbe> {
        self.terminal.lock().process_info_probe()
    }

    pub fn apply_process_info(&mut self, info: TerminalProcessInfo) -> bool {
        self.terminal.lock().apply_process_info(info)
    }

    pub fn buffer_line_count(&self) -> usize {
        self.terminal.lock().buffer_line_count()
    }

    pub fn shell_integration_status(&self) -> ShellIntegrationStatus {
        self.shell_integration_status.clone()
    }

    /// Untrusted, session-local shell metadata. Never use for identity or authorization.
    pub fn shell_property(&self, key: &str) -> Option<&str> {
        self.shell_properties.get(key).map(|value| value.as_str())
    }

    pub fn current_working_directory(&self) -> Option<String> {
        self.pending_cwd
            .as_ref()
            .map(|pending| pending.path.clone())
            .or_else(|| self.cwd.clone())
    }

    pub fn current_working_directory_source(&self) -> Option<TerminalWorkingDirectorySource> {
        self.pending_cwd
            .as_ref()
            .map(|_| TerminalWorkingDirectorySource::VisibleCommand)
            .or(self.cwd_source)
    }

    pub fn current_working_directory_is_pending(&self) -> bool {
        self.pending_cwd.is_some()
    }

    pub fn set_current_working_directory_from_terminal_action(
        &mut self,
        cwd: String,
        cx: &mut Context<Self>,
    ) {
        self.set_command_directory(cwd, TerminalWorkingDirectorySource::VisibleCommand, cx);
    }

    fn set_command_directory(
        &mut self,
        cwd: String,
        source: TerminalWorkingDirectorySource,
        cx: &mut Context<Self>,
    ) {
        let cwd = cwd.trim();
        if cwd.is_empty() || cwd.chars().any(char::is_control) {
            return;
        }
        // Workspace-owned directory actions only call this after selecting a
        // path that was already resolved by the active pane's directory scope.
        self.cwd = Some(cwd.to_string());
        self.cwd_source = Some(source);
        self.pending_cwd = None;
        cx.emit(TerminalPaneEvent::CurrentDirectoryChanged);
        cx.notify();
    }

    pub fn set_current_working_directory_from_session_default(
        &mut self,
        cwd: &str,
        cx: &mut Context<Self>,
    ) {
        let cwd = cwd.trim();
        if cwd.is_empty() || cwd.chars().any(char::is_control) || self.cwd.is_some() {
            return;
        }
        // SSH does not expose the login shell cwd through the PTY protocol.
        // Seed the standard login default without writing probe bytes into the
        // shell; OSC 7 or a visible user `cd` will replace it when available.
        self.cwd = Some(cwd.to_string());
        self.cwd_source = Some(TerminalWorkingDirectorySource::SessionDefault);
        cx.emit(TerminalPaneEvent::CurrentDirectoryChanged);
        cx.notify();
    }

    pub fn set_pending_current_working_directory_from_terminal_action(
        &mut self,
        cwd: String,
        command: String,
        cx: &mut Context<Self>,
    ) {
        let cwd = cwd.trim();
        let command = command.trim();
        if cwd.is_empty()
            || command.is_empty()
            || cwd.chars().any(char::is_control)
            || command.chars().any(char::is_control)
        {
            return;
        }
        // The UI may follow a user-selected, listed directory immediately,
        // but the shell command mark remains the authority for success/failure.
        self.pending_cwd = Some(PendingTerminalCwd {
            path: cwd.to_string(),
            command: command.to_string(),
            created_at: Instant::now(),
        });
        self.wake_terminal_scheduler();
        cx.emit(TerminalPaneEvent::CurrentDirectoryChanged);
        cx.notify();
    }

    pub fn current_working_directory_host(&self) -> Option<String> {
        self.cwd_host.clone()
    }

    pub fn cwd_shell_integration_status(&self) -> TerminalCwdShellIntegrationStatus {
        if !self.settings.current_directory_awareness_enabled {
            return TerminalCwdShellIntegrationStatus::Disabled;
        }
        self.cwd_shell_integration_status
    }

    pub fn can_switch_working_directory_from_chrome(&self) -> bool {
        let mode = self.terminal.lock().mode();
        !mode.contains(TermMode::ALT_SCREEN) && !mode.intersects(TermMode::MOUSE_MODE)
    }

    pub fn can_sync_working_directory(&self) -> bool {
        self.directory_sync_status() == DirectorySyncStatus::Ready
    }

    pub fn directory_sync_status(&self) -> DirectorySyncStatus {
        use DirectorySyncStatus::*;
        if self.input_tracker.untracked
            || self.input_tracker.recovered_from_screen
            || !self.input_tracker.value.is_empty()
            || self.marked_text.is_some()
            || self.paste_editor.is_some()
            || self.tmux_prompt.is_some()
            || self.line_paste_task.is_some()
            || self
                .login_notice
                .as_ref()
                .is_some_and(|notice| notice.active())
            || self.ssh_reconnect_pending()
        {
            return Busy;
        }
        let ssh = self.session_kind == TerminalSessionKind::SshPty;
        let terminal = self.terminal.lock();
        let mode = terminal.mode();
        if !self.terminal_accepts_input_with_interactive_state(terminal.is_interactive())
            || terminal.shell_channel_owned()
            || (ssh && !terminal.ssh_shell_started())
            || !self.shell_input_safe(mode)
        {
            return Busy;
        }
        if self.autosuggest_prompt_active {
            return Ready;
        }
        // A submitted command owns the channel until the shell returns it.
        // Never override a known lifecycle with a line printed by a program.
        if self.shell_integration_status.detected || self.pending_cwd.is_some() {
            return Busy;
        }
        if !ssh
            || !mode.contains(TermMode::BRACKETED_PASTE | TermMode::SHOW_CURSOR)
            || self.last_terminal_activity.elapsed() < AI_PROMPT_QUIET
            || self.last_terminal_activity <= self.last_terminal_input
        {
            return PromptUnknown;
        }
        // A hidden pane's last painted snapshot can predate its current input.
        let snapshot =
            terminal.snapshot_with_display_offset(0, self.snapshot.rows, Some(&self.snapshot));
        drop(terminal);
        if empty_ssh_directory_prompt(&snapshot) {
            Ready
        } else {
            PromptUnknown
        }
    }

    pub fn command_marks(&self) -> Vec<TerminalCommandMark> {
        self.command_marks
            .iter()
            .filter_map(|source| {
                let mut mark = source.clone();
                mark.trim_history(self.mark_window.origin).then_some(mark)
            })
            .collect()
    }

    pub fn command_facts(&self) -> Vec<TerminalCommandFact> {
        self.command_fact_ledger.facts()
    }

    pub fn ai_command_records(&self) -> Vec<TerminalAiCommandRecord> {
        self.command_fact_ledger.ai_records()
    }

    pub fn ai_command_status(&self, id: &str) -> Option<crate::TerminalCommandFactStatus> {
        self.command_fact_ledger.ai_command_status(id)
    }

    pub fn autosuggest_command_records(&self) -> Vec<TerminalAutosuggestCommandRecord> {
        self.command_fact_ledger.autosuggest_records()
    }

    pub fn autosuggest_input_state(&self) -> TerminalAutosuggestInputState {
        self.input_tracker.state()
    }

    pub fn autosuggest_ghost_text(&self) -> Option<String> {
        self.command_fact_ledger
            .autosuggest_ghost_text(&self.input_tracker.state())
    }

    pub fn history_ghost_text_for_input(&self, input: &str) -> Option<String> {
        self.command_history
            .ghost_text(&TerminalAutosuggestInputState {
                value: input.to_string(),
                cursor_index: input.len(),
                is_cursor_at_end: true,
            })
    }

    pub fn history_command_records(&self) -> Vec<TerminalAutosuggestCommandRecord> {
        self.command_history.records()
    }

    pub fn command_history(&self) -> SharedTerminalCommandHistory {
        self.command_history.clone()
    }

    pub fn bind_local_shell_history(
        &mut self,
        history: SharedTerminalCommandHistory,
        cx: &mut Context<Self>,
    ) {
        history.adopt_pending_local_commands(&self.command_history);
        self.set_command_history(history, cx);
    }

    pub fn set_command_history(
        &mut self,
        history: SharedTerminalCommandHistory,
        cx: &mut Context<Self>,
    ) {
        self.preferences.command_history = history.clone();
        self.command_history = history;
        self.close_suggestion_popup();
        self.autosuggest_dismissed_query = None;
        cx.notify();
    }

    pub fn set_quick_commands(
        &mut self,
        commands: Arc<[crate::command_facts::TerminalQuickCommandSuggestion]>,
        cx: &mut Context<Self>,
    ) {
        if self.quick_commands == commands {
            return;
        }
        self.quick_commands = commands;
        self.autosuggest_selected_index = None;
        cx.notify();
    }

    fn ssh_client_side_history_fallback_active(&self) -> bool {
        self.session_kind == TerminalSessionKind::SshPty
            && self.preferences.ssh_client_side_history_fallback
            && !self.shell_integration_status.detected
    }

    fn history_input_available(&self, mode: TermMode) -> bool {
        // Serial and BLE consoles share runtime options; an opaque send or
        // display mode cannot be reconstructed as history text input.
        let transport_options = self
            .serial_session_config
            .as_ref()
            .map(|config| config.runtime_options)
            .or_else(|| {
                self.ble_session_config
                    .as_ref()
                    .map(|config| config.runtime_options)
            });
        let prompt_available = match transport_options {
            Some(options) => {
                options.display_mode == SerialDisplayMode::Text
                    && options.send_mode == SerialSendMode::Text
                    // Device consoles usually have no OSC prompt markers. If supplied, keep
                    // respecting them so input to a running command is not treated as a prompt.
                    && (!self.shell_integration_status.detected || self.autosuggest_prompt_active)
            }
            None if matches!(
                self.session_kind,
                TerminalSessionKind::Telnet | TerminalSessionKind::Mosh | TerminalSessionKind::Et
            ) =>
            {
                !self.shell_integration_status.detected || self.autosuggest_prompt_active
            }
            None => {
                self.autosuggest_prompt_active || self.ssh_client_side_history_fallback_active()
            }
        };
        prompt_available && self.shell_input_safe(mode)
    }

    fn shell_input_safe(&self, mode: TermMode) -> bool {
        shell_history_input_mode(mode)
            && !self.modem_prompt_active
            && self.modem_transfer.is_none()
            && !self.trzsz_prompt_active
            && self.privilege_prompt_inline_hint.is_none()
            && !self.ai_waiting_for_secret()
    }

    fn reset_history_input(&mut self) {
        self.input_tracker.reset();
        self.autosuggest_dismissed_query = None;
        self.close_suggestion_popup();
    }

    fn close_suggestion_popup(&mut self) {
        self.suggestion_popup = SuggestionPopup::Hidden;
        self.suggestion_cache = Default::default();
        self.autosuggest_selected_index = None;
    }

    fn suggestion_draft_changed(&mut self) {
        self.autosuggest_selected_index = None;
        self.autosuggest_dismissed_query = None;
        if !self.preferences.autosuggest_enabled
            || !self.is_presented()
            || self.input_tracker.value.is_empty()
            || self.input_tracker.cursor_index != self.input_tracker.value.len()
        {
            self.close_suggestion_popup();
        } else {
            self.suggestion_cache
                .draft_changed(&self.input_tracker.value);
            if !matches!(self.suggestion_popup, SuggestionPopup::Open) {
                self.suggestion_popup = SuggestionPopup::Pending;
            }
        }
    }

    fn popup_candidates(&mut self, cx: &mut Context<Self>) -> Vec<TerminalAutosuggestCandidate> {
        match self.suggestion_popup {
            SuggestionPopup::Hidden | SuggestionPopup::Waiting { .. } => return Vec::new(),
            SuggestionPopup::Pending => {
                let timer = cx.spawn(async move |pane, cx| {
                    cx.background_executor().timer(AUTOSUGGEST_OPEN_DELAY).await;
                    let _ = pane.update(cx, |pane, cx| {
                        pane.suggestion_popup = SuggestionPopup::Ready;
                        cx.notify();
                    });
                });
                self.suggestion_popup = SuggestionPopup::Waiting { _timer: timer };
                return Vec::new();
            }
            SuggestionPopup::Ready | SuggestionPopup::Open => {}
        }
        // Always recheck live eligibility, including SSH echo and sensitive prompts.
        let candidates = self.autosuggest_candidates_for(true);
        self.suggestion_popup = if candidates.is_empty() {
            SuggestionPopup::Ready
        } else {
            SuggestionPopup::Open
        };
        candidates
    }

    fn terminal_autosuggest_candidates(&mut self) -> Vec<TerminalAutosuggestCandidate> {
        self.autosuggest_candidates_for(false)
    }

    fn autosuggest_candidates_for(&mut self, drawing: bool) -> Vec<TerminalAutosuggestCandidate> {
        let cursor_row_is_active_input = self
            .snapshot
            .lines
            .get(self.snapshot.cursor_row)
            .is_some_and(|row| row.active_input);
        if !self.preferences.autosuggest_enabled
            || self.input_tracker.value.is_empty()
            || self.input_tracker.cursor_index != self.input_tracker.value.len()
            || self.autosuggest_dismissed_query.as_deref()
                == Some(self.input_tracker.value.as_str())
            || (self.input_tracker.recovered_from_screen && self.autosuggest_input_start.is_none())
            || (!self.autosuggest_prompt_active
                && !self.is_serial_transport()
                && !self.ssh_client_side_history_fallback_active()
                && !matches!(
                    self.session_kind,
                    TerminalSessionKind::Telnet
                        | TerminalSessionKind::Mosh
                        | TerminalSessionKind::Et
                        | TerminalSessionKind::Ble
                ))
            || self.marked_text.is_some()
            || self.tmux_prompt.is_some()
            || self.paste_editor.is_some()
            || self.context_menu.is_some()
            || self.privilege_prompt_inline_hint.is_some()
            || !cursor_row_is_active_input
            || self.snapshot.display_offset != 0
        {
            return Vec::new();
        }
        // Most terminal frames have no active suggestion prompt. Defer both the terminal lock and
        // input-state clone until the pane-local eligibility checks have passed.
        let (mode, terminal_interactive) = if drawing {
            let Some(terminal) = self.try_render_session() else {
                return Vec::new();
            };
            (self.render_mode, terminal.is_interactive())
        } else {
            let terminal = self.terminal.lock();
            (terminal.mode(), terminal.is_interactive())
        };
        if !self.history_input_available(mode)
            || !self.terminal_accepts_input_with_interactive_state(terminal_interactive)
        {
            return Vec::new();
        }
        if self.ssh_client_side_history_fallback_active()
            && !ssh_history_input_echoed(&self.snapshot, &self.input_tracker.value)
        {
            return Vec::new();
        }
        let history = self
            .command_history
            .pane_candidates(&self.input_tracker.value, &mut self.suggestion_cache);
        if self.quick_commands.is_empty() {
            return history;
        }
        let quick = crate::command_facts::ranked_quick_command_suggestions(
            &self.quick_commands,
            &self.input_tracker.value,
            8,
        );
        crate::command_facts::merge_autosuggest_candidates(quick, history)
    }

    fn accept_terminal_autosuggest_candidate(
        &mut self,
        candidate: &crate::command_facts::TerminalAutosuggestCandidate,
        from_enter_key: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        match &candidate.kind {
            crate::command_facts::TerminalAutosuggestCandidateKind::History => {
                let append_enter =
                    from_enter_key && !self.ssh_client_side_history_fallback_active();
                self.fill_terminal_autosuggest_command(&candidate.command, append_enter, cx)
            }
            crate::command_facts::TerminalAutosuggestCandidateKind::QuickCommand {
                id,
                requires_modal,
                ..
            } => {
                if *requires_modal {
                    // Clear the typed query from the live prompt before opening the
                    // workspace modal or multi-line command sender.
                    let _ = self.clear_terminal_autosuggest_input(cx);
                    self.autosuggest_selected_index = None;
                    self.close_suggestion_popup();
                    cx.emit(TerminalPaneEvent::QuickCommandRequested(id.clone()));
                    cx.notify();
                    true
                } else {
                    // Quick commands always fill without executing to prevent accidental runs.
                    self.fill_terminal_autosuggest_command(&candidate.command, false, cx)
                }
            }
        }
    }

    fn dismiss_terminal_autosuggest(&mut self, cx: &mut Context<Self>) {
        self.autosuggest_dismissed_query = Some(self.input_tracker.state().value);
        self.close_suggestion_popup();
        cx.notify();
    }

    fn recover_terminal_autosuggest_input(&mut self) {
        if (!self.input_tracker.untracked && !self.input_tracker.recovered_from_screen)
            || (self.input_tracker.untracked && !self.input_tracker.screen_recovery_allowed)
            // After an edit, the local prediction includes input the shell may not have echoed.
            || self.input_tracker.recovered_input_edited
            || !self.history_input_available(self.render_mode)
            || self.marked_text.is_some()
            || self.privilege_prompt_inline_hint.is_some()
        {
            return;
        }
        let Some(value) = self
            .autosuggest_input_start
            .and_then(|start| interactions::terminal_prompt_input(&self.snapshot, start))
        else {
            if self.input_tracker.recovered_from_screen {
                self.input_tracker.invalidate();
                self.input_tracker.screen_recovery_allowed = true;
                self.close_suggestion_popup();
            }
            return;
        };
        if !self.input_tracker.untracked
            && self.input_tracker.value == *value
            && self.input_tracker.cursor_index == value.len()
        {
            return;
        }
        self.input_tracker.recover(value);
        self.suggestion_draft_changed();
    }

    fn fill_terminal_autosuggest_command(
        &mut self,
        command: &str,
        append_enter: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.input_tracker.untracked {
            return false;
        }
        let state = self.input_tracker.state();
        let fallback = self.ssh_client_side_history_fallback_active();
        let mode = {
            let terminal = self.terminal.lock();
            let mode = terminal.mode();
            if fallback || self.input_tracker.recovered_from_screen {
                if !self.history_input_available(mode)
                    || (fallback && command.chars().any(char::is_control))
                {
                    return false;
                }
                let snapshot = terminal.snapshot();
                if fallback && !ssh_history_input_echoed(&snapshot, &self.input_tracker.value) {
                    return false;
                }
                if self.input_tracker.recovered_from_screen {
                    let confirmed = self
                        .autosuggest_input_start
                        .and_then(|start| interactions::terminal_prompt_input(&snapshot, start));
                    if confirmed.as_deref().map(|text| text.as_str()) != Some(state.value.as_str())
                    {
                        return false;
                    }
                }
            }
            mode
        };
        let Some(bytes) =
            interactions::terminal_autosuggest_edit_bytes(&state, command, append_enter, mode)
        else {
            return false;
        };
        self.autosuggest_selected_index = None;
        self.autosuggest_dismissed_query = Some(command.to_string());
        self.send_user_protocol_bytes(&bytes, cx);
        true
    }

    fn clear_terminal_autosuggest_input(&mut self, cx: &mut Context<Self>) -> bool {
        if self.input_tracker.untracked {
            return false;
        }
        let state = self.input_tracker.state();
        let fallback = self.ssh_client_side_history_fallback_active();
        let mode = {
            let terminal = self.terminal.lock();
            let mode = terminal.mode();
            if fallback || self.input_tracker.recovered_from_screen {
                if !self.history_input_available(mode) {
                    return false;
                }
                let snapshot = terminal.snapshot();
                if fallback && !ssh_history_input_echoed(&snapshot, &self.input_tracker.value) {
                    return false;
                }
                if self.input_tracker.recovered_from_screen {
                    let confirmed = self
                        .autosuggest_input_start
                        .and_then(|start| interactions::terminal_prompt_input(&snapshot, start));
                    if confirmed.as_deref().map(|text| text.as_str()) != Some(state.value.as_str())
                    {
                        return false;
                    }
                }
            }
            mode
        };
        let Some(bytes) = interactions::terminal_autosuggest_clear_bytes(&state, mode) else {
            return false;
        };
        self.autosuggest_selected_index = None;
        self.autosuggest_dismissed_query = None;
        self.send_user_protocol_bytes(&bytes, cx);
        true
    }

    fn remove_terminal_autosuggest_command(&mut self, command: &str, cx: &mut Context<Self>) {
        self.command_history.remove(command);
        self.command_fact_ledger.remove_autosuggest_command(command);
        self.autosuggest_selected_index = None;
        self.autosuggest_scroll.scroll_to_top_of_item(0);
        cx.notify();
    }

    fn terminal_ghost_text(&self) -> Option<String> {
        // Keep ordinary terminal suggestions in the pane-owned list instead of painting ghost text.
        self.privilege_prompt_inline_hint.clone()
    }

    pub fn ai_waiting_for_secret(&self) -> bool {
        self.privilege_prompt_tracker
            .prompt_is_waiting_for_secret(Instant::now())
    }

    // A password answers the running command; it neither takes ownership nor belongs in broadcasts.
    fn input_answers_privilege_prompt(&self, bytes: &[u8]) -> bool {
        self.privilege_prompt_tracker
            .input_answers_prompt(bytes, Instant::now())
    }

    pub fn login_confirmation(&self, id: uuid::Uuid) -> Option<&oxideterm_terminal::login::Notice> {
        self.login_notice.as_deref().filter(|notice| {
            notice.id == id
                && notice.active()
                && notice.credential.is_some()
                && self.terminal_accepts_input()
        })
    }

    pub fn privilege_prompt_snapshot(&self) -> Option<PrivilegePromptSnapshot> {
        self.privilege_prompt_tracker.snapshot(Instant::now())
    }

    pub fn privilege_prompt_generation(&self) -> u64 {
        self.privilege_prompt_tracker.state_generation()
    }

    pub fn privilege_prompt_fallback_suppressed(&self) -> bool {
        self.privilege_prompt_tracker
            .suppresses_fallback_prompt_detection(Instant::now())
    }

    pub fn has_privilege_prompt_inline_hint(&self) -> bool {
        self.privilege_prompt_inline_hint.is_some()
    }

    pub(crate) fn sync_terminal_output_events_enabled(&mut self) {
        let log = self.session_log.as_ref().filter(|log| {
            log.status().state == crate::session_log::TerminalSessionLogState::Logging
        });
        self.terminal
            .lock()
            .set_output_capture(oxideterm_terminal::OutputCapture {
                magic: false,
                raw: log.is_some_and(|log| log.include_control_sequences()),
                printable: log.is_some_and(|log| !log.include_control_sequences()),
            });
    }

    fn finish_privilege_prompt_tracker_update(
        &mut self,
        previous_state_generation: u64,
        cx: &mut Context<Self>,
    ) {
        if self.privilege_prompt_tracker.state_generation() == previous_state_generation {
            return;
        }
        self.schedule_privilege_prompt_expiry(cx);
        cx.emit(TerminalPaneEvent::PrivilegePromptStateChanged);
    }

    fn schedule_privilege_prompt_expiry(&mut self, cx: &mut Context<Self>) {
        self.privilege_prompt_expiry_generation =
            self.privilege_prompt_expiry_generation.wrapping_add(1);
        self.privilege_prompt_expiry_task = None;
        let Some(deadline) = self.privilege_prompt_tracker.next_expiry_deadline() else {
            return;
        };
        let generation = self.privilege_prompt_expiry_generation;
        let delay = deadline.saturating_duration_since(Instant::now());
        self.privilege_prompt_expiry_task = Some(cx.spawn(async move |pane, cx| {
            Timer::after(delay).await;
            let _ = pane.update(cx, |pane, cx| {
                if pane.privilege_prompt_expiry_generation != generation {
                    return;
                }
                if !pane.privilege_prompt_tracker.expire_at(Instant::now()) {
                    pane.schedule_privilege_prompt_expiry(cx);
                    return;
                }
                // Expiry carries no prompt payload. Workspace reads only the
                // active pane and clears any now-stale inline hint.
                cx.emit(TerminalPaneEvent::PrivilegePromptStateChanged);
                cx.notify();
            });
        }));
    }

    pub fn take_privilege_prompt_submit_request(&mut self) -> bool {
        let requested = self.privilege_prompt_submit_requested;
        self.privilege_prompt_submit_requested = false;
        requested
    }

    pub fn take_context_action_request(&mut self) -> Option<TerminalContextAction> {
        self.context_action_requested.take()
    }

    pub fn take_archive_path_request(&mut self) -> Option<Zeroizing<String>> {
        self.archive_path_requested.take()
    }

    pub fn set_plugin_text_actions(&mut self, actions: &[TerminalPluginTextAction]) -> bool {
        if self.plugin_text_actions == actions {
            return false;
        }
        self.plugin_text_actions = actions.to_vec();
        true
    }

    pub fn take_plugin_text_request(
        &mut self,
    ) -> Option<(TerminalPluginTextAction, zeroize::Zeroizing<String>)> {
        self.pending_plugin_text.take()
    }

    pub fn set_privilege_prompt_inline_hint(
        &mut self,
        hint: Option<String>,
        custom_prompt: Option<PrivilegePromptMatch>,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(prompt) = custom_prompt {
            let generation = self.privilege_prompt_generation();
            self.privilege_prompt_tracker
                .observe_custom_prompt(prompt, Instant::now());
            self.finish_privilege_prompt_tracker_update(generation, cx);
        }
        if self.privilege_prompt_inline_hint == hint {
            return false;
        }
        self.privilege_prompt_inline_hint = hint;
        cx.notify();
        true
    }

    fn clear_privilege_prompt_inline_hint(&mut self) -> bool {
        self.privilege_prompt_inline_hint.take().is_some()
    }

    pub fn set_preferences(&mut self, preferences: TerminalUiPreferences, cx: &mut Context<Self>) {
        self.clear_terminal_hover(cx);
        let mut preferences = preferences;
        self.preference_overrides.apply_to(&mut preferences);
        if !preferences.auto_detect_command_boundaries {
            self.retire_inference();
        }
        if !preferences.command_marks_show_outline {
            self.command_outline_open = false;
            self.command_outline_rail_hovered = false;
            self.command_outline_popover_hovered = false;
            self.command_outline_filter = oxideterm_terminal_tools::outline::OutlineFilter::All;
            self.command_outline_hover_generation =
                self.command_outline_hover_generation.wrapping_add(1);
        }
        let fallback_changed = self.session_kind == TerminalSessionKind::SshPty
            && !self.shell_integration_status.detected
            && self.preferences.ssh_client_side_history_fallback
                != preferences.ssh_client_side_history_fallback;
        if fallback_changed {
            self.input_tracker.reset();
        }
        if fallback_changed
            || self.preferences.autosuggest_enabled != preferences.autosuggest_enabled
        {
            self.close_suggestion_popup();
            self.autosuggest_dismissed_query = None;
        }
        if preferences.session_log_options.is_none() && self.session_log.is_some() {
            // An explicit connection-level disable takes effect immediately for an active pane.
            let _ = self.stop_session_log(cx);
        }
        if let Some(highlight_override) = &self.session_highlight_override {
            preferences.highlight_rules = highlight_override.rules.clone();
        }
        if self.preferences.selection_highlighting != preferences.selection_highlighting {
            self.selection_highlight_cache = None;
        }
        if self.session_semantic_coloring_override == Some(preferences.semantic_coloring) {
            self.session_semantic_coloring_override = None;
        }
        if !self.supports_encoding_switch() {
            preferences.terminal_encoding = oxideterm_terminal::TerminalEncoding::Utf8;
        } else if let Some(encoding_override) = self.session_encoding_override {
            preferences.terminal_encoding = encoding_override;
        }
        if self.preferences.terminal_encoding != preferences.terminal_encoding {
            self.terminal
                .lock()
                .set_encoding(preferences.terminal_encoding);
        }
        if !self.supports_emulation_switch() {
            preferences.emulation_mode = oxideterm_terminal::TerminalEmulationMode::Auto;
        } else if let Some(emulation_override) = self.session_emulation_override {
            preferences.emulation_mode = emulation_override;
        }
        if self.preferences.emulation_mode != preferences.emulation_mode {
            self.terminal
                .lock()
                .set_emulation_mode(preferences.emulation_mode);
        }
        if let Some(term_override) = &self.session_term_type_override {
            preferences.term_type = term_override.clone();
        }
        if !preferences.terminal_encoding.is_utf8() {
            self.encoding_hint = None;
        }
        if self.preferences.backspace_sequence != preferences.backspace_sequence
            || self.preferences.delete_sequence != preferences.delete_sequence
        {
            self.terminal
                .lock()
                .set_legacy_keys(oxideterm_gpui_terminal_view::input::legacy_keys(
                    preferences.backspace_sequence,
                    preferences.delete_sequence,
                ));
        }
        if self.preferences.unicode_width_policy != preferences.unicode_width_policy {
            self.terminal
                .lock()
                .set_unicode_width_policy(preferences.unicode_width_policy);
        }
        if self.preferences.trzsz_policy != preferences.trzsz_policy {
            if preferences.trzsz_policy.is_none()
                && (self
                    .drop_fallback_prompt
                    .as_ref()
                    .is_some_and(|prompt| prompt.protocol == DropUploadProtocol::Trzsz)
                    || self
                        .pending_drop_upload
                        .as_ref()
                        .is_some_and(|pending| pending.protocol == DropUploadProtocol::Trzsz))
            {
                self.invalidate_drop_fallback_state();
            }
            self.terminal
                .lock()
                .set_trzsz_policy(preferences.trzsz_policy.clone());
        }
        let palette = preferences.theme.palette();
        if self.preferences.theme.palette() != palette {
            self.terminal.lock().set_palette(palette);
            // Rows resolved with the previous palette must be rebuilt even without new output.
            self.snapshot_dirty = true;
        }
        let metrics_changed = self.preferences.font_family != preferences.font_family
            || self.preferences.cjk_font_family != preferences.cjk_font_family
            || self.preferences.font_ligatures != preferences.font_ligatures
            || self.preferences.font_size.to_bits() != preferences.font_size.to_bits()
            || self.preferences.font_weight.to_bits() != preferences.font_weight.to_bits()
            || self.preferences.character_spacing.to_bits()
                != preferences.character_spacing.to_bits()
            || self.preferences.line_height.to_bits() != preferences.line_height.to_bits();
        let next_settings = TerminalUiSettings::from_preferences(&preferences);
        let command_folding_changed =
            self.preferences.command_folding_enabled != preferences.command_folding_enabled;
        if self.preferences.i18n.locale() != preferences.i18n.locale() {
            self.command_folding.invalidate_labels();
        }
        if command_folding_changed {
            // A gutter width change reflows the grid without changing fold ownership.
            self.command_folding.release_snapshot();
            self.command_marks_render_cache_dirty = true;
            self.clear_smooth_scroll_remainder();
            self.clear_terminal_interactions(cx);
            self.set_selection(None);
            self.snapshot_dirty = true;
        }
        if !next_settings.current_directory_awareness_enabled {
            self.pending_cwd = None;
            self.cwd_shell_integration_status = TerminalCwdShellIntegrationStatus::Disabled;
        } else if !self.settings.current_directory_awareness_enabled {
            self.cwd_shell_integration_status = TerminalCwdShellIntegrationStatus::NotAttempted;
        }
        if !next_settings.smooth_scroll {
            self.clear_smooth_scroll_remainder();
        }
        if !preferences.crt_effect {
            self.crt_power_off_started_at = None;
        }
        if preferences.effective_bell_style() == TerminalBellStyle::Off {
            self.bell_flash_started_at = None;
        }
        self.settings = next_settings;
        self.apply_theme_transition(preferences.theme.clone(), cx);
        self.command_history = preferences.command_history.clone();
        self.suggestion_cache = Default::default();
        if self.preferences.render_policy.terminal_graphics
            != preferences.render_policy.terminal_graphics
        {
            let limits = graphics_limits(&preferences);
            self.terminal.lock().set_graphics_limits(limits);
            self.image_cache.apply_limits(limits);
            self.snapshot_dirty = true;
        }
        let image_budget_changed = self.preferences.render_policy.image_cache_bytes
            != preferences.render_policy.image_cache_bytes;
        let overlay_enabled_now =
            !self.preferences.show_performance_overlay && preferences.show_performance_overlay;
        if overlay_enabled_now {
            self.last_latency_sampled_input = Some(self.last_terminal_input);
        }
        self.image_cache
            .set_byte_limit(preferences.render_policy.image_cache_bytes);
        self.background_image_cache
            .set_byte_limit(preferences.render_policy.image_cache_bytes);
        if image_budget_changed || overlay_enabled_now {
            self.memory_stats_dirty = true;
        }
        if self.preferences.timestamp_precision != preferences.timestamp_precision {
            self.set_horizontal_offset(px(0.0));
            self.horizontal_scrollbar_drag = None;
        }
        self.preferences = preferences;
        self.refresh_paste_editor(cx);
        // Font resolution is stable across output frames and changes only with typography
        // preferences, so defer the next measurement until the pane is rendered again.
        self.metrics_dirty |= metrics_changed;
        if metrics_changed || command_folding_changed {
            // Appearance-only updates must not clear the acknowledged PTY geometry or
            // arm a redundant SIGWINCH resize in the middle of a theme transition.
            self.last_pty_resize = None;
            self.pending_pty_resize = None;
            self.pty_resize_task = None;
            self.viewport_scale_factor_bits = None;
        }
        self.reset_cursor_blink(cx);
        self.wake_terminal_scheduler();
        cx.notify();
    }

    /// Starts the 260ms retro CRT beam-collapse animation before closing this pane.
    /// Returns `true` when freshly started, or `false` if CRT is off or already collapsing.
    pub fn start_crt_power_off(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.preferences.crt_effect || self.crt_power_off_started_at.is_some() {
            return false;
        }
        self.crt_power_off_started_at = Some(Instant::now());
        cx.notify();
        true
    }

    pub fn set_appearance(
        &mut self,
        theme: TerminalUiTheme,
        background: Option<TerminalBackgroundPreferences>,
        transparent_background: bool,
        workbench_canvas_tint: bool,
        cx: &mut Context<Self>,
    ) {
        let palette = theme.palette();
        if self.preferences.theme.palette() != palette {
            self.terminal.lock().set_palette(palette);
            self.snapshot_dirty = true;
        }
        self.apply_theme_transition(theme.clone(), cx);
        self.preferences.theme = theme;
        self.preferences.background = background;
        self.preferences.transparent_background = transparent_background;
        self.preferences.workbench_canvas_tint = workbench_canvas_tint;
        cx.notify();
    }

    fn apply_theme_transition(&mut self, next_theme: TerminalUiTheme, cx: &App) {
        self.theme_dilation_settle_row = None;
        if !next_theme.tokens.motion.enabled
            || cx.reduce_motion()
            || self.theme.visual_colors_eq(&next_theme)
        {
            self.theme = next_theme;
            self.theme_transition = None;
            return;
        }
        let duration = oxideterm_gpui_ui::motion::duration(
            &next_theme.tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Overlay,
        );
        if duration.is_zero() {
            self.theme = next_theme;
            self.theme_transition = None;
            return;
        }
        // Keep `self.theme` at the current visual state and advance via VSync in `render`.
        self.theme_transition = Some(TerminalThemeTransition {
            from: self.theme.clone(),
            to: next_theme,
            started_at: Instant::now(),
            duration,
        });
    }

    pub(super) fn advance_theme_transition(
        &mut self,
        now: Instant,
    ) -> Option<TerminalTransitionColors> {
        let transition = self.theme_transition.as_ref()?;
        let elapsed = now.saturating_duration_since(transition.started_at);
        let progress = if transition.duration.is_zero() {
            1.0
        } else {
            (elapsed.as_secs_f32() / transition.duration.as_secs_f32()).min(1.0)
        };
        if progress >= 1.0 {
            let transition = self.theme_transition.take()?;
            self.theme = transition.to;
            // Spread macOS glyph-dilation cache refreshes over a few settled frames so
            // finishing a theme fade does not rasterize every row in one spike.
            self.theme_dilation_settle_row = cfg!(target_os = "macos").then_some(0);
            return None;
        }
        // Match the workspace appearance transition's smoothstep easing.
        let eased = progress * progress * (3.0 - 2.0 * progress);
        let interpolated = TerminalUiTheme::interpolate(&transition.from, &transition.to, eased);
        let transition_colors =
            TerminalTransitionColors::new(&transition.from, &transition.to, &interpolated, eased);
        self.theme = interpolated;
        Some(transition_colors)
    }

    pub fn with_preference_overrides(
        mut self,
        preference_overrides: TerminalUiPreferenceOverrides,
    ) -> Self {
        // Callers apply these overrides before constructing the backend. The
        // pane retains them only to preserve host behavior on later refreshes.
        self.preference_overrides = preference_overrides;
        self
    }

    pub fn with_serial_session_config(mut self, config: SerialSessionConfig) -> Self {
        // A pane built from a pre-opened session still owns the configuration
        // required by serial status and device-presence controls.
        self.serial_session_config = Some(config);
        self
    }

    pub fn preference_overrides_snapshot(&self) -> TerminalUiPreferenceOverrides {
        self.preference_overrides.clone()
    }

    pub fn session_highlight_rule_set_id(&self) -> Option<&str> {
        self.session_highlight_override
            .as_ref()
            .map(|highlight_override| highlight_override.id.as_str())
    }

    pub fn semantic_coloring_enabled(&self) -> bool {
        self.session_semantic_coloring_override
            .unwrap_or(self.preferences.semantic_coloring)
    }

    pub fn session_semantic_coloring_overridden(&self) -> bool {
        self.session_semantic_coloring_override.is_some()
    }

    pub fn set_session_semantic_coloring_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        let semantic_override = (enabled != self.preferences.semantic_coloring).then_some(enabled);
        if self.session_semantic_coloring_override == semantic_override {
            return;
        }
        self.session_semantic_coloring_override = semantic_override;
        cx.notify();
    }

    pub fn command_context_highlighting_enabled(&self) -> bool {
        self.command_context_highlighting_enabled
    }

    pub fn set_command_context_highlighting_enabled(
        &mut self,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        if self.command_context_highlighting_enabled == enabled {
            return;
        }
        self.command_context_highlighting_enabled = enabled;
        cx.notify();
    }

    pub fn selection_highlighting_enabled(&self) -> bool {
        self.session_selection_highlighting_override
            .unwrap_or(self.preferences.selection_highlighting)
    }

    pub fn selection_highlighting_overridden(&self) -> bool {
        self.session_selection_highlighting_override.is_some()
    }

    pub fn set_selection_highlighting_override(
        &mut self,
        enabled: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        if self.session_selection_highlighting_override == enabled {
            return;
        }
        self.session_selection_highlighting_override = enabled;
        self.selection_highlight_cache = None;
        cx.notify();
    }

    /// Install both layers before resolving preferences so the scheduler never
    /// observes a transient combination of old session rules and new defaults.
    pub fn refresh_preferences(
        &mut self,
        preferences: TerminalUiPreferences,
        overrides: Option<TerminalUiPreferenceOverrides>,
        highlight: Option<TerminalHighlightRuleSetOverride>,
        cx: &mut Context<Self>,
    ) {
        if let Some(overrides) = overrides {
            self.preference_overrides = overrides;
        }
        self.session_highlight_override = highlight;
        self.set_preferences(preferences, cx);
    }

    pub fn set_session_highlight_override(
        &mut self,
        highlight_override: Option<TerminalHighlightRuleSetOverride>,
        application_preferences: TerminalUiPreferences,
        cx: &mut Context<Self>,
    ) {
        // Session-only state is retained by this pane and is discarded with
        // the pane without mutating the shared SSH node or saved connection.
        self.session_highlight_override = highlight_override;
        self.set_preferences(application_preferences, cx);
    }

    pub fn set_preference_overrides(
        &mut self,
        preference_overrides: TerminalUiPreferenceOverrides,
        application_preferences: TerminalUiPreferences,
        cx: &mut Context<Self>,
    ) {
        // A saved host edit changes only this session-owned protocol behavior;
        // all unrelated visual preferences continue to come from the app.
        self.preference_overrides = preference_overrides;
        self.set_preferences(application_preferences, cx);
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus_handle, cx);
    }

    pub fn shutdown(&mut self) {
        self.stop_line_paste();
        let mut terminal = self.terminal.lock();
        // A shell IDE owns this exact PTY until its agent has restored the shell.
        // Removing the pane relinquishes its Arc; it must not cancel the IDE lease.
        if !terminal.shell_channel_owned() {
            terminal.shutdown();
        }
    }

    pub fn lifecycle(&self) -> TerminalLifecycle {
        self.terminal.lock().lifecycle()
    }

    pub fn set_discovery_reopen_label(&mut self, label: String, cx: &mut Context<Self>) {
        self.discovery_reopen_label = Some(label);
        cx.notify();
    }

    pub fn can_reconnect_ssh(&self) -> bool {
        (self.session_kind == TerminalSessionKind::SshPty || self.discovery_reopen_label.is_some())
            && self.terminal_exited
            && self.ssh_reconnect_state == SshReconnectState::Idle
    }

    pub fn ssh_reconnect_starting(&self) -> bool {
        self.ssh_reconnect_state == SshReconnectState::StartingShell
    }

    fn ssh_reconnect_pending(&self) -> bool {
        self.ssh_reconnect_state != SshReconnectState::Idle
    }

    pub fn set_ssh_reconnect_pending(&mut self, pending: bool, cx: &mut Context<Self>) {
        if pending {
            self.retire_inference();
            self.invalidate_drop_fallback_state();
        }
        self.ssh_reconnect_state = if pending {
            SshReconnectState::WaitingForConnection
        } else {
            SshReconnectState::Idle
        };
        cx.notify();
    }

    /// Clears the queued-reconnect wait state, leaving a shell that already
    /// started untouched. Returns whether the pane was still waiting.
    pub fn clear_ssh_reconnect_waiting(&mut self, cx: &mut Context<Self>) -> bool {
        if self.ssh_reconnect_state != SshReconnectState::WaitingForConnection {
            return false;
        }
        self.set_ssh_reconnect_pending(false, cx);
        true
    }

    pub fn reconnect_discovery_pty(
        &mut self,
        config: LocalPtyConfig,
        cx: &mut Context<Self>,
    ) -> Result<SharedTerminalSession> {
        anyhow::ensure!(
            self.discovery_reopen_label.is_some(),
            "Expected a discovery terminal"
        );
        let next = Self::local_shared_session_with_previous(
            config,
            &self.preferences,
            Some(&self.terminal.lock()),
        )?;
        {
            let mut terminal = next.lock();
            terminal.set_palette(self.preferences.theme.palette());
            terminal.set_unicode_width_policy(self.preferences.unicode_width_policy);
            terminal.set_legacy_keys(oxideterm_gpui_terminal_view::input::legacy_keys(
                self.preferences.backspace_sequence,
                self.preferences.delete_sequence,
            ));
            if self.preferences.emulation_mode != oxideterm_terminal::TerminalEmulationMode::Auto {
                terminal.set_emulation_mode(self.preferences.emulation_mode);
            }
            terminal.set_focused(self.focused)?;
            self.kitty_file_transmission = terminal.kitty_file_transmission_control();
        }
        if let Some(recorder) = self
            .recorder
            .as_ref()
            .filter(|r| r.status().state == TerminalRecordingState::Recording)
        {
            next.lock().set_manual_recording(Some(recorder.feed()))?;
        }
        self.shell_properties.clear();
        self.reported_keys.clear();
        self.command_fact_ledger.interrupt_audit_commands();
        self.reset_command_marks_for_terminal_reset();
        self.terminal = next.clone();
        self.image_cache.reset_session();
        self.snapshot.images.clear();
        self.smooth_scroll_snapshot_cache = None;
        self.command_folding.release_snapshot();
        self.long_line_view.snapshot = None;
        self.layout_cache.borrow_mut().clear();
        self.render_transport = Default::default();
        self.ssh_reconnect_generation = self.ssh_reconnect_generation.wrapping_add(1);
        self.sync_terminal_output_events_enabled();
        self.handle_terminal_event(TerminalEvent::SessionRestarted, cx);
        let _ = self.scheduler_wake_sender.try_send(());
        cx.notify();
        Ok(next)
    }

    pub fn reconnect_ssh(
        &mut self,
        config: SshSessionConfig,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.stop_line_paste();
        self.retire_inference();
        self.invalidate_drop_fallback_state();
        if let Err(error) = self.terminal.lock().reconnect_ssh(config) {
            tracing::warn!(
                session_kind = ?self.session_kind,
                reconnect_generation = self.ssh_reconnect_generation,
                error = %format!("{error:#}"),
                "failed to reconnect SSH terminal pane"
            );
            return Err(error);
        }
        self.ssh_reconnect_generation = self.ssh_reconnect_generation.wrapping_add(1);
        if let Some(recorder) = self
            .recorder
            .as_ref()
            .filter(|r| r.status().state == TerminalRecordingState::Recording)
        {
            self.terminal
                .lock()
                .set_manual_recording(Some(recorder.feed()))?;
        }
        self.ssh_reconnect_state = SshReconnectState::StartingShell;
        self.term_type_override_pending_reconnect = false;
        if self.preferences.emulation_mode != oxideterm_terminal::TerminalEmulationMode::Auto {
            self.terminal
                .lock()
                .set_emulation_mode(self.preferences.emulation_mode);
        }
        tracing::info!(
            session_kind = ?self.session_kind,
            reconnect_generation = self.ssh_reconnect_generation,
            "reconnecting SSH terminal pane"
        );
        let _ = self.scheduler_wake_sender.try_send(());
        cx.notify();
        Ok(())
    }

    pub fn ssh_reconnect_generation(&self) -> u64 {
        self.ssh_reconnect_generation
    }

    pub fn session_kind(&self) -> TerminalSessionKind {
        self.session_kind
    }

    pub fn audit_context(&self) -> Option<oxideterm_audit::AuditContext> {
        self.terminal.lock().audit_context()
    }

    pub fn is_tmux_control_mode(&self) -> bool {
        // Control mode changes the command target semantics while retaining the
        // transport session kind, so callers need an explicit runtime signal.
        self.terminal.lock().tmux_state().is_some()
    }

    pub fn is_serial_transport(&self) -> bool {
        self.serial_session_config.is_some()
    }

    pub fn is_ble_transport(&self) -> bool {
        self.ble_session_config.is_some()
    }

    pub fn ble_status(&self) -> Option<TerminalBleStatus> {
        self.ble_session_config.as_ref()?;
        self.ble_status_for(&self.terminal.lock())
    }

    fn ble_status_for(&self, terminal: &TerminalSession) -> Option<TerminalBleStatus> {
        let config = self.ble_session_config.clone()?;
        Some(TerminalBleStatus {
            config,
            lifecycle: terminal.lifecycle(),
            connection_status: terminal.ble_connection_status().unwrap_or_default(),
            runtime_options: terminal.serial_runtime_options().unwrap_or_default(),
            negotiated_mtu: terminal.ble_negotiated_mtu(),
        })
    }

    pub fn serial_status(&self) -> Option<TerminalSerialStatus> {
        self.serial_session_config.as_ref()?;
        self.serial_status_for(&self.terminal.lock())
    }

    fn serial_status_for(&self, terminal: &TerminalSession) -> Option<TerminalSerialStatus> {
        let config = self.serial_session_config.clone()?;
        Some(TerminalSerialStatus {
            config,
            lifecycle: terminal.lifecycle(),
            control_state: terminal.serial_control_state().unwrap_or_default(),
            runtime_options: terminal.serial_runtime_options().unwrap_or_default(),
            port_available: self.serial_port_available,
            // Reconnect is workspace-owned because it must allocate a fresh tab and pane.
            can_reconnect: false,
        })
    }

    pub fn apply_serial_action(
        &mut self,
        action: TerminalSerialAction,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        if !self.is_serial_transport() {
            return Err("The selected terminal is not a serial session.".to_string());
        }
        match action {
            TerminalSerialAction::RefreshPortPresence => {
                self.refresh_serial_port_presence(cx);
            }
            TerminalSerialAction::SendBreak => {
                self.terminal
                    .lock()
                    .send_serial_break()
                    .map_err(|error| error.to_string())?;
                cx.notify();
            }
            TerminalSerialAction::SetDataTerminalReady(asserted) => {
                self.terminal
                    .lock()
                    .set_serial_control_line(SerialControlLine::DataTerminalReady, asserted)
                    .map_err(|error| error.to_string())?;
                cx.notify();
            }
            TerminalSerialAction::SetRequestToSend(asserted) => {
                self.terminal
                    .lock()
                    .set_serial_control_line(SerialControlLine::RequestToSend, asserted)
                    .map_err(|error| error.to_string())?;
                cx.notify();
            }
            TerminalSerialAction::SetLocalEcho(enabled) => {
                let mut options = self
                    .terminal
                    .lock()
                    .serial_runtime_options()
                    .ok_or_else(|| "Serial runtime options are unavailable.".to_string())?;
                options.local_echo = enabled;
                self.update_serial_runtime_options(options, cx)?;
            }
            TerminalSerialAction::SetLineEnding(line_ending) => {
                let mut options = self
                    .terminal
                    .lock()
                    .serial_runtime_options()
                    .ok_or_else(|| "Serial runtime options are unavailable.".to_string())?;
                options.line_ending = line_ending;
                self.update_serial_runtime_options(options, cx)?;
            }
            TerminalSerialAction::SetOutputLineEnding(line_ending) => {
                let mut options = self
                    .terminal
                    .lock()
                    .serial_runtime_options()
                    .ok_or_else(|| "Serial runtime options are unavailable.".to_string())?;
                options.output_line_ending = line_ending;
                self.update_serial_runtime_options(options, cx)?;
            }
            TerminalSerialAction::SetDisplayMode(display_mode) => {
                let mut options = self
                    .terminal
                    .lock()
                    .serial_runtime_options()
                    .ok_or_else(|| "Serial runtime options are unavailable.".to_string())?;
                options.display_mode = display_mode;
                self.update_serial_runtime_options(options, cx)?;
            }
            TerminalSerialAction::SetSendMode(send_mode) => {
                let mut options = self
                    .terminal
                    .lock()
                    .serial_runtime_options()
                    .ok_or_else(|| "Serial runtime options are unavailable.".to_string())?;
                options.send_mode = send_mode;
                self.update_serial_runtime_options(options, cx)?;
            }
        }
        Ok(())
    }

    pub fn apply_telnet_action(
        &mut self,
        action: TerminalTelnetAction,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        // Reuse the pane-owned backend so AI control cannot create a parallel socket.
        if self.session_kind() != TerminalSessionKind::Telnet {
            return Err("The selected terminal is not a Telnet session.".to_string());
        }
        match action {
            TerminalTelnetAction::SendControl(command) => {
                self.terminal
                    .lock()
                    .send_telnet_control(command)
                    .map_err(|error| error.to_string())?;
            }
        }
        cx.notify();
        Ok(())
    }

    fn refresh_serial_port_presence(&mut self, cx: &mut Context<Self>) {
        let Some(config) = self.serial_session_config.as_ref() else {
            return;
        };
        let expected = config.port_path.trim().to_ascii_lowercase();
        let scan = cx.background_executor().spawn(async move {
            serial_list_ports().ok().map(|ports| {
                ports
                    .iter()
                    .any(|port| port.port_path.trim().eq_ignore_ascii_case(&expected))
            })
        });
        self.serial_presence_scan = Some(cx.spawn(async move |weak, cx| {
            let result = scan.await;
            let _ = weak.update(cx, |pane, cx| {
                pane.serial_port_available = result;
                cx.notify();
            });
        }));
    }

    fn set_serial_control_line(
        &mut self,
        line: SerialControlLine,
        asserted: bool,
        cx: &mut Context<Self>,
    ) {
        if self
            .terminal
            .lock()
            .set_serial_control_line(line, asserted)
            .is_ok()
        {
            cx.notify();
        }
    }

    fn send_serial_break(&mut self, cx: &mut Context<Self>) {
        if self.terminal.lock().send_serial_break().is_ok() {
            cx.notify();
        }
    }

    fn set_serial_runtime_options(
        &mut self,
        options: SerialRuntimeOptions,
        cx: &mut Context<Self>,
    ) {
        let _ = self.update_serial_runtime_options(options, cx);
    }

    fn update_serial_runtime_options(
        &mut self,
        options: SerialRuntimeOptions,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let previous_options = {
            let mut terminal = self.terminal.lock();
            let previous_options = terminal.serial_runtime_options();
            terminal
                .set_serial_runtime_options(options)
                .map_err(|error| error.to_string())?;
            previous_options
        };
        if let Some(config) = self.serial_session_config.as_mut() {
            config.runtime_options = options;
        }
        if let Some(config) = self.ble_session_config.as_mut() {
            config.runtime_options = options;
        }
        if previous_options.is_some_and(|previous| {
            previous.display_mode != options.display_mode || previous.send_mode != options.send_mode
        }) {
            // A draft reconstructed as text cannot survive an opaque-input mode change.
            self.reset_history_input();
        }
        if let Some(previous) = previous_options
            && (previous.line_ending != options.line_ending
                || previous.output_line_ending != options.output_line_ending
                || previous.send_mode != options.send_mode
                || previous.display_mode != options.display_mode
                || previous.local_echo != options.local_echo)
            && (self.is_serial_transport() || self.is_ble_transport())
        {
            cx.emit(TerminalPaneEvent::SerialRuntimeOptionsChanged { options });
        }
        cx.notify();
        Ok(())
    }

    fn cycle_serial_send_mode(&mut self, cx: &mut Context<Self>) {
        let Some(mut options) = self.terminal.lock().serial_runtime_options() else {
            return;
        };
        options.send_mode = match options.send_mode {
            SerialSendMode::Text => SerialSendMode::Hex,
            SerialSendMode::Hex => SerialSendMode::Text,
        };
        self.set_serial_runtime_options(options, cx);
    }

    fn cycle_serial_display_mode(&mut self, cx: &mut Context<Self>) {
        let Some(mut options) = self.terminal.lock().serial_runtime_options() else {
            return;
        };
        options.display_mode = match options.display_mode {
            SerialDisplayMode::Text => SerialDisplayMode::Hex,
            SerialDisplayMode::Hex => SerialDisplayMode::Mixed,
            SerialDisplayMode::Mixed => SerialDisplayMode::Text,
        };
        self.set_serial_runtime_options(options, cx);
    }

    fn cycle_serial_line_ending(&mut self, cx: &mut Context<Self>) {
        let Some(mut options) = self.terminal.lock().serial_runtime_options() else {
            return;
        };
        options.line_ending = match options.line_ending {
            SerialLineEnding::None => SerialLineEnding::Lf,
            SerialLineEnding::Lf => SerialLineEnding::CrLf,
            SerialLineEnding::CrLf => SerialLineEnding::Cr,
            SerialLineEnding::Cr => SerialLineEnding::None,
        };
        self.set_serial_runtime_options(options, cx);
    }

    fn cycle_telnet_line_ending(&mut self, output: bool, cx: &mut Context<Self>) {
        let mut terminal = self.terminal.lock();
        let Some(mut options) = terminal.telnet_line_endings() else {
            return;
        };
        let value = if output {
            &mut options.output
        } else {
            &mut options.input
        };
        *value = match *value {
            SerialLineEnding::None => SerialLineEnding::Lf,
            SerialLineEnding::Lf => SerialLineEnding::CrLf,
            SerialLineEnding::CrLf => SerialLineEnding::Cr,
            SerialLineEnding::Cr => SerialLineEnding::None,
        };
        if let Err(error) = terminal.set_telnet_line_endings(options) {
            if let Some(sink) = &self.preferences.notice_sink {
                sink(TerminalNotice {
                    title: self.preferences.serial_control_labels.line_ending.clone(),
                    description: Some(error.to_string()),
                    status_text: None,
                    progress: None,
                    variant: TerminalNoticeVariant::Error,
                });
            }
            return;
        }
        drop(terminal);
        cx.emit(TerminalPaneEvent::TelnetLineEndingsChanged {
            input: (!output).then_some(options.input),
            output: output.then_some(options.output),
        });
        cx.notify();
    }

    fn cycle_serial_output_line_ending(&mut self, cx: &mut Context<Self>) {
        let Some(mut options) = self.terminal.lock().serial_runtime_options() else {
            return;
        };
        options.output_line_ending = match options.output_line_ending {
            SerialLineEnding::None => SerialLineEnding::Lf,
            SerialLineEnding::Lf => SerialLineEnding::CrLf,
            SerialLineEnding::CrLf => SerialLineEnding::Cr,
            SerialLineEnding::Cr => SerialLineEnding::None,
        };
        self.set_serial_runtime_options(options, cx);
    }

    fn toggle_serial_local_echo(&mut self, cx: &mut Context<Self>) {
        let Some(mut options) = self.terminal.lock().serial_runtime_options() else {
            return;
        };
        options.local_echo = !options.local_echo;
        self.set_serial_runtime_options(options, cx);
    }

    /// Replaces the embedder-pushed toolbar chips. Only pushes that actually
    /// change the specs notify, so wholesale workspace syncs stay cheap.
    pub fn set_toolbar_actions(
        &mut self,
        actions: Vec<TerminalToolbarActionSpec>,
        cx: &mut Context<Self>,
    ) {
        if self.toolbar_actions == actions {
            return;
        }
        self.toolbar_actions = actions;
        cx.notify();
    }

    pub fn can_open_shell_ide(&self) -> bool {
        self.can_open_shell_ide_for(&self.terminal.lock())
    }

    fn can_open_shell_ide_for(&self, terminal: &TerminalSession) -> bool {
        match self.session_kind {
            TerminalSessionKind::LocalPty => terminal.is_interactive(),
            TerminalSessionKind::SshPty => terminal
                .ssh_connection_handle()
                .is_none_or(|connection| connection.allows_additional_channels()),
            _ => false,
        }
    }

    pub fn supports_encoding_switch(&self) -> bool {
        !self.recording_playback
            && !matches!(
                self.session_kind,
                TerminalSessionKind::Mosh
                    | TerminalSessionKind::Et
                    | TerminalSessionKind::SftpConsole
            )
    }

    pub fn terminal_encoding(&self) -> oxideterm_terminal::TerminalEncoding {
        self.preferences.terminal_encoding
    }

    pub fn supports_emulation_switch(&self) -> bool {
        !self.recording_playback && !matches!(self.session_kind, TerminalSessionKind::Mosh)
    }

    pub fn emulation_mode(&self) -> oxideterm_terminal::TerminalEmulationMode {
        self.preferences.emulation_mode
    }

    pub fn set_session_emulation_mode(
        &mut self,
        mode: oxideterm_terminal::TerminalEmulationMode,
        cx: &mut Context<Self>,
    ) {
        if !self.supports_emulation_switch() {
            return;
        }
        self.session_emulation_override = Some(mode);
        if self.preferences.emulation_mode != mode {
            self.preferences.emulation_mode = mode;
            self.terminal.lock().set_emulation_mode(mode);
        }
        cx.notify();
    }

    pub fn supports_term_type_override(&self) -> bool {
        !self.recording_playback
            && matches!(
                self.session_kind,
                TerminalSessionKind::SshPty
                    | TerminalSessionKind::LocalPty
                    | TerminalSessionKind::Telnet
                    | TerminalSessionKind::ContainerExec
                    | TerminalSessionKind::Et
            )
    }

    pub fn effective_term_type(&self) -> &str {
        self.session_term_type_override
            .as_ref()
            .and_then(|override_val| override_val.as_deref())
            .or(self.preferences.term_type.as_deref())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("xterm-256color")
    }

    pub fn session_term_type_override(&self) -> Option<Option<&str>> {
        self.session_term_type_override
            .as_ref()
            .map(|value| value.as_deref())
    }

    pub fn term_type_override_pending_reconnect(&self) -> bool {
        self.term_type_override_pending_reconnect
    }

    pub fn set_session_term_type_override(
        &mut self,
        term_type: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if !self.supports_term_type_override() {
            return;
        }
        let normalized = term_type
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty());
        let previous = self.effective_term_type().to_owned();
        self.session_term_type_override = Some(normalized.clone());
        self.preferences.term_type = normalized;
        let next = self.effective_term_type();
        if next != previous {
            self.term_type_override_pending_reconnect = true;
        }
        cx.notify();
    }

    pub fn clear_term_type_override_pending_reconnect(&mut self, cx: &mut Context<Self>) {
        if self.term_type_override_pending_reconnect {
            self.term_type_override_pending_reconnect = false;
            cx.notify();
        }
    }

    pub fn buffer_text(&self) -> Zeroizing<String> {
        Zeroizing::new(self.terminal.lock().buffer_text())
    }

    pub fn encoding_hint(&self) -> Option<&oxideterm_terminal::EncodingHint> {
        self.encoding_hint.as_ref()
    }

    pub fn set_session_encoding(
        &mut self,
        encoding: oxideterm_terminal::TerminalEncoding,
        cx: &mut Context<Self>,
    ) {
        if !self.supports_encoding_switch() {
            return;
        }
        self.session_encoding_override = Some(encoding);
        self.encoding_hint = None;
        if encoding.is_utf8() {
            // Allow a fresh mismatch hint if the user switches back to UTF-8.
            self.encoding_hint_dismissed = false;
        }
        if self.preferences.terminal_encoding != encoding {
            self.preferences.terminal_encoding = encoding;
            self.terminal.lock().set_encoding(encoding);
        }
        cx.notify();
    }

    pub fn dismiss_encoding_hint(&mut self, cx: &mut Context<Self>) {
        self.encoding_hint = None;
        self.encoding_hint_dismissed = true;
        cx.notify();
    }

    pub fn ssh_connection_handle(&self) -> Option<SshConnectionHandle> {
        self.terminal.lock().ssh_connection_handle()
    }

    pub fn set_search_query(
        &mut self,
        query: Option<String>,
        selected_match: Option<usize>,
        cx: &mut Context<Self>,
    ) -> TerminalSearchStatus {
        self.set_search_query_with_options(query, self.search_options, selected_match, cx)
    }

    pub fn set_search_query_with_options(
        &mut self,
        query: Option<String>,
        options: oxideterm_terminal::TerminalSearchOptions,
        selected_match: Option<usize>,
        cx: &mut Context<Self>,
    ) -> TerminalSearchStatus {
        self.cancel_search_refresh();
        self.cancel_search_reveal();
        self.search_options = options;
        let compiled = query
            .as_deref()
            .filter(|query| !query.is_empty())
            .map(|query| oxideterm_terminal::TerminalSearchQuery::new(query, options));
        self.search_invalid_regex = compiled.as_ref().is_some_and(Result::is_err);
        self.search_pattern = compiled.and_then(Result::ok).map(Arc::new);
        self.search_query = query;
        self.selected_search_match = selected_match.or(Some(0));
        self.pending_search_reveal = Some(SearchReveal::Nearest);
        self.search_navigation_needs_viewport_anchor = false;
        self.schedule_search_refresh(cx);
        cx.notify();
        self.search_status()
    }

    pub fn select_next_search_result(
        &mut self,
        forward: bool,
        cx: &mut Context<Self>,
    ) -> TerminalSearchStatus {
        self.select_next_search_match(forward, cx);
        self.search_status()
    }

    pub fn search_status(&self) -> TerminalSearchStatus {
        let match_count = self.search_match_count();
        TerminalSearchStatus {
            query: self.search_query.clone(),
            active_match: self
                .selected_search_match
                .filter(|index| *index < match_count),
            match_count,
            invalid_regex: self.search_invalid_regex,
        }
    }

    fn search_match_count(&self) -> usize {
        self.search_cache
            .as_ref()
            .filter(|cache| {
                self.search_query
                    .as_deref()
                    .is_some_and(|query| cache.is_current(query, self.terminal_content_revision))
            })
            .map(|cache| cache.matches.len())
            .unwrap_or_default()
    }

    fn mark_terminal_content_changed(&mut self, cx: &mut Context<Self>) {
        self.clear_terminal_interactions(cx);
        self.selection_highlight_cache = None;
        self.memory_stats_dirty = true;
        self.terminal_content_revision = self.terminal_content_revision.wrapping_add(1).max(1);
        if self
            .search_pattern
            .as_ref()
            .is_some_and(|p| p.is_advanced())
        {
            return;
        }
        self.search_cache = None;
        self.schedule_search_refresh(cx);
    }

    fn cancel_search_refresh(&mut self) {
        if self.search_task.is_some() {
            self.search_generation.fetch_add(1, Ordering::AcqRel);
            self.search_task = None;
        }
        self.search_cache = None;
    }

    fn schedule_search_refresh(&mut self, cx: &mut Context<Self>) {
        // Output joins the pending refresh instead of postponing it indefinitely.
        // Query changes cancel the task before scheduling a replacement.
        if self.search_task.is_some() {
            return;
        }
        let Some(query) = self.search_query.as_ref().filter(|query| !query.is_empty()) else {
            self.search_cache = None;
            self.selected_search_match = None;
            self.pending_search_reveal = None;
            return;
        };
        if !self.is_presented() {
            return;
        }
        let Some(pattern) = self.search_pattern.clone() else {
            return;
        };
        let advanced = pattern.is_advanced();
        let query = query.clone();
        let generation = self.search_generation.load(Ordering::Acquire);
        let cancellation = self.search_generation.clone();
        self.search_task = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(TERMINAL_SEARCH_DEBOUNCE)
                .await;
            if cancellation.load(Ordering::Acquire) != generation {
                return;
            }
            let Ok((terminal, content_revision)) = weak.update(cx, |this, _| {
                (this.terminal.clone(), this.terminal_content_revision)
            }) else {
                return;
            };
            let search_task = cx.background_executor().spawn(async move {
                let started = Instant::now();
                let is_cancelled = || cancellation.load(Ordering::Acquire) != generation;
                let source = terminal.lock().search_source()?;
                let (matches, limited) = if advanced {
                    let result = source.search(&pattern, &is_cancelled);
                    if is_cancelled() {
                        return None;
                    }
                    let limited = result.limit_error.is_some();
                    (source.resolve_search_result(result), limited)
                } else {
                    (source.search_compiled(&pattern, &is_cancelled), false)
                };
                if is_cancelled() {
                    return None;
                }
                let current = terminal.lock().search_source()?;
                let resolved = source
                    .same_grid(&current)
                    .then(|| Arc::<[TerminalSearchMatch]>::from(matches));
                Some((resolved, limited, started.elapsed()))
            });
            let result = search_task.await;
            let _ = weak.update(cx, |this, cx| {
                if this.search_generation.load(Ordering::Acquire) != generation
                    || this.search_query.as_deref() != Some(query.as_str())
                {
                    return;
                }
                this.search_task = None;
                let Some((matches, limited, elapsed)) = result else {
                    return;
                };
                this.search_invalid_regex = limited;
                let Some(matches) = matches else {
                    if !advanced {
                        this.schedule_search_refresh(cx);
                    } else {
                        cx.emit(TerminalPaneEvent::SearchStatusChanged);
                        cx.notify();
                    }
                    return;
                };
                let dirty = this.terminal_content_revision != content_revision;
                this.search_cache = Some(TerminalSearchCache {
                    query,
                    content_revision: (!advanced).then_some(this.terminal_content_revision),
                    matches: matches.clone(),
                });
                this.render_stats.search_micros =
                    elapsed.as_micros().min(u128::from(u64::MAX)) as u64;
                this.selected_search_match = if matches.is_empty() {
                    None
                } else if this.pending_search_reveal == Some(SearchReveal::Nearest) {
                    let snapshot = this.terminal.lock().snapshot_consuming_damage();
                    this.snapshot = this.stamp_snapshot(snapshot);
                    this.nearest_search_match(&matches)
                } else {
                    this.selected_search_match
                        .or(Some(0))
                        .filter(|index| *index < matches.len())
                };
                // Refreshing highlights must not override a user's viewport. Only a new
                // query requests a reveal, and manual scrolling cancels that request.
                if this.pending_search_reveal.take().is_some() {
                    this.scroll_to_selected_search_match(cx);
                }
                cx.emit(TerminalPaneEvent::SearchStatusChanged);
                cx.notify();
                if dirty && !advanced {
                    this.schedule_search_refresh(cx);
                }
            });
        }));
    }

    fn current_search_matches(&self) -> Arc<[TerminalSearchMatch]> {
        self.search_cache
            .as_ref()
            .filter(|cache| {
                self.search_query
                    .as_deref()
                    .is_some_and(|query| cache.is_current(query, self.terminal_content_revision))
            })
            .map(|cache| cache.matches.clone())
            .unwrap_or_else(|| Arc::from([]))
    }

    pub fn copy_to_clipboard(&mut self, cx: &mut Context<Self>) {
        self.copy_from_platform_shortcut(cx);
    }

    pub fn has_selection(&self) -> bool {
        self.selection
            .is_some_and(|selection| !selection.is_empty())
    }

    pub fn paste_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.stop_line_paste();
        let secret_entry = self.input_answers_privilege_prompt(text.as_bytes());
        if self.paste_text_without_broadcast(text, false, cx) && !secret_entry {
            self.broadcast_user_input(TerminalBroadcastInputKind::Paste, text.as_bytes(), cx);
        }
    }

    /// Pastes text into this pane only, without broadcasting to synced panes.
    pub fn paste_text_to_self(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        self.paste_text_without_broadcast(text, false, cx)
    }

    fn paste_text_without_broadcast(
        &mut self,
        text: &str,
        submit_line_ending: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.terminal_accepts_input() || (submit_line_ending && self.ai_waiting_for_secret()) {
            return false;
        }
        let Some(bytes) = self.apply_plugin_input_interceptor(text.as_bytes(), cx) else {
            return false;
        };
        let mode = self.terminal.lock().mode();
        self.delete_free_type_selection_if_active(mode, cx);
        let now = Instant::now();
        // Privilege input classification runs before command tracking so a password answer never
        // becomes a command merely because it arrived through the clipboard path.
        let privilege_observation = self.observe_privilege_input("paste", &bytes, now, cx);
        let text = std::str::from_utf8(&bytes);
        let trackable_single_line_paste = text.ok().filter(|text| !text.contains(['\r', '\n']));
        // Line paste sends a real terminator outside the bracketed body.
        // A final fragment without one stays in the editor until the user submits it.
        let paste_submits = (submit_line_ending || !mode.contains(TermMode::BRACKETED_PASTE))
            && text.is_ok_and(|text| {
                text.strip_suffix("\r\n")
                    .or_else(|| text.strip_suffix(['\r', '\n']))
                    .is_some_and(|line| !line.contains(['\r', '\n']))
            });
        if privilege_observation != PrivilegeInputObservation::SecretEntry
            && (trackable_single_line_paste.is_some() || paste_submits)
        {
            self.arm_command_inference(&bytes);
        } else {
            self.clear_inference_input();
        }
        let result = match text {
            Ok(text) if submit_line_ending => self.terminal.lock().paste_line(text),
            Ok(text) => self.terminal.lock().paste_text(text),
            Err(_) => self.terminal.lock().write_protocol_bytes(&bytes),
        };
        if let Err(error) = &result {
            self.report_transport_pressure(error);
        } else {
            self.restore_live_output_after_user_input();
            cx.emit(TerminalPaneEvent::InputActivity);
            if privilege_observation == PrivilegeInputObservation::SecretEntry {
                self.reset_history_input();
            } else {
                self.observe_inference_input(&bytes, mode);
                if let Some(text) = trackable_single_line_paste {
                    self.observe_autosuggest_input_bytes(text.as_bytes(), cx);
                } else {
                    self.reset_history_input();
                }
            }
            self.last_terminal_input = Instant::now();
            self.reset_cursor_blink(cx);
            cx.notify();
            return true;
        }
        false
    }

    pub fn take_dropped_external_paths(&mut self) -> Vec<std::path::PathBuf> {
        std::mem::take(&mut self.dropped_external_paths)
    }

    pub fn take_pasted_clipboard_image(&mut self) -> Option<TerminalClipboardImage> {
        self.pending_clipboard_image.take()
    }

    pub fn send_command_line(&mut self, command: &str, cx: &mut Context<Self>) -> bool {
        if command.trim().is_empty() {
            return false;
        }
        let mut input = Zeroizing::new(command.replace("\r\n", "\r").replace('\n', "\r"));
        input.push('\r');
        if !self.send_text(&input, cx) {
            return false;
        }
        if self.observe_privilege_input("command-line", input.as_bytes(), Instant::now(), cx)
            != PrivilegeInputObservation::SecretEntry
        {
            self.observe_autosuggest_input_bytes(input.as_bytes(), cx);
        } else {
            self.reset_history_input();
            self.autosuggest_prompt_active = false;
        }
        true
    }

    pub fn send_ai_command_line(
        &mut self,
        command: &str,
        cx: &mut Context<Self>,
    ) -> Result<Option<String>> {
        // Capture the prompt before a fast echo can change it. A failed write
        // must not leave a pending command waiting for output that never came.
        let id = self.begin_command_mark(command, TerminalCommandMarkDetectionSource::Ai, cx);
        if !self.send_command_line(command, cx) {
            if id.is_some() {
                self.invalidate_open_marks(TerminalCommandMarkClosedBy::Unknown);
            }
            anyhow::bail!("Terminal command write failed");
        }
        Ok(id)
    }

    pub fn send_command_line_with_mark(
        &mut self,
        command: &str,
        source: TerminalCommandMarkDetectionSource,
        parent_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> bool {
        let audit_source = match source {
            TerminalCommandMarkDetectionSource::QuickCommand => {
                oxideterm_audit::AuditSource::QuickCommand
            }
            TerminalCommandMarkDetectionSource::Broadcast => {
                oxideterm_audit::AuditSource::Broadcast
            }
            TerminalCommandMarkDetectionSource::CommandBar => {
                oxideterm_audit::AuditSource::CommandBar
            }
            TerminalCommandMarkDetectionSource::Ai => oxideterm_audit::AuditSource::Ai,
            _ => oxideterm_audit::AuditSource::User,
        };
        let secret_reply = self.input_answers_privilege_prompt(command.as_bytes());
        if !self.send_command_line(command, cx) {
            self.command_fact_ledger
                .set_audit_context(self.terminal.lock().audit_context());
            self.command_fact_ledger
                .record_dispatch(None, parent_id, audit_source, false);
            return false;
        }
        if secret_reply {
            return true;
        }
        let command_id = self.begin_command_mark_with_parent(command, source, parent_id, cx);
        if command_id.is_none() {
            let mut audit = self.terminal.lock().audit_context();
            if let (Some(context), Some(parent_id)) = (&mut audit, parent_id) {
                context.parent_id = Some(parent_id.to_string());
            }
            self.command_fact_ledger.set_audit_context(audit);
        }
        self.command_fact_ledger.record_dispatch(
            command_id.as_deref(),
            parent_id,
            audit_source,
            true,
        );
        true
    }

    pub fn send_command_sender_line(&mut self, line: &str, cx: &mut Context<Self>) -> bool {
        let mut input = zeroize::Zeroizing::new(line.replace("\r\n", "\r").replace('\n', "\r"));
        input.push('\r');
        self.send_command_sender_text(&input, true, cx)
    }

    pub fn send_command_sender_text_chunk(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        if text.is_empty() {
            return false;
        }
        self.send_command_sender_text(text, false, cx)
    }

    pub fn send_trigger_text(
        &mut self,
        text: &str,
        append_enter: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(input) = terminal_trigger_input(text, append_enter) else {
            return false;
        };
        if !self.terminal_accepts_input() {
            return false;
        }

        // Trigger captures bypass plugin interception, broadcast, recording, and command
        // history so remote output cannot escape through an unrelated observer.
        let write_result = {
            let mut terminal = self.terminal.lock();
            if self.input_locked
                || self.shell_ide_preparing
                || self.terminal_exited
                || !terminal.is_interactive()
            {
                return false;
            }
            terminal.write_text(&input)
        };
        if let Err(error) = &write_result {
            self.report_transport_pressure(error);
            return false;
        }

        self.last_terminal_input = Instant::now();
        self.reset_cursor_blink(cx);
        self.restore_live_output_after_user_input();
        cx.notify();
        true
    }

    pub fn set_trigger_rules(
        &mut self,
        rules: Option<Arc<oxideterm_terminal_triggers::CompiledTriggerSet>>,
        cx: &mut Context<Self>,
    ) {
        self.clear_terminal_interactions(cx);
        self.interactive_trigger_rules = rules.clone().filter(|rules| rules.has_interactions());
        self.pending_trigger_matches.clear();
        self.terminal
            .lock()
            .set_trigger_rules(rules.filter(|rules| rules.has_output_triggers()));
    }

    pub fn take_trigger_matches(&mut self) -> Vec<oxideterm_terminal_triggers::TriggerMatched> {
        self.pending_trigger_matches.drain(..).collect()
    }

    pub fn send_command_sender_raw_bytes(&mut self, bytes: &[u8], cx: &mut Context<Self>) -> bool {
        if bytes.is_empty() || !self.terminal_accepts_input() {
            return false;
        }
        let Some(bytes) = self.apply_plugin_input_interceptor(bytes, cx) else {
            return false;
        };
        let secret_reply = self.input_answers_privilege_prompt(&bytes);
        // Hex input is an opaque protocol payload. Recheck lifecycle after the
        // plugin hook, then bypass text recording and command observation.
        let write_result = {
            let mut terminal = self.terminal.lock();
            if self.input_locked
                || self.shell_ide_preparing
                || self.terminal_exited
                || !terminal.is_interactive()
            {
                return false;
            }
            if terminal.kind() == TerminalSessionKind::Serial {
                terminal.send_serial_bytes(&bytes)
            } else {
                terminal.write_protocol_bytes(&bytes)
            }
        };
        if let Err(error) = &write_result {
            self.report_transport_pressure(error);
            if !secret_reply {
                self.audit_terminal_data_send("binary", bytes.len(), false);
            }
            return false;
        }
        if !secret_reply {
            self.audit_terminal_data_send("binary", bytes.len(), true);
        }
        self.last_terminal_input = Instant::now();
        self.reset_cursor_blink(cx);
        self.restore_live_output_after_user_input();
        cx.notify();
        true
    }

    fn send_command_sender_text(
        &mut self,
        text: &str,
        whole_line: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if text.is_empty() || !self.terminal_accepts_input() {
            return false;
        }
        let Some(bytes) = self.apply_plugin_input_interceptor(text.as_bytes(), cx) else {
            return false;
        };
        let intercepted_text = std::str::from_utf8(&bytes);
        // The plugin can run arbitrary code, so the lifecycle check and write
        // must share the same terminal-session lock after interception.
        let write_result = {
            let mut terminal = self.terminal.lock();
            if self.input_locked
                || self.shell_ide_preparing
                || self.terminal_exited
                || !terminal.is_interactive()
            {
                return false;
            }
            match intercepted_text {
                Ok(text) if terminal.kind() == TerminalSessionKind::Serial => {
                    terminal.send_serial_text(text)
                }
                Ok(text) => terminal.write_text(text),
                Err(_) if terminal.kind() == TerminalSessionKind::Serial => {
                    terminal.send_serial_bytes(&bytes)
                }
                Err(_) => terminal.write_protocol_bytes(&bytes),
            }
        };
        if let Err(error) = &write_result {
            self.report_transport_pressure(error);
            if whole_line {
                self.command_fact_ledger
                    .set_audit_context(self.terminal.lock().audit_context());
                self.command_fact_ledger.record_dispatch(
                    None,
                    None,
                    oxideterm_audit::AuditSource::CommandBar,
                    false,
                );
            } else {
                self.audit_terminal_data_send("text_chunk", bytes.len(), false);
            }
            return false;
        }

        // Only a complete, non-secret line gets a tentative command mark;
        // partial and opaque sends remain dispatch records until the shell reports more.
        let privilege =
            self.observe_privilege_input("command-sender-text", &bytes, Instant::now(), cx);
        let at_shell_prompt = self.shell_integration_status.detected
            && self.shell_integration_status.state == ShellIntegrationLifecycleState::Prompt;
        let text_history_input = intercepted_text.is_ok()
            && !self
                .terminal
                .lock()
                .serial_runtime_options()
                .is_some_and(|options| options.send_mode == SerialSendMode::Hex);
        if privilege != PrivilegeInputObservation::SecretEntry && text_history_input {
            self.observe_autosuggest_input_bytes(&bytes, cx);
        } else {
            self.reset_history_input();
            self.autosuggest_prompt_active = false;
        }
        if whole_line && privilege != PrivilegeInputObservation::SecretEntry && at_shell_prompt {
            let command = intercepted_text
                .ok()
                .map(|text| text.trim_end_matches(['\r', '\n']))
                .filter(|text| !text.trim().is_empty());
            if let Some(command) = command {
                let command_id = self.begin_command_mark(
                    command,
                    TerminalCommandMarkDetectionSource::CommandBar,
                    cx,
                );
                self.command_fact_ledger
                    .set_audit_context(self.terminal.lock().audit_context());
                self.command_fact_ledger.record_dispatch(
                    command_id.as_deref(),
                    None,
                    oxideterm_audit::AuditSource::CommandBar,
                    true,
                );
            } else {
                self.audit_terminal_data_send("text_line", bytes.len(), true);
            }
        } else if privilege != PrivilegeInputObservation::SecretEntry {
            self.audit_terminal_data_send(
                if whole_line {
                    "text_line"
                } else {
                    "text_chunk"
                },
                bytes.len(),
                true,
            );
        }
        self.last_terminal_input = Instant::now();
        self.reset_cursor_blink(cx);
        self.restore_live_output_after_user_input();
        cx.notify();
        true
    }

    fn audit_terminal_data_send(&self, mode: &str, input_bytes: usize, sent: bool) {
        let context = self.terminal.lock().audit_context();
        oxideterm_audit::AuditOperation::in_request(
            context.as_ref(),
            oxideterm_audit::AuditCategory::Automation,
            "terminal_data_send",
            Some(&format!("mode={mode}; input_bytes={input_bytes}")),
        )
        .finish(
            if sent {
                oxideterm_audit::AuditOutcome::Sent
            } else {
                oxideterm_audit::AuditOutcome::Failed
            },
            oxideterm_audit::AuditEvidence::Dispatch,
            None,
            None,
        );
    }

    pub fn send_internal_control_command_line(
        &mut self,
        command: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if command.trim().is_empty() || !self.terminal_accepts_input() {
            return false;
        }

        let mut input = command.replace("\r\n", "\r").replace('\n', "\r");
        input.push('\r');
        // Internal control commands are terminal-owned probes. They must not be
        // learned as user history, autosuggest input, privilege commands, or AI
        // context, even though the shell may still echo the bytes visibly.
        if self.terminal.lock().write_text(&input).is_ok() {
            self.last_terminal_input = Instant::now();
            self.reset_cursor_blink(cx);
            cx.notify();
            return true;
        }
        false
    }

    pub fn send_ai_input_bytes(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        if bytes.is_empty() || !self.terminal_accepts_input() {
            return;
        }
        // AI input remains scoped to its selected pane even while the user has
        // interactive terminal broadcasting enabled.
        self.send_user_protocol_bytes_without_broadcast(bytes, cx);
    }

    pub fn send_privilege_secret_input_bytes(
        &mut self,
        bytes: &[u8],
        confirmed_prompt: PrivilegePromptMatch,
        prompt_generation: u64,
        cx: &mut Context<Self>,
    ) -> bool {
        if bytes.is_empty()
            || !self.terminal_accepts_input()
            || self.privilege_prompt_generation() != prompt_generation
        {
            return false;
        }

        // Privilege Prompt Helper writes an explicitly user-confirmed secret
        // directly to the PTY. It must not pass through plugin interception,
        // autosuggest/history observation, AI context, or terminal recording.
        if self.terminal.lock().write_protocol_bytes(bytes).is_ok() {
            let previous_state_generation = self.privilege_prompt_tracker.state_generation();
            self.privilege_prompt_tracker
                .mark_confirmed_secret_filled(confirmed_prompt, Instant::now());
            self.finish_privilege_prompt_tracker_update(previous_state_generation, cx);
            self.clear_privilege_prompt_inline_hint();
            self.last_terminal_input = Instant::now();
            self.reset_cursor_blink(cx);
            cx.notify();
            return true;
        }
        false
    }

    pub fn ai_accepts_input(&self) -> bool {
        // AI terminal tools mirror Tauri's readiness gate before reporting a
        // successful send, instead of letting a closed/non-interactive pane
        // silently drop input.
        self.terminal_accepts_input()
    }

    pub fn set_plugin_input_interceptor(&mut self, interceptor: Option<TerminalInputInterceptor>) {
        self.plugin_input_interceptor = interceptor;
    }

    /// Displays plugin-provided bytes on this pane's screen only. The payload
    /// renders through the session's local-display channel, so it never reaches
    /// the device, the terminal recorder, or the session log.
    pub fn feed_plugin_local_display(&mut self, bytes: &[u8], cx: &mut Context<Self>) -> bool {
        if bytes.is_empty() || !self.terminal_accepts_input() {
            return false;
        }
        // Always retake the snapshot: local display bytes never cross the
        // session output path, so no device event would ever repaint them.
        let snapshot = {
            let mut terminal = self.terminal.lock();
            terminal.feed_local_display(bytes);
            // Prune selection against the published baseline before scrolling
            // to bottom (which replaces pending damage with Full) and consume
            // damage under the same lock so the stamped snapshot is exact.
            if self.snapshot.display_offset == 0 {
                terminal.scroll_to_bottom();
                terminal.snapshot_incremental(&self.snapshot)
            } else {
                let _ = terminal.snapshot_incremental(&self.snapshot);
                terminal.scroll_to_bottom();
                terminal.snapshot_consuming_damage()
            }
        };
        self.clear_smooth_scroll_remainder();
        self.snapshot = self.stamp_snapshot(snapshot);
        self.last_terminal_input = Instant::now();
        self.reset_cursor_blink(cx);
        cx.notify();
        true
    }

    /// Stamps the owning terminal session id used by plugin input hooks.
    pub fn set_plugin_session_id(&mut self, session_id: Option<String>) {
        self.plugin_session_id = session_id;
    }

    pub fn set_input_broadcaster(&mut self, broadcaster: Option<TerminalInputBroadcaster>) {
        self.input_broadcaster = broadcaster.map(|send| {
            let route: RoutedInputBroadcaster = Rc::new(move |kind, bytes, _, cx| {
                send(kind, bytes, cx);
                false
            });
            route
        });
    }

    pub fn set_routed_input_broadcaster(&mut self, broadcaster: Option<RoutedInputBroadcaster>) {
        self.input_broadcaster = broadcaster;
        self.line_paste_broadcast_factory = None;
    }

    pub fn set_line_paste_broadcast_factory(&mut self, factory: LinePasteBroadcastFactory) {
        self.line_paste_broadcast_factory = Some(factory);
    }

    pub fn send_broadcast_input(
        &mut self,
        kind: TerminalBroadcastInputKind,
        bytes: &[u8],
        cx: &mut Context<Self>,
    ) -> bool {
        self.send_broadcast_input_with_parent(kind, bytes, None, cx)
    }

    pub fn send_broadcast_input_with_parent(
        &mut self,
        kind: TerminalBroadcastInputKind,
        bytes: &[u8],
        parent_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.send_routed_input(kind, bytes, None, parent_id, cx)
    }

    pub fn send_routed_input(
        &mut self,
        kind: TerminalBroadcastInputKind,
        bytes: &[u8],
        key: Option<BroadcastKey<'_>>,
        parent_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(key) = key.filter(|key| key.is_release()) {
            return self.release_key(key.stroke, Some(key.source), cx);
        }
        // Mirrored input uses the target pane's normal interception and PTY
        // path, but never re-enters the broadcaster and creates a loop.
        self.broadcast_parent_id = Some(parent_id.unwrap_or_default().to_string());
        self.last_broadcast_mark_id = None;
        let sent = if let Some(key) = key {
            self.deliver_broadcast_key(key, bytes, cx)
        } else {
            match kind {
                TerminalBroadcastInputKind::Protocol => {
                    self.send_user_protocol_bytes_without_broadcast(bytes, cx)
                }
                TerminalBroadcastInputKind::Text => std::str::from_utf8(bytes)
                    .is_ok_and(|text| self.commit_text_without_broadcast(text, cx)),
                TerminalBroadcastInputKind::Paste | TerminalBroadcastInputKind::PasteLine => {
                    std::str::from_utf8(bytes).is_ok_and(|text| {
                        self.paste_text_without_broadcast(
                            text,
                            kind == TerminalBroadcastInputKind::PasteLine,
                            cx,
                        )
                    })
                }
            }
        };
        let command_id = self.last_broadcast_mark_id.take();
        self.broadcast_parent_id = None;
        if parent_id.is_some() {
            self.command_fact_ledger
                .set_audit_context(self.terminal.lock().audit_context());
            self.command_fact_ledger.record_dispatch(
                command_id.as_deref(),
                parent_id,
                oxideterm_audit::AuditSource::Broadcast,
                sent,
            );
        }
        sent
    }

    pub fn set_shell_ide_progress(
        &mut self,
        progress: (String, Option<f32>),
        cx: &mut Context<Self>,
    ) {
        if self.shell_ide_preparing {
            self.shell_ide_progress = Some(progress);
            cx.notify();
        }
    }

    pub fn set_shell_ide_preparing(&mut self, preparing: bool, cx: &mut Context<Self>) {
        if !preparing {
            self.shell_ide_progress = None;
        }
        if self.shell_ide_preparing != preparing {
            if preparing {
                self.stop_line_paste();
            }
            self.shell_ide_preparing = preparing;
            cx.notify();
        }
    }

    pub fn set_input_locked(&mut self, locked: bool, cx: &mut Context<Self>) {
        if self.input_locked == locked {
            return;
        }
        // Tauri TerminalView drops user input while a node is link-down or
        // reconnecting. Keep that readiness gate before plugin hooks so plugins
        // cannot accidentally send input into a standby SSH transport.
        if locked {
            self.stop_line_paste();
        }
        self.input_locked = locked;
        if locked {
            self.reported_keys.clear();
        }
        cx.notify();
    }

    pub fn set_plugin_output_processor(&mut self, processor: Option<TerminalOutputProcessor>) {
        self.terminal.lock().set_output_processor(processor);
    }

    pub fn clear_buffer(&mut self, cx: &mut Context<Self>) {
        // Plugin clearBuffer mirrors Tauri's host-side buffer reset: it must not
        // send Ctrl-L or other bytes to the running shell. The emulator and the
        // command fact ledger are both owned by this pane, so keep the mutation
        // on the GPUI entity thread.
        let (shell_id, snapshot) = {
            let mut terminal = self.terminal.lock();
            let shell_id = terminal.clear_buffer_for_shell();
            (shell_id, terminal.snapshot_consuming_damage())
        };
        self.clear_smooth_scroll_remainder();
        self.snapshot = self.stamp_snapshot(snapshot);
        self.mark_terminal_content_changed(cx);
        self.set_selection(None);
        self.set_search_query(None, None, cx);
        if let Some(id) = shell_id {
            // The backend may have changed focus ahead of the next UI event drain.
            self.focus_shell(id, cx);
            self.clear_host_command_marks();
        }
        cx.notify();
    }

    pub fn paste_from_clipboard(&mut self, cx: &mut Context<Self>) {
        if self.modem_transfer_active() {
            return;
        }
        if let Some(prompt) = self.tmux_prompt.as_mut() {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                prompt
                    .value
                    .extend(text.chars().filter(|character| !character.is_control()));
                cx.notify();
            }
            return;
        }
        self.paste_from_clipboard_after(&[], cx);
    }

    fn paste_from_clipboard_after(&mut self, prefix: &[u8], cx: &mut Context<Self>) {
        if self.paste_editor.is_some() {
            return;
        }
        let Some(clipboard_item) = cx.read_from_clipboard() else {
            return;
        };
        if prefix.is_empty() && self.focused && self.window_active && self.is_presented()
            && !self.is_tmux_control_mode() && self.terminal.lock().mode().contains(TermMode::MIME_PASTE)
            && !clipboard_item.entries().iter().any(|e| matches!(e,gpui::ClipboardEntry::String(s) if self.settings.paste_protection && paste_needs_confirmation(&s.text))) {
            self.offer_paste(clipboard_item,cx);
            return;
        }
        if let Some(text) = clipboard_item.text() {
            if text.is_empty() {
                return;
            }
            if !self.terminal_accepts_input() {
                return;
            }
            if self.settings.paste_protection && paste_needs_confirmation(&text) {
                self.open_paste_editor(Zeroizing::new(text), prefix, cx);
                return;
            }
            if !prefix.is_empty() {
                self.send_user_protocol_bytes(prefix, cx);
            }
            self.paste_text(&text, cx);
            return;
        }
        // Only SSH panes upload image-only clipboard payloads via SFTP; local
        // terminals keep existing behavior so local CLIs can read the clipboard directly.
        if !prefix.is_empty()
            || self.session_kind != TerminalSessionKind::SshPty
            || !self.terminal_accepts_input()
        {
            return;
        }
        let Some(image) = clipboard_item
            .entries()
            .iter()
            .find_map(|entry| match entry {
                gpui::ClipboardEntry::Image(image) if !image.bytes.is_empty() => {
                    Some(TerminalClipboardImage {
                        extension: image.format.extension(),
                        bytes: image.bytes.clone(),
                    })
                }
                _ => None,
            })
        else {
            return;
        };
        self.pending_clipboard_image = Some(image);
        cx.emit(TerminalPaneEvent::ClipboardImagePasted);
    }

    fn resolve_kitty_file_transmission(
        &mut self,
        prompt: &KittyFileTransmissionPrompt,
        allow: bool,
        cx: &mut Context<Self>,
    ) {
        if self.terminal_exited || self.kitty_file_transmission_prompt.as_ref() != Some(prompt) {
            return;
        }
        self.kitty_file_transmission_prompt = None;
        let result = prompt.resolve(allow);
        let labels = &self.preferences.kitty_file_transmission_labels;
        match result {
            Ok(true) if allow => {
                self.emit_kitty_file_transmission_notice(
                    labels.allowed_title.clone(),
                    labels.allowed_description.clone(),
                    TerminalNoticeVariant::Success,
                );
            }
            Err(_) => self.emit_kitty_file_transmission_notice(
                labels.failed_title.clone(),
                labels.failed_description.clone(),
                TerminalNoticeVariant::Error,
            ),
            Ok(_) => {}
        }
        cx.notify();
    }

    fn emit_kitty_file_transmission_notice(
        &self,
        title: String,
        description: String,
        variant: TerminalNoticeVariant,
    ) {
        if let Some(sink) = &self.preferences.notice_sink {
            sink(TerminalNotice {
                title,
                description: Some(description),
                status_text: None,
                progress: None,
                variant,
            });
        }
    }

    fn apply_terminal_drain_activity(
        &mut self,
        report: &TerminalDrainReport,
        now: Instant,
        cx: &mut Context<Self>,
    ) {
        if report.changed || report.drained_bytes > 0 {
            self.last_terminal_activity = now;
            self.terminal_output_generation = self.terminal_output_generation.wrapping_add(1);
        }
        if report.changed {
            self.snapshot_dirty = true;
            if !self.is_presented() {
                self.mark_terminal_content_changed(cx);
            }
        }
        // Focus, resize, and cursor changes invalidate rendering without receiving output.
        if report.drained_bytes > 0 && !report.output_presented {
            cx.emit(TerminalPaneEvent::OutputActivity);
        }
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let budget = self.next_drain_budget();
        let report = self.terminal.lock().read_pending_with_budget(budget);
        self.finish_tick(report, cx);
    }

    fn finish_tick(&mut self, report: TerminalDrainReport, cx: &mut Context<Self>) {
        let now = Instant::now();
        let budget = self.next_drain_budget();
        let (events, more, mode) = {
            let mut terminal = self.terminal.lock();
            if self.session_kind == TerminalSessionKind::LocalPty
                && report.drained_bytes > 0
                && let Some(file) = terminal.take_local_history_file()
            {
                cx.emit(TerminalPaneEvent::LocalHistoryFile(file));
            }
            if self.awaiting_transport && terminal.standalone_transport_ready() {
                self.awaiting_transport = false;
                cx.emit(TerminalPaneEvent::StandaloneConnected);
            }
            let (events, more) = terminal.take_frame_events(budget);
            let mode = terminal.maintenance_mode();
            (events, more, mode)
        };
        self.last_drain_budget_exhausted = more || report.budget_exhausted;
        self.apply_terminal_drain_activity(&report, now, cx);
        let render_stats_changed = self.is_presented() && self.update_render_stats(&report, now);

        let mut event_effect = TerminalEventEffect::default();
        let mut command_completed = false;
        for event in events {
            command_completed |= matches!(&event,TerminalEvent::TmuxShell(_,true,inner)
                if matches!(inner.as_ref(),TerminalEvent::ShellIntegration(shell)
                    if shell.kind == oxideterm_terminal::ShellIntegrationEventKind::CommandEnd));
            command_completed |= matches!(&event, TerminalEvent::ShellIntegration(shell)
                if shell.kind == oxideterm_terminal::ShellIntegrationEventKind::CommandEnd);
            event_effect.combine(self.handle_terminal_event(event, cx));
        }
        if command_completed && self.is_presented() {
            cx.emit(TerminalPaneEvent::CommandCompleted);
        }

        let alt_screen = mode.contains(TermMode::ALT_SCREEN);
        let entered_alt_screen = alt_screen && !self.last_alt_screen;
        self.last_alt_screen = alt_screen;
        if entered_alt_screen && self.is_presented() {
            cx.emit(TerminalPaneEvent::AlternateScreenEntered);
        }

        let cleared_command_mark_selection = self.clear_command_mark_selection_for_tui_mode(mode);
        let cleared_privilege_prompt_hint = if alt_screen {
            // Full-screen applications own the alternate screen and Enter.
            // Clear terminal-local ghost text even when no tracker event fires
            // during the mode transition.
            self.clear_privilege_prompt_inline_hint()
        } else {
            false
        };
        let mut needs_notify = event_effect.needs_notify || (report.changed && self.is_presented());
        if !more && (self.refresh_inference(mode) || self.mark_window.inference.retry) {
            needs_notify = true;
        }
        // The parser can publish a new request before this pane sees the restart.
        // Leave it pending in the session until its own prompt is resolved.
        if !self.terminal_exited
            && let Some(prompt) = self
                .kitty_file_transmission
                .as_ref()
                .and_then(KittyFileTransmissionControl::pending_authorization_prompt)
            && self.kitty_file_transmission_prompt.as_ref() != Some(&prompt)
        {
            self.kitty_file_transmission_prompt = Some(prompt);
            needs_notify = true;
        }
        if (self.preferences.show_performance_overlay && render_stats_changed)
            || cleared_command_mark_selection
            || cleared_privilege_prompt_hint
        {
            needs_notify = true;
        }
        if self.advance_smooth_scroll_animation(now) {
            needs_notify = true;
        }
        if self.expire_pending_terminal_cwd(now) {
            cx.emit(TerminalPaneEvent::CurrentDirectoryChanged);
            needs_notify = true;
        }
        if needs_notify {
            cx.notify();
        }

        self.update_cursor_blink(mode, cx);
        self.request_active_process_info_refresh(mode, cx);
        if self.expire_editor_integration(mode, now) {
            cx.notify();
        }
    }

    fn next_maintenance_interval(&self) -> Option<Duration> {
        let now = Instant::now();
        let (mode, ssh_still_connecting, process_refresh_supported, pending_output_flush_delay) = {
            let terminal = self.terminal.lock();
            (
                terminal.maintenance_mode(),
                self.session_kind == TerminalSessionKind::SshPty && !terminal.is_interactive(),
                terminal.process_info_probe().is_some(),
                terminal.pending_output_flush_delay(),
            )
        };
        let cursor_blink_remaining = self.should_blink_cursor(mode).then(|| {
            CURSOR_BLINK_INTERVAL
                .saturating_sub(now.saturating_duration_since(self.last_cursor_blink))
        });
        let needs_process_refresh = (self.settings.free_type_mode
            && mode.contains(TermMode::ALT_SCREEN))
            || (self.settings.current_directory_awareness_enabled
                && self.cwd_shell_integration_status != TerminalCwdShellIntegrationStatus::Active);
        let process_refresh_remaining = (self.focused
            && self.window_active
            && self.is_presented()
            && needs_process_refresh
            && process_refresh_supported
            && !self.process_info_refresh_in_flight)
            .then(|| {
                ACTIVE_PROCESS_INFO_REFRESH_INTERVAL.saturating_sub(
                    now.saturating_duration_since(self.last_process_info_refresh_requested),
                )
            });
        let pending_cwd_remaining = self.pending_cwd.as_ref().map(|pending| {
            PENDING_CWD_TIMEOUT.saturating_sub(now.saturating_duration_since(pending.created_at))
        });
        let editor_expiry_remaining = self.editor_integration.map(|integration| {
            EDITOR_INTEGRATION_HEARTBEAT_TIMEOUT
                .saturating_sub(now.saturating_duration_since(integration.last_seen))
        });
        let base_interval = terminal_maintenance_interval(
            self.is_presented()
                && !self.terminal_exited
                && (self.last_pty_resize.is_none() || ssh_still_connecting),
            self.last_drain_budget_exhausted,
            if self.session_kind == TerminalSessionKind::SshPty {
                SSH_DRAIN_BOOST_POLL_INTERVAL
            } else {
                DRAIN_BOOST_POLL_INTERVAL
            },
            self.smooth_scroll_animation.is_some(),
            cursor_blink_remaining,
            process_refresh_remaining,
            pending_cwd_remaining,
            editor_expiry_remaining,
            pending_output_flush_delay,
        );
        // When a visible diagnostics HUD has a pending memory sample inside the 500 ms
        // throttle window or after a contended lock, schedule one bounded wakeup so idle
        // bursts never leave stale memory numbers behind.
        let memory_refresh_remaining = (self.preferences.show_performance_overlay
            && self.is_presented()
            && self.memory_stats_dirty)
            .then(|| {
                self.last_memory_sample_at
                    .map_or(Duration::from_millis(50), |last| {
                        Duration::from_millis(500)
                            .saturating_sub(now.saturating_duration_since(last))
                            .max(Duration::from_millis(50))
                    })
            });
        match (base_interval, memory_refresh_remaining) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    pub(super) fn wake_terminal_scheduler(&self) {
        // One queued edge is enough because every wake recomputes all maintenance deadlines.
        let _ = self.scheduler_wake_sender.try_send(());
    }

    fn request_active_process_info_refresh(&mut self, mode: TermMode, cx: &mut Context<Self>) {
        if !self.focused || !self.window_active || !self.is_presented() {
            return;
        }
        let needs_editor_process =
            self.settings.free_type_mode && mode.contains(TermMode::ALT_SCREEN);
        let needs_current_directory = self.settings.current_directory_awareness_enabled
            && self.cwd_shell_integration_status != TerminalCwdShellIntegrationStatus::Active;
        if (!needs_editor_process && !needs_current_directory)
            || self.process_info_refresh_in_flight
            || self.last_process_info_refresh_requested.elapsed()
                < ACTIVE_PROCESS_INFO_REFRESH_INTERVAL
        {
            return;
        }
        let Some(probe) = self.process_info_probe() else {
            return;
        };

        self.process_info_refresh_in_flight = true;
        self.last_process_info_refresh_requested = Instant::now();
        let probe_task = cx.background_executor().spawn(async move {
            if needs_editor_process {
                // Full-screen editor routing needs the current foreground
                // executable; cwd-only probes deliberately preserve the
                // previous command and cannot establish that identity.
                probe.collect()
            } else {
                probe.collect_current_directory()
            }
        });
        cx.spawn(async move |weak, cx| {
            let info = probe_task.await;
            let _ = weak.update(cx, |this, cx| {
                this.process_info_refresh_in_flight = false;
                if this.apply_process_info(info) {
                    cx.notify();
                }
                this.wake_terminal_scheduler();
            });
        })
        .detach();
    }

    fn expire_editor_integration(&mut self, mode: TermMode, now: Instant) -> bool {
        let stale = self.editor_integration.is_some_and(|integration| {
            !mode.contains(TermMode::ALT_SCREEN)
                || now.saturating_duration_since(integration.last_seen)
                    > EDITOR_INTEGRATION_HEARTBEAT_TIMEOUT
        });
        if !stale {
            return false;
        }
        self.editor_integration = None;
        self.pending_editor_clipboard = None;
        true
    }

    fn expire_pending_terminal_cwd(&mut self, now: Instant) -> bool {
        let Some(pending) = self.pending_cwd.as_ref() else {
            return false;
        };
        if self.settings.current_directory_awareness_enabled
            && now.duration_since(pending.created_at) < PENDING_CWD_TIMEOUT
        {
            return false;
        }
        self.pending_cwd = None;
        true
    }

    fn advance_smooth_scroll_animation(&mut self, now: Instant) -> bool {
        let Some(animation) = self.smooth_scroll_animation else {
            return false;
        };
        let previous_offset = self.smooth_scroll_offset_px;
        let (next_offset, active) = animation.offset_at(now);
        self.smooth_scroll_offset_px = next_offset;
        if !active {
            self.smooth_scroll_animation = None;
        }
        self.smooth_scroll_offset_px != previous_offset
    }

    fn clear_command_mark_selection_for_tui_mode(&mut self, mode: TermMode) -> bool {
        if self.selected_command_mark_id.is_none() && self.hovered_command_mark_id.is_none()
            || command_mark_ui_available(true, mode)
        {
            return false;
        }

        // Command mark selection overlays belong to the normal scrollback UI.
        // TUI applications own the active screen and mouse surface instead.
        self.set_selected_command_mark(None);
        self.hovered_command_mark_id = None;
        true
    }

    fn smooth_scroll_display_offset(&self) -> f32 {
        if !self.settings.smooth_scroll {
            return self.visible_scroll_offset() as f32;
        }

        let line_height = self.metrics.line_height_f32();
        if line_height <= f32::EPSILON {
            return self.visible_scroll_offset() as f32;
        }

        // The terminal state still scrolls in whole rows. The paint layer keeps
        // the remaining wheel distance in pixels, so the scrollbar must use the
        // same fractional row offset to move with smooth-scrolling content.
        let display_offset = self.visible_scroll_offset() as f32
            + f32::from(self.smooth_scroll_offset_px) / line_height;
        display_offset.clamp(0.0, self.visible_scroll_history() as f32)
    }

    fn next_drain_budget(&self) -> TerminalDrainBudget {
        let drain = self.preferences.render_policy.drain;
        if self.last_drain_budget_exhausted {
            TerminalDrainBudget::new(drain.throughput_bytes, drain.max_events)
        } else if self.last_terminal_input.elapsed() <= RECENT_TERMINAL_INPUT_WINDOW {
            TerminalDrainBudget::new(drain.interactive_bytes, drain.max_events)
        } else {
            TerminalDrainBudget::new(drain.normal_bytes, drain.max_events)
        }
        .with_max_duration(MAX_UI_TERMINAL_DRAIN_DURATION)
        .with_performance_metrics(self.preferences.show_performance_overlay)
    }

    fn current_render_tier(&self) -> TerminalRenderTier {
        if self.last_drain_budget_exhausted {
            TerminalRenderTier::Boost
        } else if self.last_terminal_input.elapsed() <= RECENT_TERMINAL_INPUT_WINDOW
            || self.last_terminal_activity.elapsed() <= RECENT_TERMINAL_ACTIVITY_WINDOW
        {
            TerminalRenderTier::Normal
        } else {
            TerminalRenderTier::Idle
        }
    }

    fn update_render_stats(&mut self, report: &TerminalDrainReport, now: Instant) -> bool {
        let drain_micros = report.drain_duration.as_micros().min(u128::from(u64::MAX)) as u64;
        if self.preferences.show_performance_overlay
            && (report.events_drained > 0 || report.changed || report.pending_bytes > 0)
        {
            if self.drain_duration_samples_micros.len() == TERMINAL_PERFORMANCE_SAMPLE_CAPACITY {
                self.drain_duration_samples_micros.pop_front();
            }
            self.drain_duration_samples_micros.push_back(drain_micros);
        }
        let writes = report
            .events_drained
            .max(usize::from(report.changed && report.drained_bytes > 0));
        self.render_stats_window_writes = self.render_stats_window_writes.saturating_add(writes);
        let elapsed = now.saturating_duration_since(self.render_stats_window_start);
        let tier = self.current_render_tier();
        let published_writes_per_sec = if elapsed >= Duration::from_millis(500) {
            let seconds = elapsed.as_secs_f64().max(0.001);
            let writes_per_sec = (self.render_stats_window_writes as f64 / seconds).round() as u32;
            self.render_stats_window_start = now;
            self.render_stats_window_writes = 0;
            Some(writes_per_sec)
        } else {
            None
        };
        let drain_p95_micros = if self.preferences.show_performance_overlay {
            terminal_latency_percentiles(&self.drain_duration_samples_micros).1
        } else {
            self.render_stats.drain_p95_micros
        };
        if report.changed || report.drained_bytes > 0 {
            self.memory_stats_dirty = true;
        }
        let sampled_memory_bytes = self.try_sample_memory_if_due(now, false);
        Self::apply_render_stats_sample(
            &mut self.render_stats,
            tier,
            report,
            drain_p95_micros,
            published_writes_per_sec,
            sampled_memory_bytes,
        )
    }

    /// Samples terminal memory when dirty and outside the 500 ms throttle window.
    /// Contended locks keep the dirty flag set so the next tick or paint retries
    /// immediately without scheduling a self-triggered redraw loop.
    fn try_sample_memory_if_due(&mut self, now: Instant, force: bool) -> Option<usize> {
        if !self.preferences.show_performance_overlay {
            return None;
        }
        if !force && !self.memory_stats_dirty && self.render_stats.memory_bytes > 0 {
            return None;
        }
        if !force
            && self.last_memory_sample_at.is_some_and(|last| {
                now.saturating_duration_since(last) < Duration::from_millis(500)
            })
        {
            return None;
        }
        let sampled = self.sample_terminal_memory_bytes()?;
        self.memory_stats_dirty = false;
        self.last_memory_sample_at = Some(now);
        Some(sampled)
    }

    pub(super) fn refresh_terminal_memory_stats_if_due(&mut self, now: Instant, force: bool) {
        if let Some(sampled) = self.try_sample_memory_if_due(now, force) {
            self.render_stats.memory_bytes = sampled;
        }
    }

    pub(super) fn sample_terminal_memory_bytes(&self) -> Option<usize> {
        let mut seen_image_buffers = std::collections::HashSet::new();
        let backend_bytes = self
            .terminal
            .try_lock()
            .and_then(|t| t.try_memory_bytes_into(&mut seen_image_buffers))?;
        let mut seen_cell_buffers = std::collections::HashSet::new();
        let mut snapshot_bytes = 0usize;
        let mut retained_image_bytes = 0usize;
        let snapshots = [
            Some(&self.snapshot),
            self.command_folding.snapshot(),
            self.smooth_scroll_snapshot_cache
                .as_ref()
                .map(|cache| &cache.snapshot),
        ];
        for snapshot in snapshots.into_iter().flatten() {
            snapshot_bytes = snapshot_bytes.saturating_add(
                snapshot.lines.capacity() * std::mem::size_of::<oxideterm_terminal::TerminalRow>(),
            );
            for row in &snapshot.lines {
                // Share-deduplicate Arc<Vec<TerminalCell>> across primary, folded, and smooth-scroll snapshots.
                let ptr = Arc::as_ptr(&row.cells) as usize;
                if seen_cell_buffers.insert(ptr) {
                    snapshot_bytes = snapshot_bytes.saturating_add(row.cell_storage_bytes());
                }
            }
            for image in &snapshot.images {
                if let Some(data) = &image.data {
                    retained_image_bytes = retained_image_bytes.saturating_add(
                        oxideterm_terminal::terminal_image_data_bytes(
                            data,
                            &mut seen_image_buffers,
                        ),
                    );
                }
            }
        }
        // Include source image payloads still retained by the render cache after
        // backend deletion, without double-counting shared RGBA buffers.
        for source in self.image_cache.retained_source_images() {
            retained_image_bytes = retained_image_bytes.saturating_add(
                oxideterm_terminal::terminal_image_data_bytes(source, &mut seen_image_buffers),
            );
        }
        Some(
            backend_bytes
                .saturating_add(self.command_fact_ledger.fact_storage_bytes())
                .saturating_add(self.row_timestamps.storage_bytes())
                .saturating_add(snapshot_bytes)
                .saturating_add(retained_image_bytes),
        )
    }

    fn apply_render_stats_sample(
        stats: &mut TerminalRenderStats,
        tier: TerminalRenderTier,
        report: &TerminalDrainReport,
        drain_p95_micros: u64,
        published_writes_per_sec: Option<u32>,
        sampled_memory_bytes: Option<usize>,
    ) -> bool {
        let previous_stats = *stats;
        stats.tier = tier;
        stats.pending_bytes = report.pending_bytes;
        stats.drain_micros = report.drain_duration.as_micros().min(u128::from(u64::MAX)) as u64;
        stats.drain_p95_micros = drain_p95_micros;
        stats.drained_bytes = report.drained_bytes;
        stats.max_data_chunk_bytes = report.max_data_chunk_bytes;
        stats.output_processing_micros = report
            .output_processing_duration
            .as_micros()
            .min(u128::from(u64::MAX)) as u64;
        stats.terminal_lock_wait_micros = report
            .terminal_lock_wait_duration
            .as_micros()
            .min(u128::from(u64::MAX)) as u64;
        if let Some(writes_per_sec) = published_writes_per_sec {
            stats.writes_per_sec = writes_per_sec;
        }
        if let Some(memory_bytes) = sampled_memory_bytes {
            stats.memory_bytes = memory_bytes;
        }
        // The diagnostics overlay must never create a redraw loop merely to observe itself.
        *stats != previous_stats
    }

    fn swap_shell(&mut self, pane: &mut PaneShell) {
        self.command_fact_ledger.swap_pane(&mut pane.facts);
        std::mem::swap(&mut self.command_marks, &mut pane.command_marks);
        std::mem::swap(
            &mut self.command_mark_id_aliases,
            &mut pane.command_mark_id_aliases,
        );
        std::mem::swap(&mut self.mark_window, &mut pane.mark_window);
        std::mem::swap(&mut self.command_folding, &mut pane.command_folding);
        std::mem::swap(
            &mut self.command_reflow_pending,
            &mut pane.command_reflow_pending,
        );
        std::mem::swap(
            &mut self.selected_command_mark_id,
            &mut pane.selected_command_mark_id,
        );
        std::mem::swap(
            &mut self.hovered_command_mark_id,
            &mut pane.hovered_command_mark_id,
        );
        std::mem::swap(&mut self.ai_command_prompt, &mut pane.ai_command_prompt);
        std::mem::swap(&mut self.cwd, &mut pane.cwd);
        std::mem::swap(&mut self.cwd_host, &mut pane.cwd_host);
        std::mem::swap(&mut self.cwd_source, &mut pane.cwd_source);
        std::mem::swap(&mut self.pending_cwd, &mut pane.pending_cwd);
        std::mem::swap(&mut self.shell_properties, &mut pane.shell_properties);
        std::mem::swap(&mut self.input_tracker, &mut pane.input_tracker);
        std::mem::swap(
            &mut self.autosuggest_prompt_active,
            &mut pane.autosuggest_prompt_active,
        );
        std::mem::swap(
            &mut self.autosuggest_input_start,
            &mut pane.autosuggest_input_start,
        );
        std::mem::swap(
            &mut self.last_shell_prompt_start_line,
            &mut pane.last_shell_prompt_start_line,
        );
        let next = pane.status.take().unwrap_or(ShellIntegrationStatus {
            detected: false,
            state: ShellIntegrationLifecycleState::Idle,
            integration_source: None,
            last_seen_at: None,
        });
        pane.status = Some(std::mem::replace(&mut self.shell_integration_status, next));
        let cwd = pane
            .cwd_status
            .take()
            .unwrap_or(TerminalCwdShellIntegrationStatus::NotAttempted);
        pane.cwd_status = Some(std::mem::replace(
            &mut self.cwd_shell_integration_status,
            cwd,
        ));
    }

    fn focus_shell(&mut self, id: u64, cx: &mut Context<Self>) {
        if id == self.mux_focus {
            return;
        }
        self.mark_window.pending_copy = None;
        self.mark_window.copy_feedback = None;
        let mut previous = PaneShell::default();
        self.swap_shell(&mut previous);
        self.mux_shells.insert(self.mux_focus, previous);
        if let Some(mut next) = self.mux_shells.remove(&id) {
            self.swap_shell(&mut next);
        }
        self.mux_focus = id;
        self.mime_grant = None;
        self.editor_integration = None;
        self.pending_editor_clipboard = None;
        self.command_marks_changed();
        self.command_marks_render_cache = Arc::from([]);
        self.mark_window.rendered = None;
        self.close_suggestion_popup();
        cx.emit(TerminalPaneEvent::CurrentDirectoryChanged);
    }

    fn handle_terminal_event(
        &mut self,
        event: TerminalEvent,
        cx: &mut Context<Self>,
    ) -> TerminalEventEffect {
        if matches!(
            &event,
            TerminalEvent::SessionRestarted | TerminalEvent::ChildExited(_)
        ) {
            self.focus_shell(0, cx);
            for (_, mut pane) in self.mux_shells.drain() {
                self.command_fact_ledger.retire_pane(&mut pane.facts);
            }
        }
        match event {
            TerminalEvent::TmuxFocus(id) => {
                self.focus_shell(id, cx);
                TerminalEventEffect::notify()
            }
            TerminalEvent::TmuxRetired(id) => {
                if id == self.mux_focus {
                    self.focus_shell(0, cx);
                }
                if let Some(mut pane) = self.mux_shells.remove(&id) {
                    self.command_fact_ledger.retire_pane(&mut pane.facts);
                }
                TerminalEventEffect::default()
            }
            TerminalEvent::TmuxShell(id, active, event) => {
                if active {
                    self.focus_shell(id, cx);
                }
                if id == self.mux_focus {
                    return self.apply_terminal_event(*event, cx, active);
                }
                // Keep background closures and audit facts paired without changing
                // foreground cwd, privilege prompts or command annotations.
                let mut pane = self.mux_shells.remove(&id).unwrap_or_default();
                self.swap_shell(&mut pane);
                self.apply_terminal_event(*event, cx, false);
                self.swap_shell(&mut pane);
                self.mux_shells.insert(id, pane);
                TerminalEventEffect::default()
            }
            event => self.apply_terminal_event(event, cx, true),
        }
    }

    fn apply_terminal_event(
        &mut self,
        event: TerminalEvent,
        cx: &mut Context<Self>,
        foreground: bool,
    ) -> TerminalEventEffect {
        let raw = matches!(&event, TerminalEvent::Output(_));
        match event {
            TerminalEvent::TmuxFrame(_)
            | TerminalEvent::TmuxShell(..)
            | TerminalEvent::TmuxFocus(_)
            | TerminalEvent::TmuxRetired(_) => TerminalEventEffect::default(),
            TerminalEvent::Output(bytes) | TerminalEvent::PrintableOutput(bytes) => {
                let session_log_failed = self
                    .session_log
                    .as_mut()
                    .filter(|log| log.include_control_sequences() == raw)
                    .is_some_and(|log| {
                        let written = if raw {
                            log.write_output(bytes)
                        } else {
                            log.write_printable(bytes)
                        };
                        written.is_err()
                    });
                if session_log_failed {
                    tracing::warn!(
                        session_kind = ?self.session_kind,
                        "terminal session log write failed; detaching file sink"
                    );
                    // Failure drops only this pane's file sink and leaves the terminal session alive.
                    self.last_session_log_path =
                        self.session_log.as_ref().and_then(|log| log.status().path);
                    self.session_log.take();
                    self.sync_terminal_output_events_enabled();
                    cx.emit(TerminalPaneEvent::SessionLogStatusChanged);
                    if let Some(sink) = &self.preferences.notice_sink
                        && !self.preferences.session_log_labels.write_failed.is_empty()
                    {
                        sink(TerminalNotice {
                            title: self.preferences.session_log_labels.write_failed.clone(),
                            description: None,
                            status_text: None,
                            progress: None,
                            variant: TerminalNoticeVariant::Error,
                        });
                    }
                }
                TerminalEventEffect::default()
            }
            TerminalEvent::TriggerMatched(matched) => {
                const MAX_PENDING_TRIGGER_MATCHES: usize = 128;
                let should_emit = self.pending_trigger_matches.is_empty();
                if self.pending_trigger_matches.len() < MAX_PENDING_TRIGGER_MATCHES {
                    self.pending_trigger_matches.push_back(matched);
                    if should_emit {
                        cx.emit(TerminalPaneEvent::TriggerMatchesAvailable);
                    }
                }
                TerminalEventEffect::default()
            }
            TerminalEvent::LoginAction(notice) => {
                self.login_notice = notice;
                TerminalEventEffect::notify()
            }
            TerminalEvent::PrivilegePrompt(event) => {
                if matches!(
                    &event,
                    oxideterm_terminal::TerminalPrivilegePromptEvent::Visible { .. }
                ) {
                    self.clear_inference_input();
                }
                let previous_state_generation = self.privilege_prompt_tracker.state_generation();
                self.privilege_prompt_tracker
                    .observe_terminal_prompt_event(event, Instant::now());
                self.finish_privilege_prompt_tracker_update(previous_state_generation, cx);
                TerminalEventEffect::default()
            }
            TerminalEvent::TitleChanged(title) => {
                self.title = title.into();
                TerminalEventEffect::notify()
            }
            TerminalEvent::TitleReset => {
                self.title = SharedString::from("OxideTerm");
                TerminalEventEffect::notify()
            }
            TerminalEvent::Activity(signals) => {
                self.program_activity = signals.take_snapshot();
                cx.emit(TerminalPaneEvent::ProgramActivity);
                TerminalEventEffect::default()
            }
            TerminalEvent::Notification(when) => {
                let visible = self.is_presented() && self.window_active;
                if when.allows(visible, visible && self.focused) {
                    cx.emit(TerminalPaneEvent::NotificationRequested);
                }
                TerminalEventEffect::default()
            }
            TerminalEvent::Bell => {
                if self.preferences.bell_policy == TerminalBellPolicy::Silent {
                    return TerminalEventEffect::default();
                }
                if self.preferences.bell_policy == TerminalBellPolicy::TabHighlight {
                    cx.emit(TerminalPaneEvent::BellActivity);
                }
                let style = self.preferences.effective_bell_style();
                if style == TerminalBellStyle::Off {
                    return TerminalEventEffect::default();
                }
                // Throttle rapid consecutive BEL spam so held keys or CLI loops do not strobe.
                if self
                    .bell_flash_started_at
                    .is_some_and(|started| started.elapsed() < Duration::from_millis(160))
                {
                    return TerminalEventEffect::default();
                }
                let duration_ms = render::terminal_visual_bell_duration_ms(style);
                self.bell_flash_started_at = Some(Instant::now());
                self.bell_flash_generation = self.bell_flash_generation.wrapping_add(1);
                let generation = self.bell_flash_generation;
                cx.spawn(async move |weak, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(duration_ms + 24))
                        .await;
                    let _ = weak.update(cx, |this, cx| {
                        if this.bell_flash_generation == generation {
                            this.bell_flash_started_at = None;
                            cx.notify();
                        }
                    });
                })
                .detach();
                TerminalEventEffect::notify()
            }
            TerminalEvent::Wakeup => TerminalEventEffect {
                needs_notify: self.is_presented(),
            },
            TerminalEvent::BlinkChanged(blinking) => {
                self.cursor_blink_terminal_enabled = blinking;
                self.reset_cursor_blink(cx);
                TerminalEventEffect::notify()
            }
            TerminalEvent::TmuxPaneSelected { selected } => {
                self.finish_tmux_mouse_selection(selected, cx);
                TerminalEventEffect::notify()
            }
            TerminalEvent::SessionRestarted => {
                self.command_fact_ledger.interrupt_audit_commands();
                self.invalidate_open_marks(TerminalCommandMarkClosedBy::SessionLost);
                self.mark_window.pending_host_clears = 0;
                self.mark_window.cleared_alias = None;
                self.mime_grant = None;
                self.mime_sender = None;
                self.program_activity = Default::default();
                self.login_notice = None;
                self.cancel_search_refresh();
                self.schedule_search_refresh(cx);
                tracing::info!(
                    session_kind = ?self.session_kind,
                    reconnect_generation = self.ssh_reconnect_generation,
                    "terminal session restarted"
                );
                self.kitty_file_transmission_prompt = None;
                self.encoding_hint = None;
                self.encoding_hint_dismissed = false;
                self.invalidate_drop_fallback_state();
                self.shell_properties.clear();
                self.terminal_exited = false;
                self.ssh_reconnect_state = SshReconnectState::Idle;
                self.reported_keys.clear();
                self.tmux_prompt = None;
                self.paste_editor = None;
                self.stop_line_paste();
                self.marked_text = None;
                self.marked_text_caret_utf16 = None;
                self.selection = None;
                self.cwd = None;
                self.cwd_source = None;
                self.cwd_host = None;
                self.pending_cwd = None;
                // A replacement SSH shell must establish its own prompt before
                // a directory action can use it, even if the old grid is retained.
                self.reset_history_input();
                self.autosuggest_input_start = None;
                self.last_shell_prompt_start_line = None;
                self.autosuggest_prompt_active = false;
                self.shell_integration_status = ShellIntegrationStatus {
                    detected: false,
                    state: ShellIntegrationLifecycleState::Idle,
                    integration_source: None,
                    last_seen_at: None,
                };
                cx.emit(TerminalPaneEvent::CurrentDirectoryChanged);
                self.title = String::new().into();
                self.last_pty_resize = None;
                self.pending_pty_resize = None;
                self.pty_resize_task = None;
                self.viewport_scale_factor_bits = None;
                self.snapshot_dirty = true;
                TerminalEventEffect::notify()
            }
            TerminalEvent::ProcessingFailed => {
                self.command_fact_ledger.interrupt_audit_commands();
                self.invalidate_open_marks(TerminalCommandMarkClosedBy::SessionLost);
                tracing::error!(
                    session_kind = ?self.session_kind,
                    reconnect_generation = self.ssh_reconnect_generation,
                    "terminal output processing failed"
                );
                self.kitty_file_transmission_prompt = None;
                self.encoding_hint = None;
                self.encoding_hint_dismissed = false;
                self.invalidate_drop_fallback_state();
                self.ssh_reconnect_state = SshReconnectState::Idle;
                self.cancel_pending_tmux_mouse();
                self.notify_trzsz_connection_lost_if_active();
                self.notify_modem_connection_lost_if_active();
                self.stop_line_paste();
                self.terminal_exited = true;
                self.shell_properties.clear();
                self.emit_trzsz_notice(
                    self.preferences.processing_failed_message.clone(),
                    None,
                    TerminalNoticeVariant::Error,
                );
                TerminalEventEffect::notify()
            }
            TerminalEvent::X11ForwardingStatus(status) => {
                cx.emit(TerminalPaneEvent::X11ForwardingStatus(status));
                TerminalEventEffect::notify()
            }
            TerminalEvent::SshShellFailed(stage) => {
                cx.emit(TerminalPaneEvent::SshShellFailed(stage));
                TerminalEventEffect::notify()
            }
            TerminalEvent::StartupFailed => {
                tracing::warn!(
                    session_kind = ?self.session_kind,
                    reconnect_generation = self.ssh_reconnect_generation,
                    "terminal session startup failed"
                );
                self.kitty_file_transmission_prompt = None;
                self.encoding_hint = None;
                self.encoding_hint_dismissed = false;
                self.invalidate_drop_fallback_state();
                self.ssh_reconnect_state = SshReconnectState::Idle;
                self.command_fact_ledger.interrupt_audit_commands();
                self.invalidate_open_marks(TerminalCommandMarkClosedBy::SessionLost);
                self.cancel_pending_tmux_mouse();
                self.notify_trzsz_connection_lost_if_active();
                self.notify_modem_connection_lost_if_active();
                self.stop_line_paste();
                self.terminal_exited = true;
                self.shell_properties.clear();
                TerminalEventEffect::notify()
            }
            TerminalEvent::ChildExited(code) => {
                self.mime_grant = None;
                self.mime_sender = None;
                self.program_activity.disconnect();
                self.login_notice = None;
                tracing::info!(
                    session_kind = ?self.session_kind,
                    exit_code = ?code,
                    already_exited = self.terminal_exited,
                    "terminal child process exited"
                );
                self.kitty_file_transmission_prompt = None;
                self.encoding_hint = None;
                self.encoding_hint_dismissed = false;
                self.invalidate_drop_fallback_state();
                self.ssh_reconnect_state = SshReconnectState::Idle;
                self.command_fact_ledger.interrupt_audit_commands();
                self.invalidate_open_marks(TerminalCommandMarkClosedBy::SessionLost);
                self.cancel_pending_tmux_mouse();
                self.notify_trzsz_connection_lost_if_active();
                self.notify_modem_connection_lost_if_active();
                let should_emit_exit = !self.terminal_exited;
                self.stop_line_paste();
                self.terminal_exited = true;
                self.shell_properties.clear();
                self.title = match code {
                    Some(code) => format!("Process exited ({code})").into(),
                    None => "Process exited".into(),
                };
                if should_emit_exit {
                    cx.emit(TerminalPaneEvent::Exited { exit_code: code });
                }
                TerminalEventEffect::notify()
            }
            TerminalEvent::MagicDetected(kind) => {
                let _ = kind;
                TerminalEventEffect::default()
            }
            TerminalEvent::TrzszTransferPrompt {
                direction,
                selection,
                remote_is_windows,
            } => {
                self.handle_trzsz_transfer_prompt(
                    TrzszPromptRequest {
                        direction,
                        selection,
                        remote_is_windows,
                    },
                    cx,
                );
                TerminalEventEffect::notify()
            }
            TerminalEvent::ModemTransferStartFailed => {
                self.manual_modem_transfer_failed(cx);
                TerminalEventEffect::notify()
            }
            TerminalEvent::ModemTransferPrompt { request, transfer } => {
                self.handle_modem_transfer_prompt(
                    request,
                    transfer,
                    oxideterm_audit::AuditSource::System,
                    cx,
                );
                TerminalEventEffect::notify()
            }
            TerminalEvent::EncodingHint(hint) => {
                if self.supports_encoding_switch()
                    && self.preferences.terminal_encoding.is_utf8()
                    && !self.encoding_hint_dismissed
                    && !hint.suggestions.is_empty()
                {
                    self.encoding_hint = Some(hint);
                    TerminalEventEffect::notify()
                } else {
                    TerminalEventEffect::default()
                }
            }
            TerminalEvent::EditorIntegration(event) => {
                if event.active {
                    if self
                        .editor_integration
                        .is_some_and(|current| current.state.application != event.application)
                    {
                        self.pending_editor_clipboard = None;
                    }
                    self.editor_integration = Some(ActiveTerminalEditorIntegration {
                        state: event,
                        last_seen: Instant::now(),
                    });
                } else if self
                    .editor_integration
                    .is_some_and(|current| current.state.application == event.application)
                {
                    self.editor_integration = None;
                    self.pending_editor_clipboard = None;
                }
                TerminalEventEffect::notify()
            }
            TerminalEvent::EditorClipboard(event) => {
                let Some(request) = self.pending_editor_clipboard.take() else {
                    return TerminalEventEffect::default();
                };
                let mode = self.terminal.lock().mode();
                let request_matches = request.requested_at.elapsed()
                    <= EDITOR_CLIPBOARD_REQUEST_TIMEOUT
                    && request.application == event.application
                    && request.operation == event.operation
                    && self
                        .active_editor_integration(mode)
                        .is_some_and(|state| state.application == event.application);
                if !request_matches {
                    return TerminalEventEffect::default();
                }

                // The editor payload is accepted only after a matching user
                // shortcut. GPUI owns the clipboard copy after this boundary;
                // the zeroizing event buffer is dropped immediately afterward.
                cx.write_to_clipboard(ClipboardItem::new_string(event.text.to_string()));
                TerminalEventEffect::default()
            }
            TerminalEvent::ShellProperty(key, value) => {
                if value.is_empty() {
                    self.shell_properties.remove(&key);
                } else if self.shell_properties.len() < 64
                    || self.shell_properties.contains_key(&key)
                {
                    self.shell_properties.insert(key, value);
                }
                TerminalEventEffect::default()
            }
            TerminalEvent::ShellIntegration(event) => {
                let current = self.mark_window.pending_host_clears == 0;
                if current
                    && event.kind == oxideterm_terminal::ShellIntegrationEventKind::CommandEnd
                {
                    // A shell can return in the same read as the last nested echo.
                    if self.mark_window.inference.input.is_some() {
                        let mode = self.terminal.lock().maintenance_mode();
                        self.refresh_inference(mode);
                    }
                    self.retire_inference();
                }
                self.autosuggest_input_start = match event.kind {
                    oxideterm_terminal::ShellIntegrationEventKind::CommandStart if current => {
                        Some(oxideterm_terminal::TerminalCommandPosition {
                            line: event.line,
                            column: event.col,
                        })
                    }
                    _ => None,
                };
                // A delayed prompt redraw must not cancel history navigation
                // started after the pane requested a clear.
                if current
                    && (self.ssh_client_side_history_fallback_active()
                        || event.kind == oxideterm_terminal::ShellIntegrationEventKind::PromptStart)
                {
                    self.reset_history_input();
                }
                self.autosuggest_prompt_active = matches!(
                    event.kind,
                    oxideterm_terminal::ShellIntegrationEventKind::PromptStart
                        | oxideterm_terminal::ShellIntegrationEventKind::CommandStart
                );
                match event.kind {
                    oxideterm_terminal::ShellIntegrationEventKind::PromptStart => {
                        self.last_shell_prompt_start_line = current.then_some(event.line);
                    }
                    oxideterm_terminal::ShellIntegrationEventKind::CommandStart => {}
                    oxideterm_terminal::ShellIntegrationEventKind::OutputStart
                    | oxideterm_terminal::ShellIntegrationEventKind::CommandEnd => {
                        self.last_shell_prompt_start_line = None;
                    }
                }
                if current
                    && let Some(prompt) = &mut self.ai_command_prompt
                    && self
                        .command_fact_ledger
                        .ai_command_status(&prompt.command_id)
                        == Some(crate::TerminalCommandFactStatus::Open)
                {
                    prompt.observe_boundary(
                        &event,
                        self.last_shell_prompt_start_line,
                        self.terminal_output_generation,
                        self.command_reflow_pending,
                    );
                }
                self.shell_integration_status = ShellIntegrationStatus {
                    detected: true,
                    state: match event.kind {
                        oxideterm_terminal::ShellIntegrationEventKind::PromptStart => {
                            ShellIntegrationLifecycleState::Prompt
                        }
                        oxideterm_terminal::ShellIntegrationEventKind::CommandStart => {
                            ShellIntegrationLifecycleState::Command
                        }
                        oxideterm_terminal::ShellIntegrationEventKind::OutputStart => {
                            ShellIntegrationLifecycleState::Output
                        }
                        oxideterm_terminal::ShellIntegrationEventKind::CommandEnd => {
                            ShellIntegrationLifecycleState::Closed
                        }
                    },
                    integration_source: Some(event.source),
                    last_seen_at: Some(
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|duration| duration.as_millis() as u64)
                            .unwrap_or_default(),
                    ),
                };
                TerminalEventEffect::notify()
            }
            TerminalEvent::CommandMark(event) => {
                if self.mark_window.pending_host_clears != 0
                    && !matches!(event, TerminalCommandMarkEvent::HostCleared { .. })
                {
                    self.record_cleared_command_event(event);
                    return TerminalEventEffect::default();
                }
                if !matches!(event, TerminalCommandMarkEvent::HistoryTrimmed { .. }) {
                    self.materialize_command_origin();
                }
                // Command boundaries drive AI ownership even when their visual marks are hidden.
                match event {
                    TerminalCommandMarkEvent::HostCleared {
                        count,
                        cols,
                        rows,
                        prompt_start,
                        input_start,
                    } => {
                        self.mark_window.pending_host_clears =
                            self.mark_window.pending_host_clears.saturating_sub(count);
                        if self.mark_window.pending_host_clears != 0 {
                            return TerminalEventEffect::default();
                        }
                        if let Some(submission) = self.mark_window.cleared_submission.take() {
                            self.command_fact_ledger
                                .retire_cleared_submission(*submission);
                        }
                        self.autosuggest_input_start = input_start;
                        self.last_shell_prompt_start_line = prompt_start.map(|point| point.line);
                        self.command_reflow_pending = self
                            .last_pty_resize
                            .is_some_and(|(width, height, _, _)| (cols, rows) != (width, height));
                        self.snapshot_dirty = true;
                    }
                    TerminalCommandMarkEvent::Bookmark(mark) => {
                        self.command_marks.push(mark);
                        self.trim_command_marks();
                    }
                    TerminalCommandMarkEvent::Created(mut mark) => {
                        if !self.adopt_inferred_submission(&mut mark)
                            && mark.detection_source
                                == TerminalCommandMarkDetectionSource::ShellIntegration
                            && let Some((index, submitted_by)) =
                                self.shell_integration_dedup_candidate(&mark)
                        {
                            let provisional = self.command_marks.remove(index);
                            let shell_command_id =
                                std::mem::replace(&mut mark.command_id, provisional.command_id);
                            if submitted_by == TerminalCommandMarkDetectionSource::Ai
                                && provisional.command.is_some()
                            {
                                // Preserve the submitted command text when OSC 133 omitted B
                                // or captured a right-aligned prompt on the same row.
                                mark.command = provisional.command;
                            } else {
                                mark.command = mark.command.or(provisional.command);
                            }
                            mark.submitted_by = Some(submitted_by);
                            self.command_mark_id_aliases
                                .insert(shell_command_id, mark.command_id.clone());
                        } else {
                            self.close_open_command_marks_before(
                                mark.start_line,
                                TerminalCommandMarkClosedBy::NextCommand,
                                TerminalCommandMarkConfidence::Unknown,
                                cx,
                            );
                        }
                        if let Some(grid) = &mut mark.grid {
                            grid.discard_echo();
                        }
                        if foreground && let Some(command) = mark.command.as_deref() {
                            // Shell integration is the terminal-owned
                            // submitted-command source. Feed it to the
                            // privilege tracker so bare sudo prompts do not
                            // depend on lossy key/IME reconstruction.
                            let previous_state_generation =
                                self.privilege_prompt_tracker.state_generation();
                            self.privilege_prompt_tracker
                                .observe_submitted_command(command, Instant::now());
                            self.finish_privilege_prompt_tracker_update(
                                previous_state_generation,
                                cx,
                            );
                        }
                        self.command_fact_ledger
                            .set_audit_context(self.terminal.lock().audit_context());
                        self.command_fact_ledger.create_from_mark(&mark);
                        self.command_marks.push(mark);
                        self.trim_command_marks();
                    }
                    TerminalCommandMarkEvent::Closed(mut mark) => {
                        if mark.detached_from_grid() {
                            self.close_cleared_command(mark);
                            return TerminalEventEffect::notify();
                        }
                        if let Some(frontend_command_id) =
                            self.command_mark_id_aliases.get(&mark.command_id).cloned()
                        {
                            mark.command_id = frontend_command_id;
                        }
                        let existing = self
                            .command_marks
                            .iter_mut()
                            .rev()
                            .find(|candidate| candidate.command_id == mark.command_id);
                        if let Some(old) = &existing {
                            mark.submitted_by = old.submitted_by.or(mark.submitted_by);
                            if (mark.submitted_by == Some(TerminalCommandMarkDetectionSource::Ai)
                                && old.command.is_some())
                                || (mark.submitted_by.is_some() && mark.command.is_none())
                            {
                                mark.command = old.command.clone();
                            }
                        }
                        self.command_fact_ledger.close_from_mark(&mark);
                        let closed_for_cwd = (foreground && !mark.stale).then(|| mark.clone());
                        if let Some(existing) = existing {
                            *existing = mark;
                        } else if !mark.stale {
                            self.command_marks.push(mark);
                            self.trim_command_marks();
                        }
                        if let Some(mark) = &closed_for_cwd {
                            self.observe_terminal_cwd_action_from_closed_command_mark(mark, cx);
                        }
                    }
                    TerminalCommandMarkEvent::Reset => {
                        self.autosuggest_input_start = None;
                        self.last_shell_prompt_start_line = None;
                        self.reset_command_marks_for_terminal_reset();
                    }
                    TerminalCommandMarkEvent::HistoryTrimmed { lines } => {
                        self.advance_command_origin(lines);
                        return TerminalEventEffect::notify();
                    }
                    TerminalCommandMarkEvent::Reflowed {
                        cols,
                        rows,
                        prompt_start,
                        input_start,
                        marks,
                    } => {
                        self.clear_inference_input();
                        self.autosuggest_input_start = input_start;
                        self.last_shell_prompt_start_line = prompt_start.map(|point| point.line);
                        if let Some(prompt) = &mut self.ai_command_prompt {
                            prompt.observation = PromptObservation::Unknown;
                            if let Some(input) = input_start {
                                prompt.start_line = input.line;
                            } else if let (Some(old), Some(new)) =
                                (prompt.prompt_start_line, self.last_shell_prompt_start_line)
                            {
                                // A-only producers have no separate input anchor.
                                prompt.start_line =
                                    new.saturating_add(prompt.start_line.saturating_sub(old));
                            }
                            prompt.prompt_start_line = self.last_shell_prompt_start_line;
                        }
                        self.apply_reflowed_command_marks(cols, rows, marks);
                    }
                }
                self.reconcile_command_selection();
                self.command_marks_changed();
                TerminalEventEffect::notify()
            }
            TerminalEvent::CwdChanged { cwd, host } => {
                // Shells can repeat OSC 7 at every prompt without changing directories.
                let changed = self.cwd.as_deref() != Some(cwd.as_str())
                    || self.cwd_host != host
                    || self.cwd_source != Some(TerminalWorkingDirectorySource::ShellIntegration)
                    || self.pending_cwd.is_some();
                self.cwd = Some(cwd);
                self.cwd_source = Some(TerminalWorkingDirectorySource::ShellIntegration);
                // OSC 7 is also emitted by inline TUIs. It must not override a known
                // command lifecycle or enable shell suggestions in application input modes.
                if !self.shell_integration_status.detected
                    && shell_history_input_mode(self.terminal.lock().mode())
                {
                    if !self.autosuggest_prompt_active {
                        self.reset_history_input();
                    }
                    self.autosuggest_prompt_active = true;
                }
                // A prepared startup profile becomes active only after the
                // terminal parser receives a valid directory report.
                self.cwd_shell_integration_status = TerminalCwdShellIntegrationStatus::Active;
                self.pending_cwd = None;
                self.cwd_host = host;
                if foreground && changed {
                    cx.emit(TerminalPaneEvent::CurrentDirectoryChanged);
                }
                TerminalEventEffect::notify()
            }
            TerminalEvent::SaveResume(update) => {
                if self.session_kind == TerminalSessionKind::LocalPty
                    && self.preferences.local_resume
                {
                    cx.background_executor()
                        .spawn(async move {
                            if update.save().is_err() {
                                tracing::warn!("Could not update protected program resume data");
                            }
                        })
                        .detach();
                }
                TerminalEventEffect::default()
            }
            TerminalEvent::MimeClipboard(request) => {
                self.handle_mime(request, cx);
                TerminalEventEffect::default()
            }
            TerminalEvent::ClipboardStore(target, text) => {
                let mut text = Zeroizing::new(text);
                if self.settings.osc52_clipboard {
                    match target {
                        oxideterm_terminal::ClipboardType::Clipboard => cx.write_to_clipboard(
                            ClipboardItem::new_string(std::mem::take(&mut *text)),
                        ),
                        oxideterm_terminal::ClipboardType::Selection => {
                            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
                            cx.write_to_primary(ClipboardItem::new_string(std::mem::take(
                                &mut *text,
                            )));
                        }
                    }
                }
                TerminalEventEffect::default()
            }
            request @ (TerminalEvent::ClipboardLoad(..) | TerminalEvent::TmuxClipboardLoad(..)) => {
                let (target, formatter, origin) = match request {
                    TerminalEvent::ClipboardLoad(target, formatter) => (target, formatter, None),
                    TerminalEvent::TmuxClipboardLoad(target, formatter, origin) => {
                        (target, formatter, Some(origin))
                    }
                    _ => unreachable!(),
                };
                if let Some(mut response) = build_osc52_clipboard_response(
                    self.settings.osc52_clipboard_read,
                    || {
                        match target {
                            oxideterm_terminal::ClipboardType::Clipboard => {
                                cx.read_from_clipboard()
                            }
                            #[cfg(any(target_os = "linux", target_os = "freebsd"))]
                            oxideterm_terminal::ClipboardType::Selection => cx.read_from_primary(),
                            #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
                            oxideterm_terminal::ClipboardType::Selection => None,
                        }
                        .and_then(ClipboardItem::into_text)
                    },
                    formatter.as_ref(),
                ) {
                    if let Some(origin) = origin {
                        let bytes = Zeroizing::new(std::mem::take(&mut *response).into_bytes());
                        let result = self.terminal.lock().reply_to_tmux(origin, bytes);
                        if let Err(error) = result {
                            self.report_transport_pressure(&error);
                        }
                    } else {
                        self.send_protocol_bytes(response.as_bytes(), cx);
                    }
                }
                TerminalEventEffect::default()
            }
        }
    }

    fn handle_focus_change(&mut self, focused: bool, cx: &mut Context<Self>) {
        if !focused {
            self.close_suggestion_popup();
            self.mime_grant = None;
            self.mime_sender = None;
        }
        self.focused = focused;
        if !focused {
            self.reported_keys.clear();
            self.left_mouse_gesture = None;
            self.tracked_right_application_modifiers = None;
            self.last_mouse_report_point = None;
            self.selecting = false;
            self.selection_autoscroll_position = None;
            self.mouse_paste_button = None;
        }
        if !focused && self.context_menu.take().is_some() {
            // Menu actions refer to this pane's selection and command snapshot. Drop them
            // immediately on focus transfer and invalidate any pending exit animation.
            self.context_menu_presence.reopen();
        }
        let _ = self.terminal.lock().set_focused(focused);
        self.reset_cursor_blink(cx);
        // Focus changes must consume already queued output instead of waiting for an old deadline.
        if !background_drain(self.session_kind) {
            self.tick(cx);
        }
        self.wake_terminal_scheduler();
        cx.notify();
    }

    fn send_protocol_bytes(&mut self, bytes: &[u8], cx: &mut Context<Self>) -> bool {
        self.send_terminal_bytes(bytes, false, None, cx).is_some()
    }

    fn report_transport_pressure(&mut self, error: &anyhow::Error) {
        if matches!(
            self.session_kind,
            TerminalSessionKind::Serial | TerminalSessionKind::Ble | TerminalSessionKind::Telnet
        ) && error.downcast_ref::<std::io::Error>().is_some_and(|e| {
            matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::InvalidInput
            )
        }) && self
            .last_transport_warning
            .is_none_or(|last| last.elapsed() >= Duration::from_secs(2))
        {
            self.last_transport_warning = Some(Instant::now());
            self.emit_trzsz_notice(
                self.preferences.transport_input_full.clone(),
                None,
                TerminalNoticeVariant::Warning,
            );
        }
    }

    fn send_terminal_bytes(
        &mut self,
        bytes: &[u8],
        user_input: bool,
        text: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<TermMode> {
        let mode = {
            let mut terminal = self.terminal.lock();
            if !self.terminal_accepts_input_with_interactive_state(terminal.is_interactive()) {
                return None;
            }
            let mode = terminal.mode();
            // A complete HEX submission is parsed by the sender/paste path.
            // Individual keys, protocol frames and plugin bytes stay literal.
            let serial = if matches!(
                terminal.kind(),
                TerminalSessionKind::Serial | TerminalSessionKind::Ble
            ) {
                terminal
                    .serial_runtime_options()
                    .filter(|opts| opts.send_mode == SerialSendMode::Text)
            } else {
                None
            };
            let encode = text.is_some()
                && (serial.is_some()
                    || matches!(
                        terminal.kind(),
                        TerminalSessionKind::SshPty
                            | TerminalSessionKind::LocalPty
                            | TerminalSessionKind::Telnet
                    ));
            let enter = user_input
                && matches!(bytes, b"\r" | b"\r\n")
                && (serial.is_some() || terminal.kind() == TerminalSessionKind::Telnet);
            let result = if let Some(text) = text.filter(|_| encode) {
                terminal.write_text(text)
            } else if enter {
                terminal.write_input(bytes)
            } else {
                terminal.write_protocol_bytes(bytes)
            };
            drop(terminal);
            if let Err(error) = result {
                if user_input {
                    self.report_transport_pressure(&error);
                }
                return None;
            }
            if (encode || enter) && serial.is_some_and(|opts| opts.local_echo) {
                self.snapshot_dirty = true;
                cx.notify();
            }
            mode
        };

        if let Some(recorder) = self.recorder.as_mut().filter(|r| r.captures_input()) {
            recorder.record_input(&String::from_utf8_lossy(bytes));
        }
        self.last_terminal_input = Instant::now();
        let refresh = !self.cursor_visible && self.cursor_layer.is_none()
            || self.preferences.show_performance_overlay
            || self.preferences.autosuggest_enabled
            || self.snapshot.display_offset != 0;
        self.reset_cursor_blink(cx);
        if refresh {
            cx.notify();
        }
        Some(mode)
    }

    pub(crate) fn send_user_protocol_bytes(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        let secret_entry = self.input_answers_privilege_prompt(bytes);
        if self.send_user_protocol_bytes_without_broadcast(bytes, cx) && !secret_entry {
            self.broadcast_user_input(TerminalBroadcastInputKind::Protocol, bytes, cx);
        }
    }

    fn send_user_protocol_bytes_without_broadcast(
        &mut self,
        bytes: &[u8],
        cx: &mut Context<Self>,
    ) -> bool {
        self.send_user_encoded_key_without_broadcast(bytes, None, cx)
            .is_some()
    }

    fn send_user_encoded_key_without_broadcast(
        &mut self,
        semantic_bytes: &[u8],
        encoded_key: Option<&[u8]>,
        cx: &mut Context<Self>,
    ) -> Option<bool> {
        if !self.terminal_accepts_input() {
            return None;
        }
        let bytes = self.apply_plugin_input_interceptor(semantic_bytes, cx)?;
        // Command/secret tracking and plugins consume the logical input. Only
        // the PTY sees the negotiated keyboard envelope; plugin replacements
        // remain literal input, matching the existing hook contract.
        let unchanged =
            matches!(&bytes, InterceptedInput::Original(_)) || &*bytes == semantic_bytes;
        let wire_bytes = if unchanged {
            encoded_key.unwrap_or(semantic_bytes)
        } else {
            &bytes
        };
        self.arm_command_inference(&bytes);
        if let Some(mode) = self.send_terminal_bytes(wire_bytes, unchanged, None, cx) {
            self.observe_user_input("protocol", &bytes, mode, cx);
            self.restore_live_output_after_user_input();
            return Some(unchanged);
        }
        None
    }

    fn broadcast_user_input(
        &self,
        kind: TerminalBroadcastInputKind,
        bytes: &[u8],
        cx: &mut Context<Self>,
    ) {
        let Some(broadcaster) = &self.input_broadcaster else {
            return;
        };
        // The callback is synchronous and receives borrowed input so commands
        // are never retained in pane events, logs, or background tasks.
        broadcaster(kind, bytes, None, cx);
    }

    fn send_text(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        if !self.terminal_accepts_input() {
            return false;
        }

        if self.terminal.lock().write_text(text).is_ok() {
            self.restore_live_output_after_user_input();
            if let Some(recorder) = self.recorder.as_mut() {
                recorder.record_input(text);
            }
            self.last_terminal_input = Instant::now();
            self.reset_cursor_blink(cx);
            cx.notify();
            return true;
        }
        false
    }

    fn restore_live_output_after_user_input(&mut self) {
        if !viewport_needs_live_output_restore(
            self.snapshot.display_offset,
            self.smooth_scroll_offset_px,
            self.smooth_scroll_animation.is_some(),
        ) {
            return;
        }

        // User-originated input should reveal the live prompt without changing
        // the viewport for mouse reports or terminal-owned protocol responses.
        let snapshot = {
            let mut terminal = self.terminal.lock();
            terminal.scroll_to_bottom();
            terminal.snapshot_consuming_damage()
        };
        self.clear_smooth_scroll_remainder();
        self.snapshot = self.stamp_snapshot(snapshot);
    }

    fn apply_plugin_input_interceptor<'a>(
        &mut self,
        bytes: &'a [u8],
        cx: &mut Context<Self>,
    ) -> Option<InterceptedInput<'a>> {
        let Some(interceptor) = &self.plugin_input_interceptor else {
            return Some(InterceptedInput::Original(bytes));
        };
        // Plugin input hooks run before command tracking and shell writes so a
        // transformed or suppressed payload has the same boundary as Tauri.
        match interceptor(bytes, self.plugin_session_id.as_deref()) {
            TerminalInputInterceptorResult::Continue(bytes) => {
                Some(InterceptedInput::Plugin(Zeroizing::new(bytes)))
            }
            TerminalInputInterceptorResult::Suppress => None,
            TerminalInputInterceptorResult::LocalEcho { echo, send } => {
                let echo = Zeroizing::new(echo);
                let send = send.map(|bytes| InterceptedInput::Plugin(Zeroizing::new(bytes)));
                if !echo.is_empty() {
                    // Screen-only rendering: bypasses TerminalEvent::Output, so
                    // the recorder and session log never observe these bytes.
                    // The pane snapshot must be retaken immediately: a fully
                    // suppressed keystroke never reaches the session, so
                    // nothing else would repaint the echoed character.
                    let snapshot = {
                        let mut terminal = self.terminal.lock();
                        terminal.feed_local_display(&echo);
                        // Prune selection against the published baseline before
                        // scrolling to bottom and consume damage under the same
                        // lock so the stamped snapshot is an exact pane baseline.
                        if self.snapshot.display_offset == 0 {
                            terminal.scroll_to_bottom();
                            terminal.snapshot_incremental(&self.snapshot)
                        } else {
                            let _ = terminal.snapshot_incremental(&self.snapshot);
                            terminal.scroll_to_bottom();
                            terminal.snapshot_consuming_damage()
                        }
                    };
                    self.clear_smooth_scroll_remainder();
                    self.snapshot = self.stamp_snapshot(snapshot);
                    cx.notify();
                }
                send
            }
        }
    }

    fn observe_user_input(
        &mut self,
        source: &'static str,
        bytes: &[u8],
        mode: TermMode,
        cx: &mut Context<Self>,
    ) {
        // Any interactive input after arming a drop upload invalidates the pending
        // handshake so unrelated commands cannot consume stale dropped files.
        self.invalidate_drop_fallback_state();
        // Only activity crosses into background rendering; input contents stay pane-owned.
        cx.emit(TerminalPaneEvent::InputActivity);
        let now = Instant::now();
        if self.observe_privilege_in_mode(source, bytes, now, mode, cx)
            == PrivilegeInputObservation::SecretEntry
        {
            return;
        }
        self.observe_inference_input(bytes, mode);
        let Some(command) = self.observe_autosuggest_in_mode(bytes, mode) else {
            return;
        };
        self.observe_current_directory_submitted_command(&command, cx);
        let broadcast = self.broadcast_parent_id.is_some();
        if self.shell_integration_status.detected
            || (!broadcast
                && !self.command_fact_ledger.audit_enabled()
                && (self.supports_command_inference()
                    || !self.settings.command_marks_user_input_observed))
        {
            return;
        }
        let parent_id = self
            .broadcast_parent_id
            .as_deref()
            .filter(|id| !id.is_empty())
            .map(str::to_string);
        let source = if broadcast {
            TerminalCommandMarkDetectionSource::Broadcast
        } else {
            TerminalCommandMarkDetectionSource::UserInputObserved
        };
        let mark_id =
            self.begin_command_mark_with_parent(&command, source, parent_id.as_deref(), cx);
        if broadcast {
            self.last_broadcast_mark_id = mark_id;
        }
    }

    fn observe_privilege_input(
        &mut self,
        source: &'static str,
        bytes: &[u8],
        now: Instant,
        cx: &mut Context<Self>,
    ) -> PrivilegeInputObservation {
        let mode = self.terminal.lock().mode();
        self.observe_privilege_in_mode(source, bytes, now, mode, cx)
    }
    fn observe_privilege_in_mode(
        &mut self,
        source: &'static str,
        bytes: &[u8],
        now: Instant,
        mode: TermMode,
        cx: &mut Context<Self>,
    ) -> PrivilegeInputObservation {
        if !privilege_prompt_input_tracking_available(mode) {
            return PrivilegeInputObservation::Normal;
        }
        let previous_state_generation = self.privilege_prompt_tracker.state_generation();
        let observation = self
            .privilege_prompt_tracker
            .observe_user_input_bytes(bytes, now);
        self.finish_privilege_prompt_tracker_update(previous_state_generation, cx);
        log_privilege_prompt_terminal_pane(format_args!(
            "input observed: source={} has_cr={} has_lf={} observation={}",
            source,
            bytes.contains(&b'\r'),
            bytes.contains(&b'\n'),
            privilege_input_observation_name(observation)
        ));
        if observation == PrivilegeInputObservation::SecretEntry {
            self.clear_inference_input();
            self.reset_history_input();
            self.autosuggest_prompt_active = false;
            if self.clear_privilege_prompt_inline_hint() {
                cx.notify();
            }
        }
        observation
    }

    fn observe_autosuggest_input_bytes(
        &mut self,
        bytes: &[u8],
        _cx: &mut Context<Self>,
    ) -> Option<Zeroizing<String>> {
        let mode = self.terminal.lock().mode();
        self.observe_autosuggest_in_mode(bytes, mode)
    }
    fn observe_autosuggest_in_mode(
        &mut self,
        bytes: &[u8],
        mode: TermMode,
    ) -> Option<Zeroizing<String>> {
        if !self.history_input_available(mode) {
            self.reset_history_input();
            self.autosuggest_prompt_active = false;
            return None;
        }
        let (command, changed) = self.input_tracker.apply_input(bytes);
        // History navigation and completion invalidate the reconstructed command,
        // but Enter still transfers input ownership away from the shell prompt.
        if bytes.contains(&b'\r') || bytes.contains(&b'\n') {
            self.autosuggest_prompt_active = false;
        }
        if changed {
            self.autosuggest_scroll.scroll_to_top_of_item(0);
            self.suggestion_draft_changed();
        }
        let command = Zeroizing::new(command?);
        self.autosuggest_prompt_active = false;
        let fallback = self.ssh_client_side_history_fallback_active();
        if fallback && !ssh_history_input_echoed(&self.terminal.lock().snapshot(), &command) {
            return None;
        }
        self.command_fact_ledger
            .record_runtime_autosuggest_command(&command);
        self.command_history.record(&command);
        // A fallback entry belongs only to history, not directory tracking, marks, audit or AI.
        (!fallback).then_some(command)
    }

    fn observe_current_directory_submitted_command(
        &mut self,
        command: &str,
        cx: &mut Context<Self>,
    ) {
        if !self.settings.current_directory_awareness_enabled || self.cwd_is_shell_integrated() {
            return;
        }
        let cwd = self
            .pending_cwd
            .as_ref()
            .map(|pending| pending.path.as_str())
            .or(self.cwd.as_deref());
        if let Some(next_cwd) = cwd_after_simple_cd_command(command, cwd) {
            // The pending state lets the UI follow a submitted simple `cd`
            // immediately without treating terminal viewport text as evidence.
            self.set_pending_current_working_directory_from_terminal_action(
                next_cwd,
                command.to_string(),
                cx,
            );
        }
    }

    fn cwd_is_shell_integrated(&self) -> bool {
        self.cwd_source == Some(TerminalWorkingDirectorySource::ShellIntegration)
    }

    pub fn terminal_accepts_input(&self) -> bool {
        if self.shell_ide_preparing {
            return false;
        }
        #[cfg(test)]
        if self.test_accepts_input {
            return !self.input_locked;
        }
        let terminal_interactive = self.terminal.lock().is_interactive();
        self.terminal_accepts_input_with_interactive_state(terminal_interactive)
    }

    fn terminal_accepts_input_with_interactive_state(&self, terminal_interactive: bool) -> bool {
        if self.shell_ide_preparing {
            return false;
        }
        #[cfg(test)]
        if self.test_accepts_input {
            // Unit tests can exercise input routing without creating a live PTY.
            return !self.input_locked;
        }
        !self.input_locked && !self.terminal_exited && terminal_interactive
    }

    fn commit_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.marked_text.take().is_some() {
            cx.notify();
        }
        if let Some(prompt) = self.tmux_prompt.as_mut() {
            prompt
                .value
                .extend(text.chars().filter(|character| !character.is_control()));
            cx.notify();
            return;
        }
        let secret_entry = self.input_answers_privilege_prompt(text.as_bytes());
        if self.commit_text_without_broadcast(text, cx) && !secret_entry {
            self.broadcast_user_input(TerminalBroadcastInputKind::Text, text.as_bytes(), cx);
        }
    }

    fn commit_text_without_broadcast(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        if self.modem_transfer_active() || !self.terminal_accepts_input() {
            return false;
        }
        let Some(bytes) = self.apply_plugin_input_interceptor(text.as_bytes(), cx) else {
            return false;
        };
        let mode = self.terminal.lock().mode();
        self.delete_free_type_selection_if_active(mode, cx);
        // Plugin substitutions are already wire bytes; only unchanged committed
        // text is encoded according to the receiving terminal's character set.
        let original = (&*bytes == text.as_bytes()).then_some(text);
        let encoded = original
            .and_then(|text| encoded_commit(mode, text))
            .map(Zeroizing::new);
        let wire = encoded.as_ref().map_or(&*bytes, |s| s.as_bytes());
        self.arm_command_inference(&bytes);
        if let Some(mode) = self.send_terminal_bytes(
            wire,
            original.is_some(),
            original.filter(|_| encoded.is_none()),
            cx,
        ) {
            self.observe_user_input("text", &bytes, mode, cx);
            self.restore_live_output_after_user_input();
            return true;
        }
        false
    }

    fn set_marked_text(
        &mut self,
        text: &str,
        selected_range_utf16: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        if text.is_empty() {
            self.marked_text = None;
        } else if self.marked_text.as_ref().is_none_or(|old| &old[..] != text) {
            self.marked_text = Some(Arc::new(TerminalPreedit::new(text.to_owned())));
        }
        if self.marked_text.is_some() {
            self.invalidate_drop_fallback_state();
        }
        cx.emit(TerminalPaneEvent::InputActivity);
        self.marked_text_caret_utf16 = selected_range_utf16.map(|range| range.end);
        // Composition edits are typing; keep the caret solid like other key input.
        self.reset_cursor_blink(cx);
        cx.notify();
    }

    fn marked_text_cells_before_utf16(&self, utf16_offset: usize) -> usize {
        self.marked_text
            .as_deref()
            .map_or(0, |text| text.cells_before(utf16_offset))
    }

    fn clear_marked_text(&mut self, cx: &mut Context<Self>) {
        if self.marked_text.take().is_some() {
            cx.notify();
        }
    }

    fn marked_text_range(&self) -> Option<Range<usize>> {
        self.marked_text.as_ref().map(|text| 0..text.utf16_len())
    }

    fn observe_host_window(
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> [Subscription; 4] {
        [
            cx.on_focus_in(focus, window, |this, _, cx| {
                this.handle_focus_change(true, cx)
            }),
            cx.on_focus_out(focus, window, |this, _, _, cx| {
                this.handle_focus_change(false, cx)
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                this.sync_window_state(window.is_window_active(), window.is_visible(), cx);
            }),
            cx.observe_window_visibility(window, |this, visibility, window, cx| {
                this.sync_window_state(window.is_window_active(), visibility.is_visible(), cx);
            }),
        ]
    }

    fn bind_host_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = window.window_handle().window_id();
        if self.observed_window == id {
            return;
        }
        // A detached pane keeps its entity, but its old window no longer controls pacing.
        self.observed_window = id;
        self.cursor_layer = None;
        self.window_subscriptions = Self::observe_host_window(&self.focus_handle, window, cx);
        self.sync_window_state(window.is_window_active(), window.is_visible(), cx);
        let focused = self.focus_handle.is_focused(window);
        if self.focused != focused {
            self.handle_focus_change(focused, cx);
        }
    }

    fn sync_window_state(&mut self, active: bool, visible: bool, cx: &mut Context<Self>) {
        if !active || !visible {
            self.mime_grant = None;
            self.mime_sender = None;
        }
        let mut changed = false;
        if !active && self.selecting {
            self.selecting = false;
            self.selection_autoscroll_position = None;
            changed = true;
        }
        if self.window_active == active && self.window_visible == visible {
            if changed {
                cx.notify();
            }
            return;
        }
        let was_presented = self.is_presented();
        self.window_active = active;
        self.window_visible = visible;
        if !active {
            self.close_suggestion_popup();
        }
        self.reset_cursor_blink(cx);
        if was_presented != self.is_presented() {
            self.presentation_changed(false, cx);
        } else if self.is_presented() {
            self.wake_terminal_scheduler();
            cx.notify();
        }
    }

    fn should_blink_cursor(&self, mode: TermMode) -> bool {
        if !self.window_active || !self.is_presented() || !self.focused || self.terminal_exited {
            return false;
        }
        // A pending snapshot can make an offscreen cursor visible again.
        if !self.snapshot_dirty {
            let snapshot = self.displayed_snapshot();
            if snapshot.cursor_row >= snapshot.rows
                || snapshot.cursor_col >= snapshot.cols
                || (snapshot.cursor_shape == oxideterm_terminal::TerminalCursorShape::Hidden
                    && self.marked_text.is_none())
            {
                return false;
            }
        }
        should_blink_cursor_for_mode(
            self.settings.blink_mode,
            self.focused,
            self.cursor_blink_terminal_enabled,
            mode.contains(TermMode::ALT_SCREEN),
            self.preferences.cursor_shape,
        )
    }

    fn set_cursor_phase(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.cursor_visible == visible {
            return;
        }
        self.cursor_visible = visible;
        if let Some(layer) = &self.cursor_layer {
            layer.set_visible(visible, cx);
        }
    }

    fn reset_cursor_blink(&mut self, cx: &mut Context<Self>) {
        self.set_cursor_phase(true, cx);
        self.last_cursor_blink = Instant::now();
    }

    fn update_cursor_blink(&mut self, mode: TermMode, cx: &mut Context<Self>) {
        if !self.should_blink_cursor(mode) {
            self.reset_cursor_blink(cx);
        } else if self.last_cursor_blink.elapsed() >= CURSOR_BLINK_INTERVAL {
            self.set_cursor_phase(!self.cursor_visible, cx);
            self.last_cursor_blink = Instant::now();
        }
    }

    pub fn apply_viewport_bounds(
        &mut self,
        bounds: Bounds<Pixels>,
        scale_factor: f32,
        cx: &mut Context<Self>,
    ) {
        if self.bounds != Some(bounds) {
            self.clear_terminal_interactions(cx);
        }
        self.bounds = Some(bounds);
        self.viewport_scale_factor_bits = Some(scale_factor.to_bits());
        self.viewport_gutter_cells = self.gutter_cells();
        if self.cast_grid {
            return;
        }
        let resize = self.grid_size_for_viewport(bounds, scale_factor);

        if self.last_pty_resize == Some(resize)
            && self.last_pixel_area == self.measured_resize(resize).area()
            && (self.snapshot.cols, self.snapshot.rows) == (resize.0, resize.1)
        {
            // Returning to the settled viewport must discard any intermediate animation size.
            self.pending_pty_resize = None;
            self.pty_resize_task = None;
            return;
        }
        if self.pending_pty_resize == Some(resize) {
            return;
        }

        self.pending_pty_resize = Some(resize);
        self.pty_resize_generation = self.pty_resize_generation.wrapping_add(1);
        self.schedule_pty_resize(cx);
    }

    fn measured_resize(
        &self,
        (cols, rows, w, h): (usize, usize, u16, u16),
    ) -> oxideterm_terminal::TerminalResize {
        match self.viewport_scale_factor_bits.map(f32::from_bits) {
            Some(scale) => oxideterm_terminal::TerminalResize::measured(
                cols,
                rows,
                self.metrics.cell_width_f32() * scale,
                self.metrics.line_height_f32() * scale,
            ),
            None => oxideterm_terminal::TerminalResize::new(cols, rows, w, h),
        }
    }

    fn grid_size_for_viewport(
        &self,
        bounds: Bounds<Pixels>,
        scale_factor: f32,
    ) -> (usize, usize, u16, u16) {
        let cell_width = self.metrics.cell_width_f32();
        let line_height = self.metrics.line_height_f32();
        let width = terminal_grid_span_for_viewport(
            bounds.size.width,
            cell_width,
            self.timestamp_gutter_width() + self.command_mark_gutter_width(),
        );
        let height =
            (f32::from(bounds.size.height) - TERMINAL_CONTENT_PADDING * 2.0).max(line_height * 2.0);
        let cols = whole_cells_in_span(width, cell_width).max(2);
        let rows = whole_cells_in_span(height, line_height).max(2);
        let cell_width_px = (cell_width * scale_factor).ceil().max(1.0) as u16;
        let cell_height_px = (line_height * scale_factor).ceil().max(1.0) as u16;
        (cols, rows, cell_width_px, cell_height_px)
    }

    fn schedule_pty_resize(&mut self, cx: &mut Context<Self>) {
        let generation = self.pty_resize_generation;
        // The pane owns this retry/acknowledgement loop. Replacing the target, changing
        // preferences, or dropping the pane cancels it without touching the shared node.
        self.pty_resize_task = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(PTY_RESIZE_DEBOUNCE).await;
                let retry = weak.update(cx, |view, cx| {
                    if generation != view.pty_resize_generation {
                        return false;
                    }
                    if view.terminal_exited {
                        view.pending_pty_resize = None;
                        return false;
                    }
                    view.flush_pending_pty_resize(generation, cx);
                    view.pending_pty_resize.is_some()
                });
                if !matches!(retry, Ok(true)) {
                    break;
                }
            }
        }));
    }

    pub fn resize_grid(
        &mut self,
        cols: usize,
        rows: usize,
        cx: &mut Context<Self>,
    ) -> Result<(usize, usize), String> {
        // Preserve the pane's measured cell size while changing only the requested grid.
        let (_, _, cell_width_px, cell_height_px) = self.last_pty_resize.unwrap_or_else(|| {
            (
                self.snapshot.cols,
                self.snapshot.rows,
                self.metrics.cell_width_f32().ceil().max(1.0) as u16,
                self.metrics.line_height_f32().ceil().max(1.0) as u16,
            )
        });
        // A mounted pane cannot expose rows below its physical viewport through
        // scrollback. Headless/new panes retain the caller's initial geometry.
        let (cols, rows) = self.bounds.map_or((cols, rows), |bounds| {
            let (visible_cols, visible_rows, _, _) = self.grid_size_for_viewport(
                bounds,
                self.viewport_scale_factor_bits.map_or(1.0, f32::from_bits),
            );
            (cols.min(visible_cols), rows.min(visible_rows))
        });
        let requested = (cols, rows, cell_width_px, cell_height_px);
        let previous_pending = self.pending_pty_resize.replace(requested);
        self.flush_pending_pty_resize(self.pty_resize_generation, cx);
        if self.last_pty_resize != Some(requested) {
            // Rejected external requests must not outlive their failure response or
            // replace a pending layout update. Its existing retry task still owns that target.
            self.pending_pty_resize = previous_pending;
            return Err("The terminal backend rejected the requested grid size.".to_string());
        }
        self.pty_resize_generation = self.pty_resize_generation.wrapping_add(1);
        self.pty_resize_task = None;
        if self.pending_pty_resize.is_some() {
            self.schedule_pty_resize(cx);
        }
        Ok((cols, rows))
    }

    fn flush_pending_pty_resize(&mut self, generation: u64, cx: &mut Context<Self>) {
        if generation != self.pty_resize_generation {
            return;
        }
        let Some((cols, rows, cell_width_px, cell_height_px)) = self.pending_pty_resize else {
            return;
        };
        let resize = (cols, rows, cell_width_px, cell_height_px);
        let measured = self.measured_resize(resize);
        let submitted =
            self.last_pty_resize == Some(resize) && self.last_pixel_area == measured.area();
        // The displayed snapshot can lag an accepted resize. A cell-metric-only
        // update must not wait for a second reflow event that the backend won't emit.
        let grid_changed = self.last_pty_resize.map_or(
            self.snapshot.cols != cols || self.snapshot.rows != rows,
            |(previous_cols, previous_rows, _, _)| (previous_cols, previous_rows) != (cols, rows),
        );

        let next = {
            let mut terminal = self.terminal.lock();
            if !submitted && terminal.request_measured_resize(measured).is_err() {
                // Backpressure must not discard the latest measured geometry.
                return;
            }
            // Resize acceptance only queues work for SSH. Never wait for its
            // parser lock on the UI thread, including on acknowledgement retries.
            terminal.try_render_snapshot(&self.snapshot, true)
        };
        if !submitted {
            // Remember acceptance even if the parser is busy, so retries only
            // observe the grid instead of enqueueing the same resize again.
            self.last_pty_resize = Some(resize);
            self.last_pixel_area = measured.area();
            if grid_changed {
                self.autosuggest_input_start = None;
                // The parser publishes the rebased prompt and input together.
                if let Some(prompt) = &mut self.ai_command_prompt {
                    prompt.observation = PromptObservation::Unknown;
                }
                // Keep collapse identities while the parser publishes rebased boundaries.
                self.command_reflow_pending = true;
                self.cancel_deferred_selection();
            }
        }
        let Some((snapshot, selection, mode)) = next else {
            return;
        };
        if (snapshot.cols, snapshot.rows) == (cols, rows) {
            self.pending_pty_resize = None;
        }
        // A successful incremental read consumes damage, even if the queued
        // resize has not run yet. Always retain that frame and its selection.
        self.clear_smooth_scroll_remainder();
        self.render_mode = mode;
        self.snapshot = self.stamp_snapshot_with_selection(snapshot, selection);
        self.mark_terminal_content_changed(cx);
        cx.notify();
    }

    fn content_origin(&self) -> gpui::Point<Pixels> {
        self.bounds
            .map(|bounds| bounds.origin)
            .unwrap_or_else(|| gpui::point(px(0.0), px(0.0)))
    }

    fn gutter_buffer_lines(&self) -> usize {
        self.snapshot
            .scrollback_lines
            .saturating_add(self.snapshot.rows)
    }

    fn gutter_cells(&self) -> usize {
        oxideterm_gpui_terminal_view::metrics::terminal_gutter_cells(
            self.terminal_timestamps_enabled,
            self.preferences.timestamp_precision,
            self.terminal_line_numbers_enabled,
            self.gutter_buffer_lines(),
        )
    }

    fn timestamp_gutter_width(&self) -> f32 {
        oxideterm_gpui_terminal_view::metrics::terminal_gutter_width(
            &self.metrics,
            self.terminal_timestamps_enabled,
            self.preferences.timestamp_precision,
            self.terminal_line_numbers_enabled,
            self.gutter_buffer_lines(),
        )
    }

    fn terminal_content_padding_x(&self) -> f32 {
        TERMINAL_CONTENT_PADDING + self.timestamp_gutter_width() + self.command_mark_gutter_width()
    }

    fn terminal_horizontal_scroll_limit(&self) -> Pixels {
        self.logical_viewport()
            .map_or(px(0.0), |view| self.long_line_limit(view))
    }

    fn command_mark_gutter_width(&self) -> f32 {
        // Only changing the preference resizes the grid, not hover or TUI state.
        if self.preferences.command_folding_enabled {
            self.metrics.cell_width_f32()
        } else {
            0.0
        }
    }

    /// Detached windows reuse the same pane but have an opaque native backdrop.
    pub fn set_native_backdrop(&mut self, enabled: bool) -> bool {
        if self.native_backdrop == enabled {
            return false;
        }
        self.native_backdrop = enabled;
        true
    }

    pub fn set_sheet_corners(
        &mut self,
        corners: oxideterm_gpui_terminal_view::surface::TerminalSheetCorners,
    ) -> bool {
        if self.sheet_corners == corners {
            return false;
        }
        self.sheet_corners = corners;
        true
    }

    pub(super) fn effective_padding_insets(
        &self,
    ) -> oxideterm_gpui_terminal_view::surface::TerminalEdgeInsets {
        self.sheet_corners.resolve(
            self.preferences.padding_horizontal,
            self.preferences.padding_vertical,
            self.terminal_chrome_height() > 0.0,
        )
    }

    pub fn cursor_anchor(&self) -> Option<TerminalCursorAnchor> {
        let bounds = self.bounds?;
        let cursor_bounds = self.layout_cache.borrow_mut().ime_bounds(
            self.displayed_snapshot(),
            &self.metrics,
            self.settings.bidi_enabled,
        )?;
        let insets = self.effective_padding_insets();
        // The app layer owns overlays such as inline AI chat, but only the
        // terminal pane knows the bidi-aware cursor visual column and measured
        // cell metrics. Expose pane-local facts rather than making workspace
        // code duplicate terminal layout math.
        Some(TerminalCursorAnchor {
            x: insets.left + f32::from(cursor_bounds.origin.x) + self.terminal_content_padding_x()
                - f32::from(self.pinned_horizontal_offset()),
            y: insets.top + f32::from(cursor_bounds.origin.y) + TERMINAL_CONTENT_PADDING,
            line_height: self.metrics.line_height_f32(),
            char_width: self.metrics.cell_width_f32(),
            container_width: f32::from(bounds.size.width) + insets.left + insets.right,
            container_height: f32::from(bounds.size.height) + insets.top + insets.bottom,
        })
    }
}

impl EventEmitter<TerminalPaneEvent> for TerminalPane {}

pub use oxideterm_gpui_terminal_view::input::paste_needs_confirmation;

fn terminal_trigger_input(text: &str, append_enter: bool) -> Option<Zeroizing<String>> {
    if text.is_empty() && !append_enter {
        return None;
    }
    let mut input = Zeroizing::new(text.to_string());
    if append_enter {
        input.push('\r');
    }
    Some(input)
}

fn graphics_limits(preferences: &TerminalUiPreferences) -> oxideterm_terminal::GraphicsLimits {
    let graphics = preferences.render_policy.terminal_graphics;
    oxideterm_terminal::GraphicsLimits {
        pixel_limit: graphics.pixel_limit.min(u32::MAX as usize) as u32,
        storage_limit_mb: if graphics.decode_images {
            graphics
                .storage_limit_bytes
                .div_ceil(1024 * 1024)
                .min(u32::MAX as usize) as u32
        } else {
            0
        },
    }
}

fn graphics_options_from_preferences(preferences: &TerminalUiPreferences) -> GraphicsOptions {
    let mut options = GraphicsOptions {
        show_placeholder: preferences
            .render_policy
            .terminal_graphics
            .show_placeholders,
        ..GraphicsOptions::default()
    };
    options.set_limits(graphics_limits(preferences));
    options
}

fn hex_color(color: u32) -> String {
    format!("#{:06x}", color & 0x00ff_ffff)
}

fn build_osc52_clipboard_response(
    allowed: bool,
    read_clipboard: impl FnOnce() -> Option<String>,
    formatter: &(dyn Fn(&str) -> String + Send + Sync),
) -> Option<Zeroizing<String>> {
    if !allowed {
        return None;
    }
    // OSC 52 reads can expose arbitrary clipboard data, so clear both temporary UI and wire
    // copies immediately after the protocol response is submitted.
    let text = Zeroizing::new(read_clipboard()?);
    Some(Zeroizing::new(formatter(&text)))
}

fn whole_cells_in_span(span: f32, cell_span: f32) -> usize {
    let cells = span / cell_span;
    let nearest_integer = cells.round();
    if (cells - nearest_integer).abs() <= 0.0001 {
        nearest_integer.max(0.0) as usize
    } else {
        cells.floor().max(0.0) as usize
    }
}

fn terminal_grid_span_for_viewport(
    viewport_width: Pixels,
    cell_width: f32,
    left_gutter_width: f32,
) -> f32 {
    // Overlay scrollbars never subtract from the PTY grid width.
    // Timestamps, line numbers, and command-fold gutters fit within the viewport;
    // horizontal overflow is handled explicitly by Long Line View.
    (f32::from(viewport_width) - TERMINAL_CONTENT_PADDING * 2.0 - left_gutter_width)
        .max(cell_width * 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, sync::Arc};

    use gpui::{AppContext, IntoElement, Render, TestAppContext, div};
    use oxideterm_terminal::{
        TerminalAttrs, TerminalCell, TerminalColor, TerminalCursorShape, TerminalRow,
    };

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires native fonts and a Metal device"]
    fn wide_han_run_renders_at_the_same_pixels_as_independent_cells() {
        let mut cx = gpui::HeadlessAppContext::with_platform(
            Arc::new(gpui_apple::AppleTextSystem::new()),
            Arc::new(()),
            gpui_platform::current_headless_renderer,
        );
        let window = cx
            .open_window(gpui::size(px(320.), px(120.)), |window, cx| {
                cx.new(|cx| {
                    TerminalPane::new_recording_playback(
                        32,
                        5,
                        TerminalUiPreferences {
                            character_spacing: 1.12,
                            cursor_blink: false,
                            ..Default::default()
                        },
                        window,
                        cx,
                    )
                    .unwrap()
                })
            })
            .unwrap();
        let mut frame = |text: &str| {
            cx.update(|cx| {
                window
                    .update(cx, |pane, _, cx| {
                        pane.feed_recording_output(
                            format!("\x1b[?25l\x1b[H\x1b[2K{text}").as_bytes(),
                            cx,
                        );
                    })
                    .unwrap()
            });
            cx.update_window(window.into(), |_, window, cx| window.draw(cx).clear(cx))
                .unwrap();
            cx.capture_screenshot(window.into()).unwrap()
        };
        let empty = frame("");
        let odd = frame("连  成");
        let even = frame("  接  功");
        let together = frame("连接成功");
        assert!(
            odd != empty && even != empty,
            "both reference frames must contain ink"
        );
        for (x, y, pixel) in together.enumerate_pixels() {
            let first = odd.get_pixel(x, y);
            let expected = if first != empty.get_pixel(x, y) {
                first
            } else {
                even.get_pixel(x, y)
            };
            assert_eq!(pixel, expected, "glyph placement differs at ({x}, {y})");
        }
    }

    #[gpui::test]
    fn plugin_text_action_captures_selection_before_focus_or_output_changes(
        cx: &mut TestAppContext,
    ) {
        let (pane, cx) = cx.add_window_view(|window, cx| {
            TerminalPane::new_recording_playback(80, 24, Default::default(), window, cx).unwrap()
        });
        pane.update(cx, |pane, cx| {
            pane.terminal.lock().feed_recording_output(b"captured text");
            let snapshot = pane.terminal.lock().snapshot();
            pane.snapshot = pane.stamp_snapshot(snapshot);
            pane.set_selection(Some(TerminalSelection {
                anchor: TerminalGridPoint { line: 0, col: 0 },
                head: TerminalGridPoint { line: 0, col: 7 },
                mode: TerminalSelectionMode::Simple,
            }));
            pane.request_plugin_text_action(
                TerminalPluginTextAction {
                    plugin_id: "test.tools".into(),
                    tab_id: "tools".into(),
                    control_id: "text".into(),
                    label: "Process".into(),
                },
                cx,
            );
            pane.set_selection(None);
            pane.terminal.lock().feed_recording_output(b"\rreplaced");
            assert_eq!(
                pane.take_context_action_request(),
                Some(TerminalContextAction::PluginTextTool)
            );
            let (target, text) = pane.take_plugin_text_request().unwrap();
            assert_eq!(
                (
                    target.plugin_id.as_str(),
                    target.tab_id.as_str(),
                    target.control_id.as_str()
                ),
                ("test.tools", "tools", "text")
            );
            assert_eq!(text.as_str(), "captured");
            assert!(pane.take_plugin_text_request().is_none());
        });
    }

    #[gpui::test]
    fn hidden_render_cache_preserves_output_selection_and_scroll(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(80, 24, Default::default(), window, cx)
                    .unwrap()
            })
        });
        pane.update(cx, |pane, cx| {
            pane.feed_recording_output("kept selection\r\n".repeat(80).as_bytes(), cx);
            pane.terminal.lock().scroll_lines(20);
            let snapshot = pane.terminal.lock().snapshot();
            pane.snapshot = pane.stamp_snapshot(snapshot);
            pane.set_selection(Some(TerminalSelection {
                anchor: TerminalGridPoint { line: -20, col: 0 },
                head: TerminalGridPoint { line: -20, col: 3 },
                mode: TerminalSelectionMode::Simple,
            }));
            pane.set_render_cache_visible(false, cx);
            assert_eq!(
                pane.next_maintenance_interval(),
                None,
                "an unmeasured hidden pane must not poll for its first layout"
            );
            pane.feed_recording_output(b"late", cx);
            let before = pane.terminal.lock().snapshot().display_offset;
            let history = pane
                .shared_session()
                .lock()
                .history_capture(false, true, None, 16 * 1024 * 1024, &|| false)
                .unwrap();
            assert_eq!(
                history.rows.as_ref().unwrap().last().unwrap().text.as_str(),
                "late"
            );
            assert_eq!(pane.terminal.lock().snapshot().display_offset, before);
            assert_eq!(pane.selected_text_snapshot().as_deref(), Some("kept"));
            let source = pane.terminal.lock().search_source().unwrap();
            assert_eq!(
                source
                    .search_matches("late", &|| false)
                    .iter()
                    .map(|hit| (hit.line, hit.start_col, hit.end_col))
                    .collect::<Vec<_>>(),
                vec![(23, 0, 4)]
            );
            pane.set_render_cache_visible(true, cx);
        });
        cx.update(|window, cx| {
            pane.update(cx, |pane, cx| {
                let _ = pane.render(window, cx).into_any_element();
                assert_eq!(pane.snapshot.display_offset, 20);
                assert_eq!(pane.selected_text_snapshot().as_deref(), Some("kept"));
                assert!(pane.ai_buffer_snapshot().ends_with("late"));
            })
        });
    }

    #[gpui::test]
    fn context_menu_is_discarded_when_keyboard_focus_leaves_the_pane(cx: &mut TestAppContext) {
        let (pane, cx) = cx.add_window_view(|window, cx| {
            TerminalPane::new_recording_playback(80, 24, Default::default(), window, cx).unwrap()
        });
        cx.simulate_resize(gpui::size(px(800.0), px(600.0)));
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let other_focus = cx.update(|_, cx| cx.focus_handle());
        for serial_transfer_menu in [false, true] {
            cx.update(|window, cx| {
                pane.update(cx, |pane, cx| pane.focus(window, cx));
            });
            cx.run_until_parked();
            pane.update(cx, |pane, cx| {
                pane.bounds = Some(gpui::Bounds::new(
                    gpui::point(px(0.0), px(0.0)),
                    gpui::size(px(800.0), px(600.0)),
                ));
                pane.open_terminal_context_menu(
                    &gpui::MouseDownEvent {
                        position: gpui::point(px(100.0), px(100.0)),
                        button: gpui::MouseButton::Right,
                        ..Default::default()
                    },
                    cx,
                );
                pane.context_menu.as_mut().unwrap().serial_transfer_menu = serial_transfer_menu;
            });
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.focus(&other_focus, cx);
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();
            pane.read_with(cx, |pane, _| {
                assert!(
                    pane.context_menu.is_none(),
                    "a background pane must not retain its menu"
                );
            });
        }
    }

    #[gpui::test]
    fn context_menu_captures_openable_link_at_pointer_and_omits_plain_text(
        cx: &mut TestAppContext,
    ) {
        let (pane, cx) = cx.add_window_view(|window, cx| {
            TerminalPane::new_recording_playback(80, 24, Default::default(), window, cx).unwrap()
        });
        cx.simulate_resize(gpui::size(px(800.0), px(600.0)));
        cx.update(|window, cx| window.draw(cx).clear(cx));

        pane.update(cx, |pane, cx| {
            pane.settings.detect_file_paths_as_links = true;
            pane.feed_recording_output(
                b"see https://ubuntu.com/esm and /tmp/archive.tar.gz here\r\n",
                cx,
            );
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));

        pane.update(cx, |pane, cx| {
            pane.bounds = Some(gpui::Bounds::new(
                gpui::point(px(0.0), px(0.0)),
                gpui::size(px(800.0), px(600.0)),
            ));
            let origin = pane.content_origin();
            let padding_x = px(pane.terminal_content_padding_x());
            let cell_width = pane.metrics.cell_width;
            let cell_x = |col: usize| origin.x + padding_x + cell_width * (col as f32 + 0.5);
            let cell_y = origin.y + px(TERMINAL_CONTENT_PADDING) + pane.metrics.line_height * 0.5;

            // Right-clicking a URL exposes it for opening from the context menu.
            pane.open_terminal_context_menu(
                &gpui::MouseDownEvent {
                    position: gpui::point(cell_x(10), cell_y),
                    button: gpui::MouseButton::Right,
                    ..Default::default()
                },
                cx,
            );
            let url_link = pane
                .context_menu
                .as_ref()
                .and_then(|menu| menu.link.clone())
                .expect("right-clicking a URL must capture an openable link");
            assert_eq!(url_link.kind, TerminalLinkKind::Url);
            assert_eq!(url_link.target, "https://ubuntu.com/esm");

            // Right-clicking an openable path link captures it and activates through
            // the same link-opening path as click activation.
            pane.open_terminal_context_menu(
                &gpui::MouseDownEvent {
                    position: gpui::point(cell_x(35), cell_y),
                    button: gpui::MouseButton::Right,
                    ..Default::default()
                },
                cx,
            );
            let path_link = pane
                .context_menu
                .as_ref()
                .and_then(|menu| menu.link.clone())
                .expect("right-clicking an archive path must capture an openable link");
            assert_eq!(path_link.kind, TerminalLinkKind::Path);
            assert_eq!(path_link.target, "/tmp/archive.tar.gz");
            pane.activate_terminal_link(&path_link, cx);
            assert_eq!(
                pane.context_action_requested,
                Some(TerminalContextAction::PreviewArchiveCommand)
            );
            assert_eq!(
                pane.archive_path_requested.as_deref().map(String::as_str),
                Some("/tmp/archive.tar.gz")
            );

            // Right-clicking ordinary non-link text omits the open-link entry.
            pane.open_terminal_context_menu(
                &gpui::MouseDownEvent {
                    position: gpui::point(cell_x(1), cell_y),
                    button: gpui::MouseButton::Right,
                    ..Default::default()
                },
                cx,
            );
            assert_eq!(
                pane.context_menu
                    .as_ref()
                    .and_then(|menu| menu.link.as_ref()),
                None
            );
        });
    }

    #[cfg(unix)]
    #[gpui::test]
    fn shell_ide_is_available_for_a_live_local_terminal_and_hidden_in_playback(
        cx: &mut TestAppContext,
    ) {
        let (live, cx) = cx.add_window_view(|window, cx| {
            TerminalPane::new_local_with_config_and_preferences(
                LocalPtyConfig {
                    shell: Some(oxideterm_terminal::ShellInfo::new("sh", "sh", "/bin/sh")),
                    load_profile: false,
                    ..Default::default()
                },
                Default::default(),
                window,
                cx,
            )
            .unwrap()
        });
        assert!(live.read_with(cx, |pane, _| pane.can_open_shell_ide()));
        live.update(cx, |pane, cx| {
            let acquisition = pane.terminal.lock().acquire_shell_channel().unwrap();
            let lease = acquisition.blocking_recv().unwrap().unwrap();
            pane.recorder = Some(TerminalRecorder::start(
                DEFAULT_COLS,
                DEFAULT_ROWS,
                TerminalRecordingOptions {
                    capture_input: true,
                    title: None,
                    theme: None,
                },
            ));
            assert!(!pane.send_broadcast_input(TerminalBroadcastInputKind::Text, b"false && ", cx));
            drop(lease);
            // Only execution by the shell produces the contiguous output marker.
            let command = "printf 'pty-%s\\n' ok\r";
            assert!(pane.send_broadcast_input(
                TerminalBroadcastInputKind::Text,
                command.as_bytes(),
                cx
            ));
            let cast = pane.recorder.take().unwrap().stop();
            let recording =
                oxideterm_terminal_recording::AsciicastRecording::parse("broadcast.cast", &cast)
                    .unwrap();
            let inputs: Vec<_> = recording
                .events
                .iter()
                .filter(|event| {
                    event.kind == oxideterm_terminal_recording::AsciicastEventKind::Input
                })
                .map(|event| event.data.as_str())
                .collect();
            assert_eq!(inputs, [command]);
        });
        let terminal = live.read_with(cx, |pane, _| pane.terminal.clone());
        let deadline = Instant::now() + Duration::from_secs(5);
        while !terminal.lock().buffer_text().contains("pty-ok") {
            assert!(
                Instant::now() < deadline,
                "the restored PTY did not execute the broadcast"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let playback = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(80, 24, Default::default(), window, cx)
                    .unwrap()
            })
        });
        assert!(!playback.read_with(cx, |pane, _| pane.can_open_shell_ide()));
    }

    #[cfg(unix)]
    #[gpui::test]
    fn temporary_encoding_override_and_hint_lifecycle(cx: &mut TestAppContext) {
        use oxideterm_terminal::{EncodingHint, TerminalEncoding};

        let sample_hint = || EncodingHint {
            suggestions: vec![TerminalEncoding::Gbk, TerminalEncoding::Gb18030],
            invalid_bytes: 16,
            sample_bytes: 128,
            invalid_ratio: 0.125,
        };

        let (live, cx) = cx.add_window_view(|window, cx| {
            TerminalPane::new_local_with_config_and_preferences(
                LocalPtyConfig {
                    shell: Some(oxideterm_terminal::ShellInfo::new("sh", "sh", "/bin/sh")),
                    load_profile: false,
                    ..Default::default()
                },
                Default::default(),
                window,
                cx,
            )
            .unwrap()
        });
        let playback = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(80, 24, Default::default(), window, cx)
                    .unwrap()
            })
        });

        playback.update(cx, |pane, cx| {
            assert!(!pane.supports_encoding_switch());
            pane.set_session_encoding(TerminalEncoding::Gbk, cx);
            assert_eq!(pane.terminal_encoding(), TerminalEncoding::Utf8);
            pane.handle_terminal_event(TerminalEvent::EncodingHint(sample_hint()), cx);
            assert_eq!(pane.encoding_hint(), None);
        });

        live.update(cx, |pane, cx| {
            assert!(pane.supports_encoding_switch());
            assert_eq!(pane.terminal_encoding(), TerminalEncoding::Utf8);

            // Encoding mismatch hints surface while in UTF-8 and can be dismissed.
            pane.handle_terminal_event(TerminalEvent::EncodingHint(sample_hint()), cx);
            assert_eq!(
                pane.encoding_hint().map(|hint| hint.suggestions.as_slice()),
                Some([TerminalEncoding::Gbk, TerminalEncoding::Gb18030].as_slice())
            );
            pane.dismiss_encoding_hint(cx);
            assert_eq!(pane.encoding_hint(), None);

            // Dismissal suppresses repeat hints until the session leaves UTF-8 or restarts.
            pane.handle_terminal_event(TerminalEvent::EncodingHint(sample_hint()), cx);
            assert_eq!(pane.encoding_hint(), None);

            // A temporary session encoding override survives global preference pushes.
            pane.set_session_encoding(TerminalEncoding::Gbk, cx);
            assert_eq!(pane.terminal_encoding(), TerminalEncoding::Gbk);
            let mut global_utf8 = TerminalUiPreferences::default();
            global_utf8.terminal_encoding = TerminalEncoding::Utf8;
            pane.set_preferences(global_utf8, cx);
            assert_eq!(pane.terminal_encoding(), TerminalEncoding::Gbk);
            pane.handle_terminal_event(TerminalEvent::EncodingHint(sample_hint()), cx);
            assert_eq!(pane.encoding_hint(), None);

            // Switching back to UTF-8 clears the dismissal so new mismatches can prompt again.
            pane.set_session_encoding(TerminalEncoding::Utf8, cx);
            assert_eq!(pane.terminal_encoding(), TerminalEncoding::Utf8);
            pane.handle_terminal_event(TerminalEvent::EncodingHint(sample_hint()), cx);
            assert_eq!(
                pane.encoding_hint().map(|hint| hint.suggestions.as_slice()),
                Some([TerminalEncoding::Gbk, TerminalEncoding::Gb18030].as_slice())
            );
        });
    }

    #[cfg(unix)]
    #[test]
    fn local_launch_returns_missing_directory_error_before_creating_a_view() {
        let directory = tempfile::tempdir().unwrap();
        let config = LocalPtyConfig {
            shell: Some(oxideterm_terminal::ShellInfo::new("sh", "sh", "/bin/sh")),
            cwd: Some(directory.path().join("missing-project")),
            ..Default::default()
        };
        assert!(
            TerminalPane::local_shared_session(config, &TerminalUiPreferences::default()).is_err()
        );
    }

    #[test]
    fn serial_output_is_coalesced_without_delaying_input_or_other_backends() {
        let elapsed = Duration::from_millis(5);
        assert_eq!(
            terminal_output_coalescing_delay(
                TerminalSessionKind::Serial,
                TerminalSchedulerWake::BackendActivity,
                elapsed
            ),
            Duration::from_millis(11)
        );
        assert_eq!(
            terminal_output_coalescing_delay(
                TerminalSessionKind::Serial,
                TerminalSchedulerWake::BackendActivity,
                Duration::from_millis(20)
            ),
            Duration::ZERO
        );
        for wake in [
            TerminalSchedulerWake::PaneActivity,
            TerminalSchedulerWake::PaneClosed,
            TerminalSchedulerWake::BackendClosed,
            TerminalSchedulerWake::Maintenance,
        ] {
            assert_eq!(
                terminal_output_coalescing_delay(TerminalSessionKind::Serial, wake, elapsed),
                Duration::ZERO
            );
        }
        assert_eq!(
            terminal_output_coalescing_delay(
                TerminalSessionKind::SshPty,
                TerminalSchedulerWake::BackendActivity,
                elapsed
            ),
            Duration::ZERO
        );
    }

    #[test]
    fn idle_terminal_has_no_maintenance_deadline() {
        assert_eq!(
            terminal_maintenance_interval(
                false,
                false,
                Duration::from_millis(8),
                false,
                None,
                None,
                None,
                None,
                None,
            ),
            None
        );
    }

    pub(super) struct TerminalTestRoot;

    struct TerminalBroadcastRecorder {
        delivered: Vec<(TerminalBroadcastInputKind, Vec<u8>)>,
    }

    impl Render for TerminalTestRoot {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    #[test]
    fn missing_serial_port_is_reported_before_pane_construction() {
        const MISSING_SERIAL_PORT_PATH: &str = "oxideterm-test-missing-serial-port";
        let config = SerialSessionConfig {
            pre_connect_command: None,
            port_path: MISSING_SERIAL_PORT_PATH.to_string(),
            baud_rate: 115_200,
            data_bits: 8,
            stop_bits: 1,
            parity: oxideterm_terminal::SerialParity::None,
            flow_control: oxideterm_terminal::SerialFlowControl::None,
            runtime_options: SerialRuntimeOptions::default(),
        };

        let result = TerminalPane::open_serial_session_with_preferences(
            config,
            &TerminalUiPreferences::default(),
        );
        let error = match result {
            Ok(_) => panic!("missing serial port must not open"),
            Err(error) => error,
        };
        let serial_error = error
            .downcast_ref::<oxideterm_terminal::SerialError>()
            .expect("serial backend error");
        assert_eq!(
            serial_error.code,
            oxideterm_terminal::SerialErrorCode::PortNotFound
        );
        assert_eq!(
            serial_error.port_path.as_deref(),
            Some(MISSING_SERIAL_PORT_PATH)
        );
    }

    #[test]
    fn trigger_input_appends_only_the_explicit_enter() {
        assert!(terminal_trigger_input("", false).is_none());
        assert_eq!(
            terminal_trigger_input("value", false)
                .as_ref()
                .map(|input| input.as_str()),
            Some("value")
        );
        assert_eq!(
            terminal_trigger_input("value\nnext", true)
                .as_ref()
                .map(|input| input.as_str()),
            Some("value\nnext\r")
        );
        assert_eq!(
            terminal_trigger_input("", true)
                .as_ref()
                .map(|input| input.as_str()),
            Some("\r")
        );
    }

    #[test]
    fn command_mark_ui_is_hidden_while_a_tui_owns_the_terminal_surface() {
        assert!(command_mark_ui_available(true, TermMode::empty()));
        assert!(!command_mark_ui_available(false, TermMode::empty()));
        assert!(!command_mark_ui_available(true, TermMode::ALT_SCREEN));
        assert!(!command_mark_ui_available(
            true,
            TermMode::MOUSE_REPORT_CLICK
        ));
    }

    #[test]
    fn privilege_prompt_input_tracking_ignores_full_screen_application_keys() {
        assert!(privilege_prompt_input_tracking_available(TermMode::empty()));
        assert!(!privilege_prompt_input_tracking_available(
            TermMode::ALT_SCREEN
        ));
    }

    #[test]
    fn local_cwd_integration_waits_for_first_report_before_becoming_active() {
        assert_eq!(
            initial_cwd_shell_integration_status(
                true,
                TerminalSessionKind::LocalPty,
                TerminalCwdIntegrationLaunchState::Prepared,
            ),
            TerminalCwdShellIntegrationStatus::Installing
        );
        assert_eq!(
            initial_cwd_shell_integration_status(
                true,
                TerminalSessionKind::LocalPty,
                TerminalCwdIntegrationLaunchState::Unavailable,
            ),
            TerminalCwdShellIntegrationStatus::Failed
        );
        assert_eq!(
            initial_cwd_shell_integration_status(
                false,
                TerminalSessionKind::LocalPty,
                TerminalCwdIntegrationLaunchState::Prepared,
            ),
            TerminalCwdShellIntegrationStatus::Disabled
        );
    }

    #[test]
    fn user_input_restores_only_non_live_viewports() {
        for (display_offset, smooth_offset, animation_active, expected) in [
            (3, px(0.0), false, true),
            (0, px(2.0), true, true),
            (0, px(0.0), false, false),
        ] {
            assert_eq!(
                viewport_needs_live_output_restore(display_offset, smooth_offset, animation_active),
                expected
            );
        }
    }

    #[gpui::test]
    fn measured_viewport_wins_over_resize_requests_during_window_changes(cx: &mut TestAppContext) {
        use gpui::{Entity, ParentElement, Styled};

        struct ResizeSurface {
            pane: Entity<TerminalPane>,
            panel_height: f32,
        }
        impl Render for ResizeSurface {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(div().flex_1().min_h_0().child(self.pane.clone()))
                    .child(
                        oxideterm_gpui_ui::motion::auto_height(
                            &oxideterm_theme::default_tokens(),
                            "resize-test-panel",
                            Some(div().h(px(self.panel_height)).into_any_element()),
                        )
                        .target_height(self.panel_height),
                    )
            }
        }
        let (surface, cx) = cx.add_window_view(|window, cx| ResizeSurface {
            pane: cx.new(|cx| {
                TerminalPane::new_recording_playback(80, 24, Default::default(), window, cx)
                    .unwrap()
            }),
            panel_height: 0.0,
        });
        let pane = surface.read_with(cx, |surface, _| surface.pane.clone());
        for (width, height, panel_height) in [
            (1600.0, 1000.0, 0.0),
            (1600.0, 1000.0, 280.0),
            (640.0, 300.0, 80.0),
            (1600.0, 1000.0, 0.0),
        ] {
            surface.update(cx, |surface, cx| {
                surface.panel_height = panel_height;
                cx.notify();
            });
            cx.simulate_resize(gpui::size(px(width), px(height)));
            // Exercise the same animated height container used by the command sender.
            for frame in 0..6 {
                cx.update(|window, cx| {
                    window.draw(cx).clear(cx);
                    if frame < 3 {
                        pane.update(cx, |pane, cx| {
                            pane.resize_grid(1000, 1000, cx).unwrap();
                        });
                    }
                    window.simulate_next_frame(cx);
                });
                cx.run_until_parked();
                cx.executor().advance_clock(PTY_RESIZE_DEBOUNCE);
                cx.run_until_parked();
            }
            pane.update(cx, |pane, cx| {
                let bounds = pane
                    .bounds
                    .expect("paint must measure the terminal viewport");
                assert!(f32::from(bounds.size.height) <= height - panel_height);
                assert!(f32::from(bounds.size.height) > height - panel_height - 4.0);
                let available = f32::from(bounds.size.height) - TERMINAL_CONTENT_PADDING * 2.0;
                let row_height = pane.metrics.line_height_f32();
                assert!(pane.snapshot.rows as f32 * row_height <= available);
                assert!((pane.snapshot.rows + 1) as f32 * row_height > available);
                let expected = (pane.snapshot.cols, pane.snapshot.rows);
                assert_eq!(pane.pending_pty_resize, None);
                assert_eq!(pane.resize_grid(1000, 1000, cx).unwrap(), expected);
                assert_eq!(pane.pending_pty_resize, None);
            });
        }
    }

    #[gpui::test]
    fn viewport_shrink_and_external_resize_keep_the_prompt_visible(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(80, 24, Default::default(), window, cx)
                    .unwrap()
            })
        });
        let bounds = pane.update(cx, |pane, cx| {
            pane.feed_recording_output(
                format!("{}prompt> ", "output\r\n".repeat(40)).as_bytes(),
                cx,
            );
            let bounds = gpui::Bounds::new(
                gpui::point(px(0.0), px(0.0)),
                gpui::size(
                    px(640.0),
                    pane.metrics.line_height * 8.0 + px(TERMINAL_CONTENT_PADDING * 2.0),
                ),
            );
            pane.apply_viewport_bounds(bounds, 1.0, cx);
            bounds
        });
        cx.run_until_parked();
        cx.executor().advance_clock(PTY_RESIZE_DEBOUNCE);
        cx.run_until_parked();
        pane.update(cx, |pane, cx| {
            assert_eq!(pane.snapshot.rows, 8);
            let (cols, rows) = pane.resize_grid(120, 100, cx).unwrap();
            assert_eq!(rows, 8);
            assert_eq!((pane.snapshot.cols, pane.snapshot.rows), (cols, rows));
            let snapshot = pane.terminal.lock().snapshot();
            assert_eq!(snapshot.display_offset, 0);
            assert_eq!(snapshot.cursor_row, 7);
            assert_eq!(snapshot.cursor_col, 8);
            assert!(
                pane.terminal
                    .lock()
                    .buffer_text()
                    .trim_end()
                    .ends_with("prompt>")
            );
            assert!(
                (snapshot.cursor_row + 1) as f32 * pane.metrics.line_height_f32()
                    <= f32::from(bounds.size.height) - TERMINAL_CONTENT_PADDING * 2.0
            );
        });
    }

    #[gpui::test]
    fn viewport_returning_to_committed_size_cancels_pending_resize(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    DEFAULT_COLS,
                    DEFAULT_ROWS,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .expect("test terminal pane")
            })
        });
        let bounds = gpui::Bounds::new(
            gpui::point(px(0.0), px(0.0)),
            gpui::size(px(640.0), px(320.0)),
        );
        pane.update(cx, |pane, cx| pane.apply_viewport_bounds(bounds, 1.0, cx));
        cx.run_until_parked();
        cx.executor().advance_clock(PTY_RESIZE_DEBOUNCE);
        cx.run_until_parked();
        let original_grid = pane.read_with(cx, |pane, _| (pane.snapshot.cols, pane.snapshot.rows));

        pane.update(cx, |pane, cx| {
            let mut expanded = bounds;
            expanded.size.height += px(80.0);
            pane.apply_viewport_bounds(expanded, 1.0, cx);
        });
        cx.run_until_parked();
        cx.executor().advance_clock(PTY_RESIZE_DEBOUNCE / 2);
        pane.update(cx, |pane, cx| pane.apply_viewport_bounds(bounds, 1.0, cx));
        cx.run_until_parked();
        cx.executor().advance_clock(PTY_RESIZE_DEBOUNCE);
        cx.run_until_parked();

        pane.read_with(cx, |pane, _| {
            assert_eq!((pane.snapshot.cols, pane.snapshot.rows), original_grid);
            let backend = pane.terminal.lock().snapshot();
            assert_eq!((backend.cols, backend.rows), original_grid);
            assert!(
                pane.snapshot.rows as f32 * pane.metrics.line_height_f32()
                    <= f32::from(bounds.size.height) - TERMINAL_CONTENT_PADDING * 2.0
            );
        });
    }

    #[gpui::test]
    fn terminal_padding_updates_layout_grid_and_input_coordinates(cx: &mut TestAppContext) {
        let (pane, cx) = cx.add_window_view(|window, cx| {
            TerminalPane::new_recording_playback(
                DEFAULT_COLS,
                DEFAULT_ROWS,
                TerminalUiPreferences {
                    command_folding_enabled: true,
                    ..Default::default()
                },
                window,
                cx,
            )
            .expect("test terminal pane")
        });
        cx.simulate_resize(gpui::size(px(640.0), px(320.0)));

        for (horizontal, vertical) in [(1.0, 1.0), (24.0, 12.0), (0.0, 0.0)] {
            pane.update(cx, |pane, cx| {
                let mut preferences = pane.preferences.clone();
                preferences.padding_horizontal = horizontal;
                preferences.padding_vertical = vertical;
                pane.set_preferences(preferences, cx);
            });
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
            });
            cx.update(|window, cx| {
                window.simulate_next_frame(cx);
            });
            cx.run_until_parked();

            pane.update(cx, |pane, cx| {
                let bounds = pane.bounds.expect("rendered terminal viewport");
                assert_eq!(bounds.origin, gpui::point(px(horizontal), px(vertical)));
                assert_eq!(
                    bounds.size,
                    gpui::size(px(640.0 - horizontal * 2.0), px(320.0 - vertical * 2.0))
                );
                pane.flush_pending_pty_resize(pane.pty_resize_generation, cx);
                let cell_width = pane.metrics.cell_width_f32();
                let line_height = pane.metrics.line_height_f32();
                // Font advances may round just below an integer cell count.
                // The resized grid must fit, with less than one cell left over.
                let available_width = 640.0 - horizontal * 2.0 - cell_width;
                let available_height = 320.0 - vertical * 2.0;
                let remaining_width = available_width - pane.snapshot.cols as f32 * cell_width;
                let remaining_height = available_height - pane.snapshot.rows as f32 * line_height;
                assert!(remaining_width >= -0.001 && remaining_width < cell_width - 0.001);
                assert!(remaining_height >= -0.001 && remaining_height < line_height - 0.001);

                let position =
                    bounds.origin + gpui::point(px(cell_width * 4.5), px(line_height * 2.5));
                assert_eq!(
                    pane.terminal_point_for_position(position),
                    TerminalPoint { row: 2, col: 3 }
                );
                // Outer padding clamps to column zero; at zero padding the edge is
                // the command gutter, which must not begin a text selection.
                let padding_position = gpui::point(px(0.0), position.y);
                pane.handle_mouse_down(
                    &gpui::MouseDownEvent {
                        position: padding_position,
                        button: gpui::MouseButton::Left,
                        modifiers: gpui::Modifiers {
                            shift: true,
                            ..Default::default()
                        },
                        click_count: 1,
                        first_mouse: false,
                    },
                    cx,
                );
                if horizontal == 0.0 {
                    assert!(pane.selection.is_none());
                } else {
                    assert_eq!(
                        pane.selection.expect("padding starts selection").anchor.col,
                        0
                    );
                }
                let anchor = pane.cursor_anchor().expect("cursor anchor");
                assert_eq!(
                    anchor.x,
                    horizontal + (pane.snapshot.cursor_col + 1) as f32 * cell_width
                );
                assert_eq!(
                    anchor.y,
                    vertical + pane.snapshot.cursor_row as f32 * line_height
                );
                assert_eq!(
                    (anchor.container_width, anchor.container_height),
                    (640.0, 320.0)
                );
            });
        }
    }

    #[gpui::test]
    fn win32_input_releases_only_delivered_keys_after_modifiers_change(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    DEFAULT_COLS,
                    DEFAULT_ROWS,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .unwrap()
            })
        });
        pane.update(cx, |pane, cx| {
            pane.test_accepts_input = true;
            pane.terminal.lock().feed_recording_output(b"\x1b[?9001h");
            pane.recorder = Some(TerminalRecorder::start(
                DEFAULT_COLS,
                DEFAULT_ROWS,
                TerminalRecordingOptions {
                    capture_input: true,
                    title: None,
                    theme: None,
                },
            ));
            for (pressed, released) in [("ctrl-j", "j"), ("alt-j", "j"), ("ctrl-space", "space")] {
                assert!(pane.handle_key(
                    &gpui::KeyDownEvent {
                        keystroke: gpui::Keystroke::parse(pressed).unwrap(),
                        is_held: false,
                        prefer_character_input: false,
                    },
                    cx
                ));
                pane.handle_key_up(
                    &gpui::KeyUpEvent {
                        keystroke: gpui::Keystroke::parse(released).unwrap(),
                    },
                    cx,
                );
            }
            // Platform text commits and plugin replacements own their own input delivery.
            assert!(!pane.handle_key(
                &gpui::KeyDownEvent {
                    keystroke: gpui::Keystroke::parse("j").unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                },
                cx
            ));
            pane.handle_key_up(
                &gpui::KeyUpEvent {
                    keystroke: gpui::Keystroke::parse("j").unwrap(),
                },
                cx,
            );
            for replacement in [None, Some(b"replacement".to_vec())] {
                pane.set_plugin_input_interceptor(Some(Arc::new(move |_, _| match &replacement {
                    Some(bytes) => TerminalInputInterceptorResult::Continue(bytes.clone()),
                    None => TerminalInputInterceptorResult::Suppress,
                })));
                pane.handle_key(
                    &gpui::KeyDownEvent {
                        keystroke: gpui::Keystroke::parse("ctrl-j").unwrap(),
                        is_held: false,
                        prefer_character_input: false,
                    },
                    cx,
                );
                pane.handle_key_up(
                    &gpui::KeyUpEvent {
                        keystroke: gpui::Keystroke::parse("ctrl-j").unwrap(),
                    },
                    cx,
                );
            }
            let recording = pane.recorder.take().unwrap().stop();
            let input = recording
                .lines()
                .skip(1)
                .map(|line| {
                    serde_json::from_str::<serde_json::Value>(line).unwrap()[2]
                        .as_str()
                        .unwrap()
                        .to_owned()
                })
                .collect::<Vec<_>>();
            assert_eq!(
                input,
                [
                    "\x1b[74;0;10;1;8;1_",
                    "\x1b[74;0;106;0;0;1_",
                    "\x1b[74;0;106;1;2;1_",
                    "\x1b[74;0;106;0;0;1_",
                    "\x1b[32;0;0;1;8;1_",
                    "\x1b[32;0;32;0;0;1_",
                    "replacement",
                ]
            );
        });
    }

    #[gpui::test]
    fn direct_user_input_broadcasts_once_for_each_input_path(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    DEFAULT_COLS,
                    DEFAULT_ROWS,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .expect("test terminal pane")
            })
        });
        let recorder = cx.new(|_| TerminalBroadcastRecorder {
            delivered: Vec::new(),
        });
        let recorder_for_broadcaster = recorder.downgrade();
        pane.update(cx, |pane, _cx| {
            pane.test_accepts_input = true;
            pane.set_input_broadcaster(Some(Rc::new(move |kind, bytes, cx| {
                let _ = recorder_for_broadcaster.update(cx, |recorder, _cx| {
                    recorder.delivered.push((kind, bytes.to_vec()));
                });
            })));
        });

        pane.update(cx, |pane, cx| {
            // Preparation must block all user input before the asynchronous PTY lease arrives.
            pane.set_shell_ide_preparing(true, cx);
            pane.commit_text("blocked", cx);
            pane.send_user_protocol_bytes(b"\x1b[C", cx);
            pane.paste_text("blocked paste", cx);
            pane.set_shell_ide_preparing(false, cx);
            pane.commit_text("x", cx);
            pane.send_user_protocol_bytes(b"\x1b[D", cx);
            pane.paste_text("y", cx);
            pane.terminal.lock().feed_recording_output(b"\x1b[?9001h");
            assert!(pane.handle_key(
                &gpui::KeyDownEvent {
                    keystroke: gpui::Keystroke::parse("ctrl-j").unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                },
                cx
            ));
            pane.handle_key_up(
                &gpui::KeyUpEvent {
                    keystroke: gpui::Keystroke::parse("ctrl-j").unwrap(),
                },
                cx,
            );
        });
        let delivered = recorder.read_with(cx, |recorder, _cx| recorder.delivered.clone());
        assert_eq!(
            delivered.as_slice(),
            [
                (TerminalBroadcastInputKind::Text, b"x".to_vec()),
                (TerminalBroadcastInputKind::Protocol, b"\x1b[D".to_vec()),
                (TerminalBroadcastInputKind::Paste, b"y".to_vec()),
                (TerminalBroadcastInputKind::Protocol, b"\n".to_vec()),
            ]
        );

        pane.update(cx, |pane, cx| {
            assert!(pane.send_broadcast_input(TerminalBroadcastInputKind::Text, b"z", cx));
        });
        assert_eq!(
            recorder.read_with(cx, |recorder, _cx| recorder.delivered.len()),
            4
        );
    }

    #[gpui::test]
    fn theme_change_repaints_existing_rows_with_the_new_palette(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    DEFAULT_COLS,
                    DEFAULT_ROWS,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .unwrap()
            })
        });
        for appearance_only in [false, true] {
            let light = TerminalUiTheme::from_tokens(oxideterm_theme::ThemeTokens::from_builtin(
                oxideterm_theme::theme_by_id("solarized-light"),
            ));
            pane.update(cx, |pane, cx| {
                pane.set_appearance(
                    TerminalUiTheme::default(),
                    None,
                    false,
                    !appearance_only,
                    cx,
                );
                let settled = {
                    let mut terminal = pane.terminal.lock();
                    // The cursor row is always damaged, so leave it below the colored row.
                    terminal.feed_recording_output(b"\x1b[41mAB\x1b[0m\r\n");
                    let first = terminal.snapshot_incremental(&terminal.snapshot());
                    terminal.snapshot_incremental(&first)
                };
                pane.snapshot = settled;
                pane.snapshot_dirty = false;

                let mut preferences = pane.preferences.clone();
                preferences.theme = light.clone();
                if appearance_only {
                    pane.set_appearance(light.clone(), None, false, appearance_only, cx);
                    assert_eq!(pane.preferences.workbench_canvas_tint, appearance_only);
                } else {
                    pane.set_preferences(preferences, cx);
                }

                assert!(pane.snapshot_dirty);
                let (next, _, _) = pane
                    .terminal
                    .lock()
                    .try_render_snapshot(&pane.snapshot, false)
                    .unwrap();
                let row = &next.lines[0].cells;
                assert_eq!(
                    (row[0].bg, row[2].bg),
                    (
                        terminal_color_from_hex(light.tokens.terminal.red),
                        terminal_color_from_hex(light.background),
                    )
                );
            });
        }
    }

    #[gpui::test]
    fn redraw_only_reports_do_not_emit_unread_output_activity(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    DEFAULT_COLS,
                    DEFAULT_ROWS,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .unwrap()
            })
        });
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let received = events.clone();
        let _subscription = cx.update(|_, cx| {
            cx.subscribe(&pane, move |_, event, _| {
                received.borrow_mut().push(event.clone());
            })
        });
        pane.update(cx, |pane, cx| {
            pane.apply_terminal_drain_activity(
                &TerminalDrainReport {
                    changed: true,
                    ..Default::default()
                },
                Instant::now(),
                cx,
            );
            assert!(pane.snapshot_dirty);
        });
        cx.run_until_parked();
        assert!(!events.borrow().contains(&TerminalPaneEvent::OutputActivity));
        pane.update(cx, |pane, cx| {
            pane.apply_terminal_drain_activity(
                &TerminalDrainReport {
                    changed: true,
                    drained_bytes: 12,
                    output_presented: true,
                    ..Default::default()
                },
                Instant::now(),
                cx,
            );
        });
        cx.run_until_parked();
        assert!(!events.borrow().contains(&TerminalPaneEvent::OutputActivity));
        pane.update(cx, |pane, cx| {
            pane.apply_terminal_drain_activity(
                &TerminalDrainReport {
                    changed: true,
                    drained_bytes: 12,
                    ..Default::default()
                },
                Instant::now(),
                cx,
            );
        });
        cx.run_until_parked();
        assert_eq!(
            events
                .borrow()
                .iter()
                .filter(|event| **event == TerminalPaneEvent::OutputActivity)
                .count(),
            1
        );
    }

    #[gpui::test]
    fn hidden_command_marks_still_report_ai_command_completion(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    DEFAULT_COLS,
                    DEFAULT_ROWS,
                    TerminalUiPreferences {
                        command_marks_enabled: false,
                        ..Default::default()
                    },
                    window,
                    cx,
                )
                .unwrap()
            })
        });
        pane.update(cx, |pane, cx| {
            pane.test_accepts_input = true;
            pane.terminal
                .lock()
                .feed_recording_output(b"\x1b]133;A\x07dev@box:~$ \x1b]133;B\x07");
            pane.tick(cx);
            let id = pane
                .send_ai_command_line("printf done", cx)
                .unwrap()
                .expect("AI completion tracking must not depend on visual marks");
            assert_eq!(
                pane.ai_command_status(&id),
                Some(crate::TerminalCommandFactStatus::Open)
            );
            assert_eq!(pane.command_mark_gutter_width(), 0.0);
            pane.terminal
                .lock()
                .feed_recording_output(b"printf done\r\n\x1b]133;C\x07done");
            pane.tick(cx);
            // Reapplying hidden-mark preferences must keep the shell/frontend ID association.
            pane.set_preferences(pane.preferences.clone(), cx);
            pane.terminal
                .lock()
                .feed_recording_output(b"\x1b]133;D;0\x07");
            pane.tick(cx);
            assert_eq!(
                pane.ai_command_status(&id),
                Some(crate::TerminalCommandFactStatus::Closed)
            );
            let records = pane.ai_command_records();
            let record = records
                .iter()
                .find(|record| record.command_id == id)
                .unwrap();
            assert_eq!(
                (&*record.command, record.exit_code),
                ("printf done", Some(0))
            );
            assert_eq!(pane.command_mark_gutter_width(), 0.0);

            // Without B, the shell gives us output boundaries but no command text.
            pane.terminal
                .lock()
                .feed_recording_output(b"\r\n\x1b]133;A\x07dev@box[15:45:34] ~ > ");
            pane.tick(cx);
            let second = pane.send_ai_command_line("false", cx).unwrap().unwrap();
            pane.terminal
                .lock()
                .feed_recording_output(b"\rdev@box[15:45:35] ~ > false\r\n\x1b]133;C\x07");
            pane.tick(cx);
            assert_eq!(pane.ai_pending_command_id(), Some(second.as_str()));
            pane.terminal
                .lock()
                .feed_recording_output(b"\x1b]133;D;1\x07");
            pane.tick(cx);
            let records = pane.ai_command_records();
            assert_eq!(records.len(), 2);
            assert_eq!(records[1].command_id, second);
            assert_eq!(records[1].command, "false");
            assert_eq!(records[1].source, TerminalCommandMarkDetectionSource::Ai);
            assert_eq!(records[1].exit_code, Some(1));
            assert!(!pane.ai_command_input_pending());

            // A different echo at the same coordinates must not supply the AI exit code.
            pane.terminal
                .lock()
                .feed_recording_output(b"\x1b]133;A\x07dev@box[15:45:36] ~ > ");
            pane.tick(cx);
            let third = pane.send_ai_command_line("false", cx).unwrap().unwrap();
            pane.terminal
                .lock()
                .feed_recording_output(b"echo false\r\n\x1b]133;C\x07\x1b]133;D;0\x07");
            pane.tick(cx);
            let records = pane.ai_command_records();
            assert_eq!(records[2].command_id, third);
            assert_eq!(records[2].exit_code, None);

            pane.input_locked = true;
            assert!(pane.send_ai_command_line("echo ping", cx).is_err());
            assert_eq!(
                pane.ai_command_records().last().unwrap().status,
                crate::TerminalCommandFactStatus::Stale
            );
            assert!(!pane.ai_command_input_pending());
        });
    }

    #[gpui::test]
    fn privilege_answers_stay_local_but_interrupts_still_take_over(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    DEFAULT_COLS,
                    DEFAULT_ROWS,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .unwrap()
            })
        });
        let recorder = cx.new(|_| TerminalBroadcastRecorder {
            delivered: Vec::new(),
        });
        let sink = recorder.downgrade();
        pane.update(cx, |pane, cx| {
            pane.test_accepts_input = true;
            pane.set_input_broadcaster(Some(Rc::new(move |kind, bytes, cx| {
                sink.update(cx, |sink, _| sink.delivered.push((kind, bytes.to_vec())))
                    .unwrap();
            })));
            let prompt =
                oxideterm_terminal::detect_terminal_privilege_prompt("[sudo] password for deploy:")
                    .unwrap();
            pane.privilege_prompt_tracker.observe_terminal_prompt_event(
                oxideterm_terminal::TerminalPrivilegePromptEvent::Visible {
                    prompt: prompt.clone(),
                    retry: false,
                },
                Instant::now(),
            );
            assert!(pane.ai_waiting_for_secret());
            pane.commit_text("secret", cx);
            pane.paste_text("-suffix", cx);
            assert!(pane.ai_waiting_for_secret());
            pane.send_user_protocol_bytes(b"\r", cx);
            assert!(!pane.ai_waiting_for_secret());
            pane.privilege_prompt_tracker.observe_terminal_prompt_event(
                oxideterm_terminal::TerminalPrivilegePromptEvent::Visible {
                    prompt,
                    retry: true,
                },
                Instant::now(),
            );
            pane.send_user_protocol_bytes(b"\x03", cx);
            assert!(!pane.ai_waiting_for_secret());
        });
        assert_eq!(
            recorder.read_with(cx, |sink, _| sink.delivered.clone()),
            vec![(TerminalBroadcastInputKind::Protocol, vec![3])]
        );
    }

    #[gpui::test]
    fn broadcast_submit_marks_only_the_completed_target_command(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    DEFAULT_COLS,
                    DEFAULT_ROWS,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .unwrap()
            })
        });
        pane.update(cx, |pane, cx| {
            pane.test_accepts_input = true;
            pane.settings.command_marks_enabled = true;
            pane.settings.command_marks_user_input_observed = true;
            pane.autosuggest_prompt_active = true;
            assert!(pane.send_broadcast_input(TerminalBroadcastInputKind::Text, b"l", cx));
            assert!(pane.send_broadcast_input(TerminalBroadcastInputKind::Text, b"s", cx));
            assert_eq!(pane.input_tracker.state().value, "ls");
            assert!(pane.command_marks.is_empty());
            assert!(pane.send_broadcast_input_with_parent(
                TerminalBroadcastInputKind::Protocol,
                b"\r",
                Some("broadcast-batch-1"),
                cx
            ));
            assert_eq!(pane.command_marks.len(), 1);
            assert_eq!(pane.command_marks[0].command.as_deref(), Some("ls"));
            assert_eq!(
                pane.command_marks[0].detection_source,
                TerminalCommandMarkDetectionSource::Broadcast
            );
        });
    }

    #[gpui::test]
    fn command_submission_keeps_verbatim_history_and_excludes_password_answers(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    DEFAULT_COLS,
                    DEFAULT_ROWS,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .unwrap()
            })
        });
        pane.update(cx, |pane, cx| {
            pane.test_accepts_input = true;
            pane.autosuggest_prompt_active = true;
            assert!(pane.send_command_line("printf 'a  b'", cx));
            pane.autosuggest_prompt_active = true;
            pane.privilege_prompt_tracker.observe_terminal_prompt_event(
                oxideterm_terminal::TerminalPrivilegePromptEvent::Visible {
                    prompt: oxideterm_terminal::detect_terminal_privilege_prompt(
                        "[sudo] password for deploy:",
                    )
                    .unwrap(),
                    retry: false,
                },
                Instant::now(),
            );
            assert!(pane.send_command_line("test-private-answer", cx));
            assert_eq!(
                pane.history_command_records()
                    .iter()
                    .map(|record| record.command.as_str())
                    .collect::<Vec<_>>(),
                ["printf 'a  b'"]
            );
            pane.test_accepts_input = false;
            pane.autosuggest_prompt_active = true;
            assert!(!pane.send_command_line("unsent command", cx));
            assert_eq!(
                pane.history_command_records()
                    .iter()
                    .map(|record| record.command.as_str())
                    .collect::<Vec<_>>(),
                ["printf 'a  b'"]
            );
        });
    }

    #[gpui::test]
    fn console_text_history_does_not_require_shell_integration(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalTestRoot);
        for session_kind in [
            TerminalSessionKind::Serial,
            TerminalSessionKind::Telnet,
            TerminalSessionKind::Mosh,
        ] {
            let pane = cx.update(|window, cx| {
                cx.new(|cx| {
                    let pane = TerminalPane::new_recording_playback(
                        DEFAULT_COLS,
                        DEFAULT_ROWS,
                        TerminalUiPreferences::default(),
                        window,
                        cx,
                    )
                    .unwrap();
                    if session_kind != TerminalSessionKind::Serial {
                        return pane;
                    }
                    pane.with_serial_session_config(SerialSessionConfig {
                        pre_connect_command: None,
                        port_path: "test-serial-console".into(),
                        baud_rate: 115_200,
                        data_bits: 8,
                        stop_bits: 1,
                        parity: oxideterm_terminal::SerialParity::None,
                        flow_control: oxideterm_terminal::SerialFlowControl::None,
                        runtime_options: SerialRuntimeOptions::default(),
                    })
                })
            });
            pane.update(cx, |pane, cx| {
                pane.test_accepts_input = true;
                pane.session_kind = session_kind;
                pane.terminal.lock().feed_recording_output(b"device> ");
                pane.tick(cx);
                assert!(pane.send_command_line("show interfaces", cx));
                assert!(pane.send_command_line("show version", cx));
                pane.send_user_protocol_bytes(b"show inter", cx);
                assert_eq!(
                    pane.terminal_autosuggest_candidates()
                        .into_iter()
                        .map(|candidate| candidate.command)
                        .collect::<Vec<_>>(),
                    ["show interfaces"],
                    "{session_kind:?}"
                );
                assert!(pane.fill_terminal_autosuggest_command("show interfaces", false, cx));
                assert_eq!(pane.input_tracker.state().value, "show interfaces");
                pane.send_user_protocol_bytes(b"\r", cx);

                for (display_mode, send_mode) in [
                    (SerialDisplayMode::Hex, SerialSendMode::Text),
                    (SerialDisplayMode::Mixed, SerialSendMode::Text),
                    (SerialDisplayMode::Text, SerialSendMode::Hex),
                ]
                .into_iter()
                .filter(|_| session_kind == TerminalSessionKind::Serial)
                {
                    let options = &mut pane.serial_session_config.as_mut().unwrap().runtime_options;
                    options.display_mode = display_mode;
                    options.send_mode = send_mode;
                    pane.send_user_protocol_bytes(b"show", cx);
                    assert!(pane.terminal_autosuggest_candidates().is_empty());
                    pane.send_user_protocol_bytes(b" opaque data\r", cx);
                }
                if let Some(config) = pane.serial_session_config.as_mut() {
                    config.runtime_options = SerialRuntimeOptions::default();
                }
                pane.send_user_protocol_bytes(b"show", cx);
                pane.privilege_prompt_tracker.observe_terminal_prompt_event(
                    oxideterm_terminal::TerminalPrivilegePromptEvent::Visible {
                        prompt: oxideterm_terminal::detect_terminal_privilege_prompt("Password:")
                            .unwrap(),
                        retry: false,
                    },
                    Instant::now(),
                );
                assert!(pane.terminal_autosuggest_candidates().is_empty());
                pane.send_user_protocol_bytes(b"test-private-answer", cx);
                pane.send_user_protocol_bytes(b"\r", cx);
                assert!(pane.send_command_line("show routes", cx));
                pane.send_user_protocol_bytes(b"show rout", cx);
                assert_eq!(
                    pane.terminal_autosuggest_candidates()
                        .into_iter()
                        .map(|candidate| candidate.command)
                        .collect::<Vec<_>>(),
                    ["show routes"]
                );
                pane.terminal.lock().feed_recording_output(b"\x1b[?1049h");
                pane.send_user_protocol_bytes(b"show tui input\r", cx);
                assert!(pane.terminal_autosuggest_candidates().is_empty());
                pane.terminal
                    .lock()
                    .feed_recording_output(b"\x1b[?1049l\x1b]133;C\x07");
                pane.tick(cx);
                pane.send_user_protocol_bytes(b"show running-command input\r", cx);
                assert_eq!(
                    pane.history_command_records()
                        .into_iter()
                        .map(|record| record.command)
                        .collect::<Vec<_>>(),
                    [
                        "show interfaces",
                        "show version",
                        "show interfaces",
                        "show routes"
                    ],
                    "{session_kind:?}"
                );
            });
        }
    }

    #[gpui::test]
    fn history_suggestions_follow_prompt_capability_without_requiring_direct_focus(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            let mut preferences = TerminalUiPreferences::default();
            preferences.command_history =
                SharedTerminalCommandHistory::from_commands(vec!["docker ps".to_string()]);
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    DEFAULT_COLS,
                    DEFAULT_ROWS,
                    preferences,
                    window,
                    cx,
                )
                .expect("test terminal pane")
            })
        });

        pane.update(cx, |pane, cx| {
            pane.test_accepts_input = true;
            pane.focused = false;
            pane.snapshot.lines[pane.snapshot.cursor_row].active_input = true;
            pane.observe_autosuggest_input_bytes(b"dock", cx);

            assert!(pane.terminal_autosuggest_candidates().is_empty());
            pane.autosuggest_prompt_active = true;
            pane.observe_autosuggest_input_bytes(b"dock", cx);
            assert_eq!(
                pane.terminal_autosuggest_candidates()
                    .into_iter()
                    .map(|candidate| candidate.command)
                    .collect::<Vec<_>>(),
                ["docker ps"]
            );

            let mut preferences = pane.preferences.clone();
            preferences.autosuggest_enabled = false;
            pane.set_preferences(preferences.clone(), cx);
            assert!(
                pane.terminal_autosuggest_candidates().is_empty(),
                "disabled suggestions remained visible"
            );
            preferences.autosuggest_enabled = true;
            pane.set_preferences(preferences, cx);
            assert_eq!(
                pane.terminal_autosuggest_candidates()
                    .into_iter()
                    .map(|candidate| candidate.command)
                    .collect::<Vec<_>>(),
                ["docker ps"],
                "toggling suggestions must preserve the draft and history"
            );

            pane.observe_autosuggest_input_bytes(b"\r", cx);
            assert!(!pane.autosuggest_prompt_active);
            assert!(pane.terminal_autosuggest_candidates().is_empty());
        });

        // Matching stays available to explicit shortcuts, but the overlay
        // must not flash or reuse the first draft's timer during fast typing.
        pane.update(cx, |pane, cx| {
            pane.autosuggest_prompt_active = true;
            pane.observe_autosuggest_input_bytes(b"d", cx);
            assert!(pane.popup_candidates(cx).is_empty());
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(80));
        pane.update(cx, |pane, cx| {
            pane.observe_autosuggest_input_bytes(b"o", cx);
            assert!(pane.popup_candidates(cx).is_empty());
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(80));
        cx.run_until_parked();
        pane.update(cx, |pane, cx| assert!(pane.popup_candidates(cx).is_empty()));
        cx.executor().advance_clock(Duration::from_millis(40));
        cx.run_until_parked();
        pane.update(cx, |pane, cx| {
            let commands = |pane: &mut TerminalPane, cx: &mut Context<TerminalPane>| {
                pane.popup_candidates(cx)
                    .into_iter()
                    .map(|item| item.command)
                    .collect::<Vec<_>>()
            };
            assert_eq!(commands(pane, cx), ["dock", "docker ps"]);
            pane.observe_autosuggest_input_bytes(b"cker", cx);
            assert_eq!(
                commands(pane, cx),
                ["docker ps"],
                "an open list should update immediately"
            );
            let history = pane.command_history();
            history.remove("docker ps");
            assert!(
                commands(pane, cx).is_empty(),
                "another pane removed the match"
            );
            history.record("docker logs");
            assert_eq!(commands(pane, cx), ["docker logs"]);
            pane.observe_autosuggest_input_bytes(b"\r", cx);
            assert!(commands(pane, cx).is_empty());
            pane.autosuggest_prompt_active = true;
            pane.observe_autosuggest_input_bytes(b"d", cx);
            assert!(commands(pane, cx).is_empty());
            pane.set_render_cache_visible(false, cx);
            pane.set_render_cache_visible(true, cx);
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(120));
        cx.run_until_parked();
        pane.update(cx, |pane, cx| assert!(pane.popup_candidates(cx).is_empty()));
    }

    #[gpui::test]
    fn sftp_directory_sync_requires_an_empty_shell_prompt(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    DEFAULT_COLS,
                    DEFAULT_ROWS,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .unwrap()
            })
        });
        pane.update(cx, |pane, cx| {
            pane.test_accepts_input = true;
            assert!(!pane.can_sync_working_directory(), "unknown prompt");
            assert_eq!(
                pane.directory_sync_status(),
                DirectorySyncStatus::PromptUnknown
            );
            pane.settings.command_marks_enabled = true;
            for (exit, confirmed) in [(None, None), (Some(1), None), (Some(0), Some("/work"))] {
                pane.set_pending_current_working_directory_from_terminal_action(
                    "/work".into(),
                    "cd /work".into(),
                    cx,
                );
                assert_eq!(pane.confirmed_working_directory(), None);
                pane.begin_command_mark(
                    "cd /work",
                    TerminalCommandMarkDetectionSource::CommandBar,
                    cx,
                )
                .unwrap();
                let mut mark = pane.command_marks.last().unwrap().clone();
                mark.is_closed = true;
                mark.closed_by = Some(TerminalCommandMarkClosedBy::ShellIntegration);
                mark.exit_code = exit;
                pane.handle_terminal_event(
                    TerminalEvent::CommandMark(TerminalCommandMarkEvent::Closed(mark)),
                    cx,
                );
                assert_eq!(
                    pane.confirmed_working_directory(),
                    confirmed,
                    "exit: {exit:?}"
                );
            }
            pane.handle_terminal_event(
                TerminalEvent::CwdChanged {
                    cwd: "/work".into(),
                    host: None,
                },
                cx,
            );
            assert!(pane.can_sync_working_directory(), "empty prompt");
            pane.settings.current_directory_awareness_enabled = false;
            assert!(
                pane.can_sync_working_directory(),
                "sync must not depend on cwd awareness"
            );
            for (enter, leave) in [
                (b"\x1b[?1049h".as_slice(), b"\x1b[?1049l".as_slice()),
                (b"\x1b[?1000h".as_slice(), b"\x1b[?1000l".as_slice()),
                (b"\x1b[?1004h".as_slice(), b"\x1b[?1004l".as_slice()),
            ] {
                pane.terminal.lock().feed_recording_output(enter);
                assert!(!pane.can_sync_working_directory(), "application input mode");
                pane.terminal.lock().feed_recording_output(leave);
            }
            pane.observe_autosuggest_input_bytes(b"cat > output", cx);
            assert!(!pane.can_sync_working_directory(), "unfinished command");
            assert_eq!(pane.directory_sync_status(), DirectorySyncStatus::Busy);
            pane.observe_autosuggest_input_bytes(b"\r", cx);
            assert!(
                !pane.can_sync_working_directory(),
                "running foreground command"
            );
            pane.handle_terminal_event(
                TerminalEvent::CwdChanged {
                    cwd: "/work".into(),
                    host: None,
                },
                cx,
            );
            pane.observe_autosuggest_input_bytes(b"\x1b[A", cx);
            assert!(
                !pane.can_sync_working_directory(),
                "shell history is untracked"
            );
            pane.observe_autosuggest_input_bytes(b"\r", cx);
            pane.handle_terminal_event(
                TerminalEvent::CwdChanged {
                    cwd: "/work".into(),
                    host: None,
                },
                cx,
            );
            pane.privilege_prompt_tracker.observe_terminal_prompt_event(
                oxideterm_terminal::TerminalPrivilegePromptEvent::Visible {
                    prompt: oxideterm_terminal::detect_terminal_privilege_prompt(
                        "[sudo] password for deploy:",
                    )
                    .unwrap(),
                    retry: false,
                },
                Instant::now(),
            );
            assert!(!pane.can_sync_working_directory(), "password prompt");
        });
    }

    #[gpui::test]
    fn tui_input_does_not_reopen_or_populate_shell_history(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalTestRoot);
        for launch_input in [b"\x1b[A\r".as_slice(), b"co\t\r", b"codex\r"] {
            let pane = cx.update(|window, cx| {
                let mut preferences = TerminalUiPreferences::default();
                preferences.command_history =
                    SharedTerminalCommandHistory::from_commands(vec!["docker ps".into()]);
                cx.new(|cx| {
                    TerminalPane::new_recording_playback(
                        DEFAULT_COLS,
                        DEFAULT_ROWS,
                        preferences,
                        window,
                        cx,
                    )
                    .unwrap()
                })
            });
            pane.update(cx, |pane, cx| {
                pane.test_accepts_input = true;
                pane.handle_terminal_event(
                    TerminalEvent::CwdChanged {
                        cwd: "/work".into(),
                        host: None,
                    },
                    cx,
                );
                pane.observe_autosuggest_input_bytes(launch_input, cx);
                assert!(
                    !pane.autosuggest_prompt_active,
                    "every submission leaves the shell prompt"
                );
                pane.observe_autosuggest_input_bytes(b"docker explain this\r", cx);
                let commands: Vec<_> = pane
                    .history_command_records()
                    .into_iter()
                    .map(|record| record.command)
                    .collect();
                if launch_input == b"codex\r" {
                    assert_eq!(commands, ["docker ps", "codex"]);
                } else {
                    assert_eq!(commands, ["docker ps"]);
                }

                // Inline TUIs can report their cwd without entering the alternate screen.
                pane.terminal.lock().feed_recording_output(b"\x1b[?1004h");
                pane.handle_terminal_event(
                    TerminalEvent::CwdChanged {
                        cwd: "/work/project".into(),
                        host: None,
                    },
                    cx,
                );
                pane.observe_autosuggest_input_bytes(b"dock", cx);
                pane.snapshot.lines[pane.snapshot.cursor_row].active_input = true;
                assert!(pane.terminal_autosuggest_candidates().is_empty());

                pane.terminal.lock().feed_recording_output(b"\x1b[?1004l");
                pane.handle_terminal_event(
                    TerminalEvent::CwdChanged {
                        cwd: "/work".into(),
                        host: None,
                    },
                    cx,
                );
                pane.observe_autosuggest_input_bytes(b"dock", cx);
                assert_eq!(
                    pane.terminal_autosuggest_candidates()
                        .into_iter()
                        .map(|candidate| candidate.command)
                        .collect::<Vec<_>>(),
                    ["docker ps"]
                );

                pane.terminal
                    .lock()
                    .feed_recording_output(b"\x1b]133;C\x07\x1b]7;file:///work\x07");
                pane.tick(cx);
                pane.observe_autosuggest_input_bytes(b"dock", cx);
                assert!(
                    !pane.autosuggest_prompt_active,
                    "cwd reports must not override command execution"
                );
                assert!(pane.terminal_autosuggest_candidates().is_empty());
                pane.terminal
                    .lock()
                    .feed_recording_output(b"\x1b]133;A\x07$ \x1b]133;B\x07");
                pane.tick(cx);
                pane.observe_autosuggest_input_bytes(b"dock", cx);
                assert_eq!(
                    pane.terminal_autosuggest_candidates()
                        .into_iter()
                        .map(|candidate| candidate.command)
                        .collect::<Vec<_>>(),
                    ["docker ps"]
                );
            });
        }
    }

    #[gpui::test]
    fn ai_command_without_end_event_recovers_input_only_after_fresh_prompt(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    80,
                    4,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .unwrap()
            })
        });
        pane.update(cx, |pane, cx| {
            pane.test_accepts_input = true;
            // The outer shell advertised integration before entering a nested host.
            pane.terminal
                .lock()
                .feed_recording_output(b"\x1b]133;A\x07outer@jump:~$ \x1b]133;B\x07");
            pane.tick(cx);
            pane.terminal
                .lock()
                .feed_recording_output(b"ssh inner\r\ninner@host:~$ ");
            pane.tick(cx);
            assert!(pane.shell_integration_status().detected);
            let id = pane
                .begin_command_mark(
                    "pip install example",
                    TerminalCommandMarkDetectionSource::Ai,
                    cx,
                )
                .unwrap();
            pane.last_terminal_activity = Instant::now() - Duration::from_secs(1);
            assert!(pane.ai_command_input_pending());
            pane.terminal.lock().feed_recording_output(
                b"pip install example\r\nInstalling /\rInstalling -\rInstalling \\",
            );
            pane.tick(cx);
            pane.last_terminal_activity = Instant::now() - Duration::from_secs(1);
            assert!(
                pane.ai_command_input_pending(),
                "quiet progress output must not free input"
            );
            // The command echo is now outside the four-row viewport. A draft
            // belongs to the prompt, not to the open mark's selectable range.
            pane.terminal
                .lock()
                .feed_recording_output(b"\r\none\r\ntwo\r\nthree\r\ninner@host:~$ draft");
            pane.tick(cx);
            let snapshot = pane.terminal.lock().snapshot();
            pane.snapshot = pane.stamp_snapshot(snapshot);
            let mark = pane.mark_by_id(&id).unwrap();
            let cursor = pane.absolute_cursor_line();
            assert!(mark.command_line < pane.snapshot.scrollback_lines);
            assert_eq!(pane.selectable_command_mark_end_line(mark), cursor - 1);
            pane.terminal
                .lock()
                .feed_recording_output(b"\r\x1b[2Kinner@host:~$");
            pane.tick(cx);
            // Recording injection bypasses the live PTY drain's activity clock.
            pane.last_terminal_activity = Instant::now();
            assert!(
                !pane.ai_command_prompt_returned(&id),
                "prompt must settle first"
            );
            pane.terminal.lock().feed_recording_output(b" ");
            pane.tick(cx);
            pane.last_terminal_activity = Instant::now() - Duration::from_secs(1);
            assert!(pane.ai_command_prompt_returned(&id));
            assert!(!pane.ai_command_input_pending());
            let record = pane
                .ai_command_records()
                .into_iter()
                .find(|record| record.command_id == id)
                .unwrap();
            assert_eq!(
                (record.status, record.exit_code),
                (crate::TerminalCommandFactStatus::Open, None)
            );
            // A later command owns a new prompt boundary; old evidence cannot release it.
            let next = pane
                .begin_command_mark("cd /tmp", TerminalCommandMarkDetectionSource::Ai, cx)
                .unwrap();
            assert!(!pane.ai_command_prompt_returned(&id));
            assert!(pane.ai_command_input_pending());
            pane.terminal
                .lock()
                .feed_recording_output(b"cd /tmp\r\ninner@host:/tmp$ ");
            pane.tick(cx);
            pane.last_terminal_activity = Instant::now() - Duration::from_secs(1);
            assert!(pane.ai_command_prompt_returned(&next));
            pane.terminal.lock().scroll_lines(1);
            assert_eq!(pane.terminal.lock().snapshot().display_offset, 1);
            assert!(
                pane.ai_command_prompt_returned(&next),
                "scrollback viewing must not hide the live prompt"
            );
            pane.terminal
                .lock()
                .feed_recording_output(b"\x1b[?1049hinner@host:/tmp$ ");
            pane.tick(cx);
            pane.last_terminal_activity = Instant::now() - Duration::from_secs(1);
            assert!(
                pane.ai_command_input_pending(),
                "alternate-screen applications own their input"
            );
        });
    }

    #[gpui::test]
    fn fish_timestamp_prompt_with_ansi_and_right_prompt_completes_ai_commands_and_recovers(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    80,
                    6,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .unwrap()
            })
        });
        pane.update(cx, |pane, cx| {
            pane.test_accepts_input = true;

            // Scenario A: ANSI-colored fish prompt with dynamic [HH:MM:SS] + git branch
            // without OSC 133 C/D must ignore timestamped log output and unlock on fresh prompt.
            pane.terminal.lock().feed_recording_output(
                b"\x1b[32m[14:05:01]\x1b[0m \x1b[34mdev@box\x1b[0m \x1b[36m~/repo\x1b[0m \x1b[33m(main)\x1b[0m> ",
            );
            pane.tick(cx);
            let first = pane.send_ai_command_line("echo ping", cx).unwrap().unwrap();
            assert_eq!(pane.ai_pending_command_id(), Some(first.as_str()));

            pane.terminal.lock().feed_recording_output(
                b"echo ping\r\n\x1b[33m[14:05:02] INFO processing > \x1b[0m",
            );
            pane.tick(cx);
            pane.last_terminal_activity = Instant::now() - Duration::from_secs(1);
            assert_eq!(
                pane.ai_pending_command_id(),
                Some(first.as_str()),
                "timestamped command output must not falsely mark completion"
            );

            pane.terminal.lock().feed_recording_output(
                b"\r\n\x1b[32m[14:05:03]\x1b[0m \x1b[34mdev@box\x1b[0m \x1b[36m~/repo\x1b[0m \x1b[33m(main)\x1b[0m> ",
            );
            pane.tick(cx);
            pane.last_terminal_activity = Instant::now() - Duration::from_secs(1);
            assert!(pane.ai_command_prompt_returned(&first));
            assert_eq!(pane.ai_pending_command_id(), None);

            // Scenario B: fish prompt with OSC 133 + right-aligned timestamp (fish_right_prompt)
            // adopts the shell mark and records exit status without polluting command text.
            pane.terminal.lock().feed_recording_output(
                b"\r\n\x1b]133;A\x07dev@box ~> \x1b]133;B\x07",
            );
            pane.tick(cx);
            let second = pane.send_ai_command_line("echo right", cx).unwrap().unwrap();
            let right_padded = format!(
                // Erasing a transient redraw below the command changes the
                // clear stamp, but preserves the entire command prefix.
                "echo right{:>width$}\r\ntemp\r\x1b[J\x1b]133;C\x07right\r\n\x1b]133;D;0\x07",
                "[14:05:04]",
                width = 80 - "dev@box ~> echo right".len()
            );
            pane.terminal
                .lock()
                .feed_recording_output(right_padded.as_bytes());
            pane.tick(cx);
            assert_eq!(
                pane.ai_command_status(&second),
                Some(crate::TerminalCommandFactStatus::Closed)
            );
            let second_record = pane
                .ai_command_records()
                .into_iter()
                .find(|record| record.command_id == second)
                .unwrap();
            assert_eq!(
                (second_record.command.as_str(), second_record.exit_code),
                ("echo right", Some(0))
            );
            let second_mark = pane
                .command_marks
                .iter()
                .find(|mark| mark.command_id == second)
                .expect("closed AI mark retained in pane.command_marks");
            assert_eq!(
                second_mark.command.as_deref(),
                Some("echo right"),
                "Closed event must keep clean AI command text instead of right-prompt padding"
            );
            // A subsequent reflow carrying the raw shell-extracted right-prompt text
            // must also preserve the clean AI-submitted command in pane.command_marks.
            let mut reflow_marks = pane.command_marks.clone();
            let shell_id = pane
                .command_mark_id_aliases
                .iter()
                .find_map(|(shell, frontend)| (frontend == &second).then(|| shell.clone()))
                .expect("shell alias recorded for adopted AI mark");
            if let Some(reflow_mark) = reflow_marks
                .iter_mut()
                .find(|mark| mark.command_id == second)
            {
                reflow_mark.command_id = shell_id;
                reflow_mark.submitted_by = None;
                reflow_mark.command = Some("echo right                                 [14:05:04]".into());
            }
            pane.handle_terminal_event(
                TerminalEvent::CommandMark(TerminalCommandMarkEvent::Reflowed {
                    cols: 80,
                    rows: 6,
                    prompt_start: None,
                    input_start: None,
                    marks: reflow_marks,
                }),
                cx,
            );
            let reflowed_second_mark = pane
                .command_marks
                .iter()
                .find(|mark| mark.command_id == second)
                .expect("reflowed AI mark retained in pane.command_marks");
            assert_eq!(
                reflowed_second_mark.command.as_deref(),
                Some("echo right"),
                "Reflowed event must keep clean AI command text instead of right-prompt padding"
            );
            assert_eq!(pane.ai_pending_command_id(), None);

            // Without OSC 133 B (Fish 4 / custom), a right-aligned timestamp still adopts the AI mark.
            pane.terminal
                .lock()
                .feed_recording_output(b"\x1b]133;A\x07(14:05:05) dev@box ~> ");
            pane.tick(cx);
            let third = pane.send_ai_command_line("false", cx).unwrap().unwrap();
            let no_b_right = format!(
                "\r(14:05:06) dev@box ~> false{:>width$}\r\n\x1b]133;C\x07\x1b]133;D;1\x07",
                "[2026-04-12  14:05:06]",
                width = 80 - "(14:05:06) dev@box ~> false".len()
            );
            // Keep the session locked while matching the actual parser event:
            // a competing drain must not turn the same echo into a mismatch.
            let events = {
                let mut session = pane.terminal.lock();
                session.feed_recording_output(no_b_right.as_bytes());
                let events = session.take_events();
                let created = events.iter().find_map(|event| match event {
                    TerminalEvent::CommandMark(TerminalCommandMarkEvent::Created(mark)) => Some(mark),
                    _ => None,
                }).expect("OSC C command mark");
                let (index, source) = pane.shell_integration_dedup_candidate(created)
                    .expect("the queued echo must still identify the submission");
                assert_eq!(source, TerminalCommandMarkDetectionSource::Ai);
                assert_eq!(pane.command_marks[index].command_id, third);
                events
            };
            for event in events {
                pane.handle_terminal_event(event, cx);
            }
            let third_record = pane
                .ai_command_records()
                .into_iter()
                .find(|record| record.command_id == third)
                .unwrap();
            assert_eq!(
                (third_record.status, third_record.exit_code),
                (crate::TerminalCommandFactStatus::Closed, Some(1))
            );
            assert_eq!(pane.ai_pending_command_id(), None);

            // Negative controls: non-right-aligned trailing args or a different echoed command
            // with a right prompt must not adopt the AI mark or supply its exit code.
            pane.terminal
                .lock()
                .feed_recording_output(b"\x1b]133;A\x07dev@box ~> \x1b]133;B\x07");
            pane.tick(cx);
            let rejected_args = pane.send_ai_command_line("false", cx).unwrap().unwrap();
            pane.terminal
                .lock()
                .feed_recording_output(b"false   extra\r\n\x1b]133;C\x07\x1b]133;D;0\x07");
            pane.tick(cx);
            let rejected_args_record = pane
                .ai_command_records()
                .into_iter()
                .find(|record| record.command_id == rejected_args)
                .unwrap();
            assert_eq!(rejected_args_record.exit_code, None);

            // A real draft can also be flush with the last column. Neither
            // a padded command nor an explicit differing OSC command is ours.
            for boundary in ["\x1b]133;C\x07", "\x1b]133;C;cmdline_url=false%20%20%5B14%3A05%3A06%5D\x07"] {
                pane.terminal.lock().feed_recording_output(
                    b"\x1b]133;A\x07dev@box ~> \x1b]133;B\x07",
                );
                pane.tick(cx);
                let id = pane.send_ai_command_line("false", cx).unwrap().unwrap();
                let suffix = if boundary.contains("cmdline_url") { "[14:05:06]" } else { "|| echo other" };
                let wire = format!("false{suffix:>width$}\r\n{boundary}\x1b]133;D;0\x07",
                    width = 80 - "dev@box ~> false".len());
                pane.terminal.lock().feed_recording_output(wire.as_bytes());
                pane.tick(cx);
                let record = pane.ai_command_records().into_iter().find(|r| r.command_id == id).unwrap();
                assert_eq!((record.command.as_str(), record.exit_code), ("false", None));
            }

            for (echo, clock) in [
                ("echo false", "[14:05:07]"),
                ("false  extra", "[2026-04-12  14:05:07]"),
            ] {
                pane.terminal
                    .lock()
                    .feed_recording_output(b"\x1b]133;A\x07(14:05:06) dev@box ~> ");
                pane.tick(cx);
                let rejected_other = pane.send_ai_command_line("false", cx).unwrap().unwrap();
                let other_right = format!(
                    "\r(14:05:07) dev@box ~> {echo}{clock:>width$}\r\n\x1b]133;C\x07\x1b]133;D;0\x07",
                    width = 80 - "(14:05:07) dev@box ~> ".len() - echo.len()
                );
                pane.terminal.lock().feed_recording_output(other_right.as_bytes());
                pane.tick(cx);
                let record = pane
                    .ai_command_records()
                    .into_iter()
                    .find(|record| record.command_id == rejected_other)
                    .unwrap();
                assert_eq!(record.exit_code, None, "{echo}");
            }

            // Scenario C: Authoritative OSC 133;A on a new prompt line after Ctrl+C / Enter
            // recovers even an unrecognized custom prompt without fabricating exit status.
            pane.terminal
                .lock()
                .feed_recording_output(b"\x1b]133;A\x07\x1b[35mcustom-fish 14:05:07 :: \x1b[0m");
            pane.tick(cx);
            let fourth = pane.send_ai_command_line("sleep 10", cx).unwrap().unwrap();
            // Same-line prompt repaint before execution must not falsely unlock input.
            pane.terminal.lock().feed_recording_output(
                b"\r\x1b]133;A\x07\x1b[35mcustom-fish 14:05:08 :: \x1b[0msleep 10",
            );
            pane.tick(cx);
            pane.last_terminal_activity = Instant::now() - Duration::from_secs(1);
            assert_eq!(pane.ai_pending_command_id(), Some(fourth.as_str()));

            // Ctrl+C returns a fresh OSC 133;A prompt on the next line.
            pane.terminal.lock().feed_recording_output(
                b"^C\r\n\x1b]133;A\x07\x1b[35mcustom-fish 14:05:09 :: \x1b[0m",
            );
            pane.tick(cx);
            pane.last_terminal_activity = Instant::now();
            assert!(pane.ai_command_prompt_settling(&fourth));
            assert!(!pane.ai_command_prompt_returned(&fourth));
            pane.last_terminal_activity = Instant::now() - Duration::from_secs(1);
            assert!(pane.ai_command_prompt_returned(&fourth));
            assert_eq!(pane.ai_pending_command_id(), None);
            let fourth_record = pane
                .ai_command_records()
                .into_iter()
                .find(|record| record.command_id == fourth)
                .unwrap();
            assert_eq!(
                (fourth_record.status, fourth_record.exit_code),
                (crate::TerminalCommandFactStatus::Open, None)
            );
            // The old A marker cannot authorize a write over a later draft.
            pane.terminal.lock().feed_recording_output(b"draft");
            pane.tick(cx);
            pane.last_terminal_activity = Instant::now() - Duration::from_secs(1);
            assert_eq!(pane.ai_pending_command_id(), Some(fourth.as_str()));

            // Scenario D: A 2-line prompt whose OSC 133;A sits on row N-1 repainting as a
            // transient prompt without OSC 133;C must not free input, even after a resize.
            pane.terminal.lock().feed_recording_output(
                b"\r\n\x1b]133;A\x07[14:05:10] dev@box ~/repo\r\ncustom-fish :: ",
            );
            pane.tick(cx);
            pane.terminal.lock().resize_with_cell_size(96, 6, 8, 16).unwrap();
            pane.tick(cx);
            let fifth = pane.send_ai_command_line("sleep 10", cx).unwrap().unwrap();
            pane.terminal.lock().resize_with_cell_size(90, 6, 8, 16).unwrap();
            pane.tick(cx);
            assert_eq!(pane.ai_command_status(&fifth), Some(crate::TerminalCommandFactStatus::Open));
            // Repaint jumps up to row N-1 (the prompt's own start line) and emits OSC 133;A.
            pane.terminal.lock().feed_recording_output(
                b"\x1b[A\r\x1b[K\x1b]133;A\x07[14:05:11] dev@box ~/repo\x1b[B\r\x1b[Kcustom-fish :: ",
            );
            // Playback does not increment the live drain counter.
            pane.terminal_output_generation += 1;
            pane.tick(cx);
            pane.last_terminal_activity = Instant::now() - Duration::from_secs(1);
            assert!(
                !pane.ai_command_prompt_returned(&fifth),
                "multi-line transient prompt repaint on prompt_start_line must not unlock input"
            );
            assert_eq!(pane.ai_pending_command_id(), Some(fifth.as_str()));

            // Only a fresh prompt below start_line unlocks the pending command.
            pane.terminal.lock().feed_recording_output(
                b"\r\n\x1b]133;A\x07[14:05:12] dev@box ~/repo\r\ncustom-fish :: ",
            );
            pane.tick(cx);
            pane.last_terminal_activity = Instant::now() - Duration::from_secs(1);
            assert!(pane.ai_command_prompt_returned(&fifth));
            assert_eq!(pane.ai_pending_command_id(), None);

            let clear = pane.send_ai_command_line("clear", cx).unwrap().unwrap();
            pane.terminal.lock().feed_recording_output(
                b"\x1b[H\x1b[J\x1b]133;A\x07[14:05:13] dev@box ~/repo\r\ncustom-fish :: ",
            );
            pane.terminal_output_generation += 1;
            pane.tick(cx);
            pane.last_terminal_activity = Instant::now() - Duration::from_secs(1);
            assert!(pane.ai_command_prompt_returned(&clear));
            assert_eq!(pane.ai_command_status(&clear), Some(crate::TerminalCommandFactStatus::Open));
        });
    }

    #[test]
    fn osc52_clipboard_read_respects_permission_and_formats_allowed_content() {
        let read_called = Cell::new(false);

        let response = build_osc52_clipboard_response(
            false,
            || {
                read_called.set(true);
                Some("clipboard".to_string())
            },
            &|text| format!("response:{text}"),
        );

        assert!(response.is_none());
        assert!(!read_called.get());

        let response =
            build_osc52_clipboard_response(true, || Some("clipboard".to_string()), &|text| {
                format!("response:{text}")
            })
            .unwrap();

        assert_eq!(response.as_str(), "response:clipboard");
    }

    fn timestamp_test_cell(ch: char) -> TerminalCell {
        TerminalCell::new(
            ch,
            TerminalColor::rgb(0xe6, 0xe8, 0xeb),
            TerminalColor::rgb(0x0d, 0x0f, 0x12),
            TerminalAttrs::default(),
            Default::default(),
        )
    }

    fn timestamp_test_row(absolute_line: i64, text: &str) -> TerminalRow {
        timestamp_test_row_with_input(absolute_line, text, false)
    }

    fn timestamp_test_row_with_input(
        absolute_line: i64,
        text: &str,
        active_input: bool,
    ) -> TerminalRow {
        let mut cells = text.chars().map(timestamp_test_cell).collect::<Vec<_>>();
        if cells.is_empty() {
            cells.push(timestamp_test_cell(' '));
        }
        let mut row = TerminalRow {
            line_id: absolute_line.max(0) as u64,
            source_id: absolute_line.max(0) as usize,
            absolute_line,
            cells: Arc::new(cells),
            wrapped: false,
            active_input,
            signature: 0,
            timestamp_signature: None,
            hints: Default::default(),
        };
        row.refresh_signature();
        row
    }

    fn record_timestampable_snapshot_rows(
        store: &mut TerminalRowTimestampStore,
        snapshot: &TerminalSnapshot,
        millis: u32,
    ) {
        for row in snapshot.lines.iter() {
            let mut row = row.clone();
            row.set_output_millis(Some(millis));
            record_timestampable_rows(store, std::slice::from_ref(&row));
        }
    }

    fn timestamp_test_snapshot(row: TerminalRow) -> TerminalSnapshot {
        TerminalSnapshot {
            row_reuse: None,
            logical_context: Vec::new(),
            generation: 1,
            cols: row.cells.len().max(1),
            rows: 1,
            cursor_col: 0,
            cursor_row: 0,
            mouse_cursor: None,
            cursor_shape: TerminalCursorShape::Block,
            display_offset: 0,
            scrollback_lines: 0,
            lines: vec![row].into(),
            images: Vec::new(),
        }
    }

    #[test]
    fn snapshot_line_ids_follow_scrolled_sources_without_reusing_recycled_rows() {
        let mut previous_lines = (0..3)
            .map(|line| timestamp_test_row(line, &format!("line-{line}")))
            .collect::<Vec<_>>();
        for (index, row) in previous_lines.iter_mut().enumerate() {
            row.line_id = 10 + index as u64;
            row.source_id = 100 + index;
        }
        let previous = TerminalSnapshot {
            row_reuse: None,
            logical_context: Vec::new(),
            generation: 1,
            cols: 8,
            rows: 3,
            cursor_col: 0,
            cursor_row: 2,
            mouse_cursor: None,
            cursor_shape: TerminalCursorShape::Block,
            display_offset: 0,
            scrollback_lines: 0,
            lines: previous_lines.into(),
            images: Vec::new(),
        };
        let mut next = previous.clone();
        next.lines = vec![
            previous.lines[1].clone(),
            previous.lines[2].clone(),
            previous.lines[0].clone(),
        ]
        .into();
        for (index, row) in next.lines.iter_mut().enumerate() {
            row.line_id = 0;
            row.absolute_line = index as i64;
        }
        next.lines[0].signature = 2_000;
        let mut next_line_id = 20;

        reconcile_snapshot_line_ids(&mut next, &previous, &mut next_line_id);

        assert_eq!(
            next.lines.iter().map(|row| row.line_id).collect::<Vec<_>>(),
            vec![11, 12, 20]
        );
        assert_eq!(next_line_id, 21);
    }

    #[test]
    fn row_timestamps_track_last_modified_nonblank_content() {
        let mut store = TerminalRowTimestampStore::default();
        let blank_snapshot = timestamp_test_snapshot(timestamp_test_row(42, "   "));
        record_timestampable_snapshot_rows(&mut store, &blank_snapshot, 36_000_000);

        // This fixture uses emulator source identity 42.
        assert!(!store.entries.contains_key(&42));

        let content_snapshot = timestamp_test_snapshot(timestamp_test_row(42, "ls"));
        record_timestampable_snapshot_rows(&mut store, &content_snapshot, 36_001_000);

        assert_eq!(
            store.get(42).map(|timestamp| timestamp.millis),
            Some(36_001_000)
        );

        assert_eq!(store.storage_bytes(), 28);
        let mut unchanged_snapshot =
            timestamp_test_snapshot(timestamp_test_row_with_input(42, "ls", true));
        unchanged_snapshot.cursor_col = 1;
        record_timestampable_snapshot_rows(&mut store, &unchanged_snapshot, 36_002_000);
        let unchanged_timestamp = store.get(42).expect("timestamped row");
        assert_eq!(unchanged_timestamp.millis, 36_001_000);
        assert_eq!(
            unchanged_timestamp.source_signature,
            unchanged_snapshot.lines[0].signature
        );

        let changed_snapshot = timestamp_test_snapshot(timestamp_test_row(42, "pwd"));
        let previous_frame = store.for_rows(&content_snapshot.lines);
        record_timestampable_snapshot_rows(&mut store, &changed_snapshot, 36_003_000);
        assert_eq!(previous_frame.get(42).unwrap().label(), "10:00:01.000");
        assert_eq!(
            store.get(42).map(|timestamp| timestamp.millis),
            Some(36_003_000)
        );

        // Resizing must not restamp an unchanged row.
        let wider_snapshot = timestamp_test_snapshot(timestamp_test_row(42, "pwd        "));
        record_timestampable_snapshot_rows(&mut store, &wider_snapshot, 36_004_000);
        assert_eq!(
            store.get(42).map(|timestamp| timestamp.millis),
            Some(36_003_000),
            "a width-only change must not re-stamp an unchanged row"
        );
        assert_eq!(
            store.get(42).map(|timestamp| timestamp.source_signature),
            Some(wider_snapshot.lines[0].signature),
            "the cheap invalidation key still follows the snapshot"
        );

        record_timestampable_snapshot_rows(&mut store, &content_snapshot, 3_723_004);
        let label = store.get(42).unwrap().label();
        assert_eq!(label, "01:02:03.004");
        assert_eq!(label.chars().count(), TERMINAL_TIMESTAMP_LABEL_CELLS);

        let cleared_snapshot = timestamp_test_snapshot(timestamp_test_row(42, ""));
        record_timestampable_snapshot_rows(&mut store, &cleared_snapshot, 36_005_000);

        assert!(!store.entries.contains_key(&42));
    }

    #[test]
    fn row_timestamps_track_styled_trailing_spaces() {
        for style in ["\x1b[41m", "\x1b[4m", "\x1b]8;;https://example.com\x07"] {
            let mut terminal =
                TerminalSession::recording_playback(12, 1, GraphicsOptions::default(), 10);
            terminal.feed_recording_output(b"pwd   ");
            let initial = terminal.snapshot();
            let key = terminal_row_timestamp_identity(&initial.lines[0]);
            let mut store = TerminalRowTimestampStore::default();
            record_timestampable_snapshot_rows(&mut store, &initial, 1_000);

            terminal.feed_recording_output(b"\x1b[1;4H");
            terminal.feed_recording_output(style.as_bytes());
            terminal.feed_recording_output(b" \x1b[0m\x1b]8;;\x07");
            record_timestampable_snapshot_rows(&mut store, &terminal.snapshot(), 3_000);
            assert_eq!(store.get(key).unwrap().millis, 3_000, "{style:?}");

            terminal.feed_recording_output(b"\x1b[1;4H ");
            record_timestampable_snapshot_rows(&mut store, &terminal.snapshot(), 4_000);
            assert_eq!(store.get(key).unwrap().millis, 4_000, "{style:?}");
        }
    }

    #[test]
    fn timestamp_identity_survives_burst_output_and_viewport_jumps() {
        let mut terminal =
            TerminalSession::recording_playback(20, 3, GraphicsOptions::default(), 10);
        terminal.feed_recording_output(b"same\r\nsame\r\nsame\r\nsame\r\nsame\r\nsame\r\nsame\r\nsame\r\nsame\r\nsame\r\nkept\r\nsame");
        let before = terminal.snapshot();
        let kept = before
            .lines
            .iter()
            .find(|row| row.text().trim() == "kept")
            .unwrap();
        let original_key = terminal_row_timestamp_identity(kept);
        let burst_time = kept
            .output_millis()
            .expect("first burst carries its own time");
        let mut store = TerminalRowTimestampStore::default();
        record_timestampable_snapshot_rows(&mut store, &before, 1_000);
        terminal.feed_recording_output(b"\r\nsame\r\nsame\r\nsame\r\nsame");
        let after = terminal.snapshot();
        record_timestampable_snapshot_rows(&mut store, &after, 2_000);
        for row in after.lines.iter().filter(|row| row.text().trim() == "same") {
            assert_eq!(
                store
                    .get(terminal_row_timestamp_identity(row))
                    .unwrap()
                    .millis,
                2_000
            );
        }
        terminal.scroll_to_top();
        let top = terminal.snapshot();
        // The history above the first viewport was never rendered. Visit it
        // after the newer output, without supplying a presentation clock.
        let mut delayed = TerminalRowTimestampStore::default();
        record_timestampable_rows(&mut delayed, &after.lines);
        record_timestampable_rows(&mut delayed, &top.lines);
        for row in &top.lines {
            assert_eq!(
                delayed
                    .get(terminal_row_timestamp_identity(row))
                    .unwrap()
                    .millis,
                burst_time
            );
        }
        record_timestampable_snapshot_rows(&mut store, &top, 5_000);
        terminal.scroll_to_display_offset(4);
        let historical = terminal.snapshot();
        let kept = historical
            .lines
            .iter()
            .find(|row| row.text().trim() == "kept")
            .unwrap();
        record_timestampable_snapshot_rows(&mut store, &historical, 5_000);
        assert_eq!(terminal_row_timestamp_identity(kept), original_key);
        assert_eq!(store.get(original_key).unwrap().millis, 1_000);
    }

    #[test]
    fn timestamp_identity_follows_local_line_deletion_without_moving_other_rows() {
        let mut terminal =
            TerminalSession::recording_playback(20, 4, GraphicsOptions::default(), 10);
        terminal.feed_recording_output(b"fixed\r\nremoved\r\nkept\r\nlast");
        let before = terminal.snapshot();
        let mut store = TerminalRowTimestampStore::default();
        record_timestampable_snapshot_rows(&mut store, &before, 1_000);
        terminal.feed_recording_output(b"\x1b[2;1H\x1b[M");
        let after = terminal.snapshot();
        assert_eq!(after.scrollback_lines, before.scrollback_lines);
        record_timestampable_snapshot_rows(&mut store, &after, 2_000);
        for text in ["fixed", "kept", "last"] {
            let row = after
                .lines
                .iter()
                .find(|row| row.text().trim() == text)
                .unwrap();
            assert_eq!(
                store
                    .get(terminal_row_timestamp_identity(row))
                    .unwrap()
                    .millis,
                1_000,
                "{text}"
            );
        }
    }

    #[test]
    fn timestamp_cache_bounds_sparse_identities_and_revisited_history() {
        let timestamp = |id: u64| TerminalRowTimestamp {
            millis: u32::try_from(id).unwrap(),
            signature: id,
            source_signature: id,
        };
        let mut entries = (0..1100)
            .map(|id| (id * 1000, timestamp(id)))
            .collect::<std::collections::BTreeMap<_, _>>();
        trim_row_timestamp_history(&mut entries, 50);
        assert_eq!(entries.len(), 50);
        assert!(entries.contains_key(&1_099_000));
        for id in 0..1100 {
            entries.insert(id, timestamp(id));
        }
        trim_row_timestamp_history(&mut entries, 50);
        assert_eq!(entries.len(), 50);
        assert!(!entries.contains_key(&1));
    }

    #[gpui::test]
    fn enter_requests_reconnect_only_for_an_exited_ssh_pane(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    DEFAULT_COLS,
                    DEFAULT_ROWS,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .expect("test terminal pane")
            })
        });
        let key = |name: &str| gpui::KeyDownEvent {
            keystroke: gpui::Keystroke::parse(name).expect("valid keystroke"),
            is_held: false,
            prefer_character_input: false,
        };
        pane.update(cx, |pane, cx| {
            // The reconnect gesture belongs to SSH panes whose shell has exited.
            // A live session keeps delivering Enter to the shell.
            pane.session_kind = TerminalSessionKind::SshPty;
            pane.test_accepts_input = true;
            assert!(pane.handle_key(&key("enter"), cx));
            assert_eq!(pane.take_context_action_request(), None);

            pane.handle_terminal_event(TerminalEvent::ChildExited(None), cx);

            // Shift+Enter stays available to the session path.
            pane.handle_key(&key("shift-enter"), cx);
            assert_eq!(pane.take_context_action_request(), None);

            assert!(pane.handle_key(&key("enter"), cx));
            assert_eq!(
                pane.take_context_action_request(),
                Some(TerminalContextAction::Reconnect)
            );
            // The workspace consumes the request once.
            assert_eq!(pane.take_context_action_request(), None);
        });
    }

    #[gpui::test]
    fn session_transitions_close_kitty_file_transmission_prompt(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    DEFAULT_COLS,
                    DEFAULT_ROWS,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .expect("test terminal pane")
            })
        });
        pane.update(cx, |pane, cx| {
            let control = KittyFileTransmissionControl::new();
            for (name, event) in [
                ("processing failed", TerminalEvent::ProcessingFailed),
                ("startup failed", TerminalEvent::StartupFailed),
                ("child exited", TerminalEvent::ChildExited(Some(1))),
                ("session restarted", TerminalEvent::SessionRestarted),
            ] {
                pane.kitty_file_transmission_prompt = Some(control.authorization_prompt().unwrap());
                pane.handle_terminal_event(event, cx);
                assert!(
                    pane.kitty_file_transmission_prompt.is_none(),
                    "{name}: stale confirmation must close"
                );
            }
        });
    }

    #[gpui::test]
    fn in_band_drop_fallback_requires_confirmation_enforces_guards_and_consumes_once(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let file_a = dir.path().join("nginx.conf");
        let file_b = dir.path().join("extra.conf");
        let subdir = dir.path().join("conf.d");
        std::fs::write(&file_a, b"events {}\n").unwrap();
        std::fs::write(&file_b, b"http {}\n").unwrap();
        std::fs::create_dir(&subdir).unwrap();

        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    DEFAULT_COLS,
                    DEFAULT_ROWS,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .expect("test terminal pane")
            })
        });
        let recorded_input = |pane: &mut TerminalPane| -> String {
            pane.recorder
                .take()
                .map(|recorder| {
                    recorder
                        .stop()
                        .lines()
                        .skip(1)
                        .filter_map(|line| {
                            let event = serde_json::from_str::<serde_json::Value>(line).ok()?;
                            (event[1].as_str() == Some("i"))
                                .then(|| event[2].as_str().unwrap_or_default().to_owned())
                        })
                        .collect::<String>()
                })
                .unwrap_or_default()
        };
        let reset_recorder = |pane: &mut TerminalPane| {
            pane.recorder = Some(TerminalRecorder::start(
                DEFAULT_COLS,
                DEFAULT_ROWS,
                TerminalRecordingOptions {
                    capture_input: true,
                    title: None,
                    theme: None,
                },
            ));
        };

        pane.update(cx, |pane, cx| {
            pane.session_kind = TerminalSessionKind::SshPty;
            pane.test_accepts_input = true;
            reset_recorder(pane);

            // Reject directories, multi-file drops, and trzsz when trzsz policy is disabled.
            pane.request_in_band_drop_upload(
                oxideterm_settings::TerminalDropFallback::Zmodem,
                vec![subdir.clone()],
                cx,
            );
            assert!(pane.drop_fallback_prompt.is_none());
            pane.request_in_band_drop_upload(
                oxideterm_settings::TerminalDropFallback::Zmodem,
                vec![file_a.clone(), file_b.clone()],
                cx,
            );
            assert!(pane.drop_fallback_prompt.is_none());
            pane.request_in_band_drop_upload(
                oxideterm_settings::TerminalDropFallback::Trzsz,
                vec![file_a.clone()],
                cx,
            );
            assert!(pane.drop_fallback_prompt.is_none());

            // Reject alternate screen and unfinished partial user input.
            pane.terminal.lock().feed_recording_output(b"\x1b[?1049h");
            pane.request_in_band_drop_upload(
                oxideterm_settings::TerminalDropFallback::Zmodem,
                vec![file_a.clone()],
                cx,
            );
            assert!(pane.drop_fallback_prompt.is_none());
            pane.terminal.lock().feed_recording_output(b"\x1b[?1049l");

            pane.input_tracker.value = "rm -rf ".to_string();
            pane.request_in_band_drop_upload(
                oxideterm_settings::TerminalDropFallback::Zmodem,
                vec![file_a.clone()],
                cx,
            );
            assert!(pane.drop_fallback_prompt.is_none());
            pane.input_tracker.value.clear();
            assert_eq!(
                recorded_input(pane),
                "",
                "rejected drops must not write PTY"
            );

            // Valid single file opens pane confirmation without writing rz yet.
            reset_recorder(pane);
            pane.request_in_band_drop_upload(
                oxideterm_settings::TerminalDropFallback::Zmodem,
                vec![file_a.clone()],
                cx,
            );
            let prompt = pane
                .drop_fallback_prompt
                .clone()
                .expect("confirmation prompt should open");
            assert_eq!(prompt.file_name, "nginx.conf");
            assert_eq!(
                recorded_input(pane),
                "",
                "unconfirmed drop must not write PTY"
            );

            // Confirming writes exact rz\r and arms one-shot ZMODEM upload intent.
            reset_recorder(pane);
            pane.resolve_drop_fallback_prompt(&prompt, true, cx);
            assert!(pane.drop_fallback_prompt.is_none());
            assert_eq!(recorded_input(pane), "rz\r");

            // Wrong direction discards pending intent and returns None.
            assert_eq!(
                pane.consume_pending_drop_upload_for_modem(
                    &oxideterm_terminal::TerminalModemTransferRequest::new(
                        oxideterm_modem_transfer::DetectedModemProtocol::Zmodem,
                        oxideterm_modem_transfer::ModemTransferDirection::Download,
                    ),
                    oxideterm_audit::AuditSource::System,
                ),
                None
            );
            assert!(
                pane.pending_drop_upload.is_none(),
                "mismatched handshake must clear pending intent"
            );

            // Re-arm and verify matching handshake consumes the file exactly once.
            pane.request_in_band_drop_upload(
                oxideterm_settings::TerminalDropFallback::Zmodem,
                vec![file_a.clone()],
                cx,
            );
            let prompt = pane.drop_fallback_prompt.clone().unwrap();
            pane.resolve_drop_fallback_prompt(&prompt, true, cx);
            let matched = pane.consume_pending_drop_upload_for_modem(
                &oxideterm_terminal::TerminalModemTransferRequest::new(
                    oxideterm_modem_transfer::DetectedModemProtocol::Zmodem,
                    oxideterm_modem_transfer::ModemTransferDirection::Upload,
                ),
                oxideterm_audit::AuditSource::System,
            );
            assert_eq!(matched, Some(file_a.clone()));
            assert_eq!(
                pane.consume_pending_drop_upload_for_modem(
                    &oxideterm_terminal::TerminalModemTransferRequest::new(
                        oxideterm_modem_transfer::DetectedModemProtocol::Zmodem,
                        oxideterm_modem_transfer::ModemTransferDirection::Upload,
                    ),
                    oxideterm_audit::AuditSource::System,
                ),
                None
            );

            // Subsequent user input or session restart invalidates pending upload.
            pane.request_in_band_drop_upload(
                oxideterm_settings::TerminalDropFallback::Zmodem,
                vec![file_a.clone()],
                cx,
            );
            let prompt = pane.drop_fallback_prompt.clone().unwrap();
            pane.resolve_drop_fallback_prompt(&prompt, true, cx);
            let mode = pane.terminal.lock().mode();
            pane.observe_user_input("text", b"ls\r", mode, cx);
            assert!(pane.pending_drop_upload.is_none());

            pane.request_in_band_drop_upload(
                oxideterm_settings::TerminalDropFallback::Zmodem,
                vec![file_a],
                cx,
            );
            let prompt = pane.drop_fallback_prompt.clone().unwrap();
            pane.resolve_drop_fallback_prompt(&prompt, true, cx);
            pane.handle_terminal_event(TerminalEvent::SessionRestarted, cx);
            assert!(pane.pending_drop_upload.is_none());
        });
    }

    #[gpui::test]
    fn modem_prompt_shows_immediate_progress_suppresses_typing_and_cancels_on_ctrl_c(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    DEFAULT_COLS,
                    DEFAULT_ROWS,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .expect("test terminal pane")
            })
        });
        let cancel = [[0x18u8; 8], [0x08u8; 8]].concat();
        let transfer = oxideterm_modem_transfer::ModemTransfer::new_with_wake_and_cancel(
            b"**\x18B0100000023be50\r\x8a\x11",
            None,
            &cancel,
        );
        pane.update(cx, |pane, cx| {
            pane.test_accepts_input = true;
            pane.handle_modem_transfer_prompt(
                oxideterm_terminal::TerminalModemTransferRequest::new(
                    oxideterm_modem_transfer::DetectedModemProtocol::Zmodem,
                    oxideterm_modem_transfer::ModemTransferDirection::Upload,
                ),
                transfer.clone(),
                oxideterm_audit::AuditSource::System,
                cx,
            );
            // Overlay and cancel path must exist before any worker progress arrives.
            assert!(pane.modem_prompt_active);
            assert!(pane.modem_progress.is_some());

            // Ordinary typing is suppressed while the modem transfer owns the stream.
            assert!(!pane.commit_text_without_broadcast("ls", cx));
            assert!(pane.handle_key(
                &gpui::KeyDownEvent {
                    keystroke: gpui::Keystroke::parse("enter").unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                },
                cx,
            ));
            assert!(pane.modem_prompt_active);

            // Ctrl+C cancels the transfer with ZMODEM abort bytes and detaches immediately.
            cx.set_global(TerminalKeybindings {
                bindings: vec![(
                    gpui::KeyBinding::new("ctrl-c", gpui::NoAction {}, None),
                    TerminalShortcut::CopyAll,
                )],
                normalize: |key| Some(key.clone()),
            });
            assert!(pane.handle_key(
                &gpui::KeyDownEvent {
                    keystroke: gpui::Keystroke::parse("ctrl-c").unwrap(),
                    is_held: false,
                    prefer_character_input: false,
                },
                cx,
            ));
            assert!(!pane.modem_prompt_active);
            assert!(pane.modem_progress.is_none());
            assert!(pane.modem_transfer.is_none());
            assert!(transfer.is_stopped());
            assert_eq!(
                transfer.take_server_write().as_deref(),
                Some(cancel.as_slice())
            );
        });
    }

    #[gpui::test]
    fn kitty_request_survives_delayed_session_restart_event(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    DEFAULT_COLS,
                    DEFAULT_ROWS,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .expect("test terminal pane")
            })
        });
        pane.update(cx, |pane, cx| {
            let control = KittyFileTransmissionControl::new();
            let new_session_control = KittyFileTransmissionControl::new();
            pane.kitty_file_transmission = Some(control.clone());
            let old_prompt = control.authorization_prompt().unwrap();
            pane.kitty_file_transmission_prompt = Some(old_prompt.clone());
            pane.handle_terminal_event(TerminalEvent::ChildExited(None), cx);
            pane.kitty_file_transmission = Some(new_session_control.clone());
            new_session_control.request_authorization();
            pane.tick(cx);
            assert!(pane.kitty_file_transmission_prompt.is_none());

            pane.handle_terminal_event(TerminalEvent::SessionRestarted, cx);
            pane.tick(cx);
            let current_prompt = pane
                .kitty_file_transmission_prompt
                .clone()
                .expect("the new session's confirmation");
            pane.resolve_kitty_file_transmission(&old_prompt, true, cx);
            assert!(
                pane.kitty_file_transmission_prompt.as_ref() == Some(&current_prompt),
                "an old dialog callback must leave the new prompt open"
            );
            pane.resolve_kitty_file_transmission(&current_prompt, true, cx);
            new_session_control.request_authorization();
            assert!(new_session_control.pending_authorization_prompt().is_none());
        });
    }

    #[gpui::test]
    fn session_highlight_override_wins_over_connection_and_application_rules(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalTestRoot);
        // Highlight precedence is independent of a live shell and must not start a PTY.
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    DEFAULT_COLS,
                    DEFAULT_ROWS,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .expect("test terminal pane")
            })
        });
        let rule = |id: &str| TerminalHighlightRule {
            id: id.to_string(),
            pattern: id.to_string(),
            enabled: true,
            ..TerminalHighlightRule::default()
        };
        pane.update(cx, |pane, cx| {
            let mut application = TerminalUiPreferences::default();
            application.highlight_rules = Arc::from([rule("application")]);
            pane.set_preference_overrides(
                TerminalUiPreferenceOverrides {
                    highlight_rules: Some(Arc::from([rule("connection")])),
                    highlight_rule_set_id: Some("connection-set".to_string()),
                    ..TerminalUiPreferenceOverrides::default()
                },
                application.clone(),
                cx,
            );
            pane.set_session_highlight_override(
                Some(TerminalHighlightRuleSetOverride {
                    id: "session-set".to_string(),
                    rules: Arc::from([rule("session")]),
                }),
                application,
                cx,
            );
        });

        pane.read_with(cx, |pane, _cx| {
            assert_eq!(pane.preferences.highlight_rules[0].id, "session");
            assert_eq!(pane.session_highlight_rule_set_id(), Some("session-set"));
        });
    }
}

#[cfg(test)]
#[path = "app/ssh_worker_tests.rs"]
mod ssh_worker_tests;
