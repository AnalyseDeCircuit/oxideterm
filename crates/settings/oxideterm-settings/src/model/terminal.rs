#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StartupWorkspaceRestoreMode {
    Off,
    #[default]
    LayoutOnly,
    RestoreAndReconnect,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct GeneralSettings {
    pub language: Language,
    pub update_channel: UpdateChannel,
    #[serde(rename = "updateSource", default)]
    pub update_source: UpdateSource,
    #[serde(rename = "startupWorkspaceRestore", default)]
    pub startup_workspace_restore: StartupWorkspaceRestoreMode,
    #[serde(
        rename = "minimizeToTrayOnClose",
        default = "default_minimize_to_tray_on_close"
    )]
    pub minimize_to_tray_on_close: bool,
    // Next/Previous Tab keeps the released wrap-around unless the user stops at the strip edges.
    #[serde(rename = "wrapTabSwitching", default = "default_wrap_tab_switching")]
    pub wrap_tab_switching: bool,
    #[serde(
        rename = "externalConnectionUrisEnabled",
        default = "default_external_connection_uris_enabled"
    )]
    pub external_connection_uris_enabled: bool,
    #[serde(rename = "autoCheckUpdates", default = "default_auto_check_updates")]
    pub auto_check_updates: bool,
    #[serde(rename = "offlineMode", default)]
    pub offline_mode: bool,
    #[serde(
        rename = "skippedUpdateVersion",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub skipped_update_version: Option<String>,
    #[serde(default)]
    pub update_proxy: UpdateProxySettings,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            language: Language::ZhCn,
            update_channel: UpdateChannel::default(),
            update_source: UpdateSource::default(),
            startup_workspace_restore: StartupWorkspaceRestoreMode::default(),
            minimize_to_tray_on_close: default_minimize_to_tray_on_close(),
            wrap_tab_switching: default_wrap_tab_switching(),
            external_connection_uris_enabled: default_external_connection_uris_enabled(),
            auto_check_updates: default_auto_check_updates(),
            offline_mode: false,
            skipped_update_version: None,
            update_proxy: UpdateProxySettings::default(),
            extra: ExtraFields::new(),
        }
    }
}

pub const OFFLINE_MODE_ENV: &str = "OXIDETERM_OFFLINE";

pub fn parse_offline_mode_env_token(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

pub fn offline_mode_env_override() -> Option<bool> {
    std::env::var(OFFLINE_MODE_ENV)
        .ok()
        .as_deref()
        .and_then(parse_offline_mode_env_token)
}

impl GeneralSettings {
    /// Returns whether official public network requests (update checks, release
    /// history, and plugin marketplace fetches) are disabled for this session.
    pub fn effective_offline_mode(&self) -> bool {
        offline_mode_env_override().unwrap_or(self.offline_mode)
    }
}

fn default_minimize_to_tray_on_close() -> bool {
    true
}

fn default_wrap_tab_switching() -> bool {
    true
}

fn default_auto_check_updates() -> bool {
    true
}

fn default_external_connection_uris_enabled() -> bool {
    // External applications should not open connections until the user opts in.
    false
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalAutosuggestSettings {
    #[serde(default = "default_terminal_autosuggest_enabled")]
    pub enabled: bool,
    pub local_shell_history: bool,
    #[serde(default)]
    pub ssh_client_side_history_fallback: bool,
    #[serde(default)]
    pub save_history: bool,
    #[serde(default = "default_history_retention_days")]
    pub history_retention_days: u32,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for TerminalAutosuggestSettings {
    fn default() -> Self {
        Self {
            enabled: default_terminal_autosuggest_enabled(),
            local_shell_history: true,
            ssh_client_side_history_fallback: false,
            save_history: false,
            history_retention_days: default_history_retention_days(),
            extra: ExtraFields::new(),
        }
    }
}

fn default_terminal_autosuggest_enabled() -> bool {
    true
}

fn default_history_retention_days() -> u32 {
    90
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalTriggerSettings {
    // Shell execution is a separate trust decision from enabling ordinary terminal triggers.
    #[serde(default)]
    pub explicit_shell_enabled: bool,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for TerminalTriggerSettings {
    fn default() -> Self {
        Self {
            explicit_shell_enabled: false,
            extra: ExtraFields::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalCommandBarSettings {
    pub enabled: bool,
    #[serde(default = "default_command_bar_show_command_sender")]
    pub show_command_sender: bool,
    pub git_status: bool,
    #[serde(default = "default_command_bar_project_tasks")]
    pub project_tasks: bool,
    #[serde(default = "default_command_bar_current_directory_awareness")]
    pub current_directory_awareness: bool,
    #[serde(default = "default_command_bar_show_current_directory")]
    pub show_current_directory: bool,
    #[serde(default = "default_command_bar_ssh_latency")]
    pub ssh_latency: bool,
    #[serde(default = "default_ssh_latency_interval_secs")]
    pub ssh_latency_interval_secs: u16,
    pub smart_completion: bool,
    pub quick_commands_enabled: bool,
    #[serde(default)]
    pub quick_bar_enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quick_bar_category: Option<String>,
    pub quick_commands_confirm_before_run: bool,
    pub quick_commands_show_toast: bool,
    pub focus_handoff_commands: Vec<String>,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

/// Commands that normally take over terminal input after launch.
pub const RECOMMENDED_FOCUS_HANDOFF_COMMANDS: &[&str] = &[
    "agy",
    "btop",
    "claude",
    "codex",
    "emacs",
    "fzf",
    "htop",
    "lazydocker",
    "lazygit",
    "less",
    "man",
    "micro",
    "nano",
    "nvim",
    "opencode",
    "ranger",
    "screen",
    "ssh",
    "tig",
    "tmux",
    "top",
    "vi",
    "vim",
    "yazi",
];

impl Default for TerminalCommandBarSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            show_command_sender: true,
            git_status: true,
            project_tasks: true,
            current_directory_awareness: true,
            show_current_directory: true,
            ssh_latency: true,
            ssh_latency_interval_secs: default_ssh_latency_interval_secs(),
            smart_completion: true,
            quick_commands_enabled: true,
            quick_bar_enabled: false,
            quick_bar_category: None,
            quick_commands_confirm_before_run: false,
            quick_commands_show_toast: true,
            focus_handoff_commands: RECOMMENDED_FOCUS_HANDOFF_COMMANDS
                .iter()
                .map(|command| (*command).to_string())
                .collect(),
            extra: ExtraFields::new(),
        }
    }
}

fn default_command_bar_project_tasks() -> bool {
    true
}

fn default_command_bar_current_directory_awareness() -> bool {
    true
}

fn default_ssh_latency_interval_secs() -> u16 {
    10
}

fn default_command_bar_ssh_latency() -> bool {
    true
}

fn default_command_bar_show_current_directory() -> bool {
    true
}

fn default_command_bar_show_command_sender() -> bool {
    true
}

fn default_command_marks_show_outline() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalCommandMarksSettings {
    pub enabled: bool,
    #[serde(default)]
    pub folding_enabled: bool,
    #[serde(default)]
    pub auto_detect_command_boundaries: bool,
    pub user_input_observed: bool,
    pub heuristic_detection: bool,
    pub show_hover_actions: bool,
    #[serde(default = "default_command_marks_show_outline")]
    pub show_command_outline: bool,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for TerminalCommandMarksSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            folding_enabled: false,
            auto_detect_command_boundaries: false,
            user_input_observed: false,
            heuristic_detection: false,
            show_hover_actions: true,
            show_command_outline: default_command_marks_show_outline(),
            extra: ExtraFields::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InBandTransferSettings {
    pub enabled: bool,
    pub provider: String,
    pub allow_directory: bool,
    pub max_chunk_bytes: i64,
    pub max_file_count: i64,
    pub max_total_bytes: i64,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum XmodemBlockSize {
    #[default]
    #[serde(rename = "128")]
    Bytes128,
    #[serde(rename = "1024")]
    Bytes1024,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum KermitTransferMode {
    #[default]
    Binary,
    TextUtf8,
    TextLatin1,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum KermitConflictAction {
    #[default]
    Rename,
    Skip,
    Replace,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KermitTransferSettings {
    #[serde(default)]
    pub mode: KermitTransferMode,
    #[serde(default)]
    pub conflict: KermitConflictAction,
    #[serde(default)]
    pub recursive: bool,
    #[serde(default)]
    pub request_resume: bool,
    #[serde(default)]
    pub streaming: bool,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TerminalDropFallback {
    #[default]
    Off,
    Zmodem,
    Trzsz,
}

impl Default for InBandTransferSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: "trzsz".to_string(),
            allow_directory: true,
            max_chunk_bytes: 1024 * 1024,
            max_file_count: 1024,
            max_total_bytes: 10 * 1024 * 1024 * 1024,
            extra: ExtraFields::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalGraphicsSettings {
    pub enabled: bool,
    pub sixel: bool,
    pub iterm2_inline: bool,
    pub kitty: bool,
    pub pixel_limit: i64,
    pub storage_limit_mb: i64,
    pub show_placeholder: bool,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for TerminalGraphicsSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            sixel: true,
            iterm2_inline: true,
            kitty: true,
            pixel_limit: 16_777_216,
            storage_limit_mb: 256,
            show_placeholder: true,
            extra: ExtraFields::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalUnicodeSettings {
    pub bidi_enabled: bool,
    pub rtl_debug_overlay: bool,
    #[serde(default)]
    pub width_mode: TerminalUnicodeWidthMode,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for TerminalUnicodeSettings {
    fn default() -> Self {
        Self {
            bidi_enabled: true,
            rtl_debug_overlay: false,
            width_mode: TerminalUnicodeWidthMode::default(),
            extra: ExtraFields::new(),
        }
    }
}

fn default_terminal_smooth_scroll() -> bool {
    true
}

fn default_highlight_tab_on_new_output() -> bool {
    true
}

fn default_open_links_with_modifier() -> bool {
    // Terminal clicks commonly focus or select text, so opening links requires deliberate input.
    true
}

fn default_detect_file_paths_as_links() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TerminalTimestampPrecision {
    Minutes,
    Seconds,
    #[default]
    Milliseconds,
}

fn default_timestamp_hover() -> bool {
    true
}

fn default_terminal_semantic_coloring() -> bool {
    // Semantic coloring is opt-in because it changes application-provided terminal output.
    false
}

fn default_application_mouse_first() -> bool {
    true
}

fn default_confirm_before_closing_ssh() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TerminalBellStyle {
    Off,
    #[default]
    SoftFlash,
    EdgeGlow,
    CursorPulse,
    HeaderStrip,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TerminalSemanticScheme {
    #[default]
    Balanced,
    Conservative,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TerminalBroadcastTargetKind {
    Ssh,
    Mosh,
    Et,
    Telnet,
    Serial,
    Ble,
}

#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalBroadcastTargetRef {
    // Pane IDs are runtime-only; the saved profile ID keeps membership stable across launches.
    pub kind: TerminalBroadcastTargetKind,
    pub saved_connection_id: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalBroadcastGroup {
    // The UUID keeps documents and the interactive broadcaster bound across renames.
    pub id: uuid::Uuid,
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<TerminalBroadcastTargetRef>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TerminalSessionLogFileMode {
    #[default]
    Unique,
    Append,
    Overwrite,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TerminalSessionLogSizeLimitPolicy {
    #[default]
    Stop,
    Rotate,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TerminalSessionLogSettings {
    // Automatic logging remains opt-in because terminal output may contain sensitive data.
    pub automatic: bool,
    // None keeps logs under the active OxideTerm data directory.
    pub directory: Option<String>,
    pub ask_directory: bool,
    pub directory_cleanup_safe: bool,
    // This relative template is resolved safely below the configured log directory.
    pub directory_template: String,
    pub include_control_sequences: bool,
    pub retention_days: i64,
    pub max_file_size_mib: i64,
    pub size_limit_policy: TerminalSessionLogSizeLimitPolicy,
    pub file_name_template: String,
    pub content_template: String,
    pub file_mode: TerminalSessionLogFileMode,
}

impl Default for TerminalSessionLogSettings {
    fn default() -> Self {
        Self {
            automatic: false,
            directory: None,
            ask_directory: true,
            directory_cleanup_safe: true,
            directory_template: String::new(),
            include_control_sequences: false,
            retention_days: 30,
            max_file_size_mib: 100,
            size_limit_policy: TerminalSessionLogSizeLimitPolicy::Stop,
            file_name_template: "{date}_{time}_{protocol}_{session}.log".to_string(),
            content_template: "[{timestamp}] {text}".to_string(),
            file_mode: TerminalSessionLogFileMode::Unique,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TerminalRightClickAction {
    #[default]
    Menu,
    PasteWithoutMouseTracking,
    PasteAlways,
}

pub const DEFAULT_CURSOR_TRAIL_OPACITY: f64 = 0.6;
pub const MIN_CURSOR_TRAIL_OPACITY: f64 = 0.1;
pub const MAX_CURSOR_TRAIL_OPACITY: f64 = 1.0;
pub const DEFAULT_CURSOR_TRAIL_FAST_DECAY_MS: i64 = 100;
pub const DEFAULT_CURSOR_TRAIL_SLOW_DECAY_MS: i64 = 400;
pub const MIN_CURSOR_TRAIL_DECAY_MS: i64 = 20;
pub const MAX_CURSOR_TRAIL_DECAY_MS: i64 = 1200;
pub const DEFAULT_CURSOR_TRAIL_START_THRESHOLD: i64 = 2;
pub const MAX_CURSOR_TRAIL_START_THRESHOLD: i64 = 20;

const fn default_cursor_trail_opacity() -> f64 {
    DEFAULT_CURSOR_TRAIL_OPACITY
}

const fn default_cursor_trail_fast_decay_ms() -> i64 {
    DEFAULT_CURSOR_TRAIL_FAST_DECAY_MS
}

const fn default_cursor_trail_slow_decay_ms() -> i64 {
    DEFAULT_CURSOR_TRAIL_SLOW_DECAY_MS
}

const fn default_cursor_trail_start_threshold() -> i64 {
    DEFAULT_CURSOR_TRAIL_START_THRESHOLD
}

/// Parses an optional `#RRGGBB` / `RRGGBB` hex color into a 24-bit RGB value.
pub fn parse_cursor_trail_color(value: &str) -> Option<u32> {
    let trimmed = value.trim();
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    (hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(hex, 16).ok())
        .flatten()
}

/// Normalizes an optional cursor trail hex color. Empty input means "follow theme cursor color".
pub fn normalize_cursor_trail_color(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Some(String::new());
    }
    parse_cursor_trail_color(trimmed).map(|rgb| format!("#{rgb:06x}"))
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorTrailSettings {
    #[serde(default)]
    pub enabled: bool,
    /// Optional `#RRGGBB` override; empty string follows the active terminal cursor color.
    #[serde(default)]
    pub color: String,
    #[serde(default = "default_cursor_trail_opacity")]
    pub opacity: f64,
    /// Leading-corner exponential decay duration in milliseconds.
    #[serde(default = "default_cursor_trail_fast_decay_ms")]
    pub fast_decay_ms: i64,
    /// Trailing-corner exponential decay duration in milliseconds.
    #[serde(default = "default_cursor_trail_slow_decay_ms")]
    pub slow_decay_ms: i64,
    /// Minimum jump distance in cells (`max(|dx|, |dy|)`) required to start a new trail.
    #[serde(default = "default_cursor_trail_start_threshold")]
    pub start_threshold: i64,
}

impl Default for CursorTrailSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            color: String::new(),
            opacity: DEFAULT_CURSOR_TRAIL_OPACITY,
            fast_decay_ms: DEFAULT_CURSOR_TRAIL_FAST_DECAY_MS,
            slow_decay_ms: DEFAULT_CURSOR_TRAIL_SLOW_DECAY_MS,
            start_threshold: DEFAULT_CURSOR_TRAIL_START_THRESHOLD,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalSettings {
    pub theme: String,
    #[serde(default)]
    pub system_themes: SystemThemeSettings,
    pub font_family: FontFamily,
    pub custom_font_family: String,
    #[serde(default)]
    pub cjk_font_family: String,
    pub font_size: i64,
    /// CSS-compatible weight requested for regular terminal text.
    #[serde(default = "default_terminal_font_weight")]
    pub font_weight: i64,
    // Terminal ligatures stay opt-in so existing monospace rendering remains stable.
    #[serde(default)]
    pub font_ligatures: bool,
    #[serde(default = "default_terminal_character_spacing")]
    pub character_spacing: f64,
    pub line_height: f64,
    #[serde(default = "default_terminal_padding_horizontal")]
    pub padding_horizontal: i64,
    #[serde(default = "default_terminal_padding_vertical")]
    pub padding_vertical: i64,
    pub cursor_style: CursorStyle,
    pub cursor_blink: bool,
    #[serde(default)]
    pub cursor_trail: CursorTrailSettings,
    pub scrollback: i64,
    #[serde(default = "default_terminal_smooth_scroll")]
    pub smooth_scroll: bool,
    /// Subtle OLED bloom and warm halation on bright and vivid terminal glyphs.
    #[serde(default)]
    pub optical_bloom: bool,
    /// Retro CRT tube post-processing (curvature, scanlines, edge convergence, power-off collapse).
    #[serde(default)]
    pub crt_effect: bool,
    /// Visual feedback style shown when a terminal rings the bell (`\x07`).
    #[serde(default)]
    pub bell_style: TerminalBellStyle,
    pub renderer: RendererType,
    pub terminal_encoding: TerminalEncoding,
    // Legacy terminal applications disagree on the bytes produced by these physical keys.
    #[serde(default)]
    pub backspace_sequence: TerminalBackspaceSequence,
    #[serde(default)]
    pub delete_sequence: TerminalDeleteSequence,
    pub adaptive_renderer: AdaptiveRendererMode,
    // Keep the legacy serialized field name so existing settings continue to load.
    pub show_fps_overlay: bool,
    // This controls transient tab chrome without changing terminal polling or session ownership.
    #[serde(default = "default_highlight_tab_on_new_output")]
    pub highlight_tab_on_new_output: bool,
    pub paste_protection: bool,
    pub smart_copy: bool,
    pub osc52_clipboard: bool,
    // Clipboard reads expose local data to remote programs, so legacy settings default to denied.
    #[serde(default)]
    pub osc52_clipboard_read: bool,
    #[serde(default)]
    pub osc_notifications: bool,
    #[serde(default)]
    pub osc_png_read: bool,
    #[serde(default)]
    pub osc_png_write: bool,
    #[serde(default)]
    pub local_resume: bool,
    pub copy_on_select: bool,
    pub middle_click_paste: bool,
    // Right-click paste stays opt-in because right click normally opens the
    // terminal context menu and can be reported to mouse-aware applications.
    #[serde(default)]
    pub right_click_paste: bool,
    // Older profiles with rightClickPaste enabled must keep overriding mouse reports.
    #[serde(default)]
    pub right_click_paste_respects_mouse_tracking: bool,
    #[serde(default = "default_open_links_with_modifier")]
    pub open_links_with_modifier: bool,
    #[serde(default = "default_detect_file_paths_as_links")]
    pub detect_file_paths_as_links: bool,
    #[serde(default = "default_timestamp_hover")]
    pub timestamp_hover: bool,
    #[serde(default)]
    pub timestamp_precision: TerminalTimestampPrecision,
    // Existing installations keep the protective prompt until the user opts out.
    #[serde(default = "default_confirm_before_closing_ssh")]
    pub confirm_before_closing_ssh: bool,
    #[serde(default = "default_application_mouse_first")]
    pub application_mouse_first: bool,
    pub selection_requires_shift: bool,
    // Keep the legacy JSON key so local and cloud-synced settings remain compatible.
    #[serde(default, rename = "freeTypeCursorPositioning")]
    pub free_type_mode: bool,
    pub autosuggest: TerminalAutosuggestSettings,
    pub command_bar: TerminalCommandBarSettings,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub broadcast_groups: Vec<TerminalBroadcastGroup>,
    #[serde(default)]
    pub session_log: TerminalSessionLogSettings,
    #[serde(default)]
    pub triggers: TerminalTriggerSettings,
    #[serde(default)]
    pub remote_shell_integration_mode: RemoteShellIntegrationMode,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub remote_shell_integration_deferred: std::collections::BTreeMap<String, u32>,
    pub command_marks: TerminalCommandMarksSettings,
    pub background_enabled: bool,
    pub background_image: Option<String>,
    pub background_opacity: f64,
    pub background_blur: i64,
    pub background_fit: BackgroundFit,
    #[serde(default)]
    pub background_alignment: BackgroundAlignment,
    #[serde(default)]
    pub background_effect: Option<GeneratedBackgroundSettings>,
    #[serde(default)]
    pub background_readability: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_surface_opacity: Option<f32>,
    #[serde(default)]
    pub background_pause_on_input: bool,
    #[serde(default)]
    pub background_parallax: bool,
    #[serde(default)]
    pub background_camera: Option<BackgroundCameraSettings>,
    #[serde(default)]
    pub background_day_cycle: bool,
    #[serde(default)]
    pub system_backgrounds: SystemBackgroundSettings,
    #[serde(default)]
    pub background_max_width: Option<u32>,
    #[serde(default)]
    pub background_max_height: Option<u32>,
    #[serde(default)]
    pub background_max_fps: Option<u32>,
    #[serde(default)]
    pub background_scope: BackgroundScope,
    pub background_enabled_tabs: Vec<String>,
    // Semantic coloring supplements only terminal cells without explicit ANSI styling.
    #[serde(default = "default_terminal_semantic_coloring")]
    pub semantic_coloring: bool,
    #[serde(default)]
    pub selection_highlighting: bool,
    #[serde(default)]
    pub semantic_scheme: TerminalSemanticScheme,
    #[serde(default)]
    pub semantic_custom_scheme: Option<String>,
    #[serde(default)]
    pub custom_semantic_schemes: Vec<SemanticSchemeDocument>,
    pub highlight_rules: Vec<HighlightRule>,
    #[serde(default)]
    pub highlight_rule_sets: Vec<HighlightRuleSet>,
    #[serde(default)]
    pub default_highlight_rule_set: Option<String>,
    pub in_band_transfer: InBandTransferSettings,
    #[serde(default)]
    pub terminal_drop_fallback: TerminalDropFallback,
    #[serde(default)]
    pub xmodem_block_size: XmodemBlockSize,
    #[serde(default)]
    pub kermit: KermitTransferSettings,
    pub graphics: TerminalGraphicsSettings,
    pub unicode: TerminalUnicodeSettings,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

pub const DEFAULT_TERMINAL_BACKGROUND_OPACITY: f64 = 0.15;
pub const MIN_TERMINAL_BACKGROUND_OPACITY: f64 = 0.03;
pub const MAX_TERMINAL_BACKGROUND_OPACITY: f64 = 1.0;
pub const DEFAULT_TERMINAL_FONT_WEIGHT: i64 = 400;
pub const MIN_TERMINAL_FONT_WEIGHT: i64 = 100;
pub const MAX_TERMINAL_FONT_WEIGHT: i64 = 900;
pub const DEFAULT_TERMINAL_CHARACTER_SPACING: f64 = 1.0;
pub const MIN_TERMINAL_CHARACTER_SPACING: f64 = 0.8;
pub const MAX_TERMINAL_CHARACTER_SPACING: f64 = 2.0;
/// `characterSpacing == 1.0` renders at 93% of the font's raw `m` advance width.
pub const TERMINAL_CHARACTER_SPACING_BASELINE_SCALE: f64 = 0.93;
pub const DEFAULT_TERMINAL_LINE_HEIGHT: f64 = 0.9;
pub const MIN_TERMINAL_LINE_HEIGHT: f64 = 0.7;
pub const MAX_TERMINAL_LINE_HEIGHT: f64 = 3.0;
pub const DEFAULT_TERMINAL_PADDING_HORIZONTAL: i64 = 1;
pub const DEFAULT_TERMINAL_PADDING_VERTICAL: i64 = 1;
pub const MAX_TERMINAL_PADDING: i64 = 64;
pub const MAX_CUSTOM_SEMANTIC_SCHEMES: usize = 32;

const fn default_terminal_font_weight() -> i64 {
    DEFAULT_TERMINAL_FONT_WEIGHT
}

const fn default_terminal_character_spacing() -> f64 {
    DEFAULT_TERMINAL_CHARACTER_SPACING
}

const fn default_terminal_padding_horizontal() -> i64 {
    DEFAULT_TERMINAL_PADDING_HORIZONTAL
}

const fn default_terminal_padding_vertical() -> i64 {
    DEFAULT_TERMINAL_PADDING_VERTICAL
}

impl TerminalSettings {
    pub fn right_click_action(&self) -> TerminalRightClickAction {
        use TerminalRightClickAction::*;
        match (
            self.right_click_paste,
            self.right_click_paste_respects_mouse_tracking,
        ) {
            (false, _) => Menu,
            (true, true) => PasteWithoutMouseTracking,
            (true, false) => PasteAlways,
        }
    }

    pub fn set_right_click_action(&mut self, action: TerminalRightClickAction) {
        self.right_click_paste = action != TerminalRightClickAction::Menu;
        self.right_click_paste_respects_mouse_tracking =
            action == TerminalRightClickAction::PasteWithoutMouseTracking;
    }

    pub fn active_custom_semantic_scheme(&self) -> Option<&SemanticSchemeDocument> {
        let active_id = self.semantic_custom_scheme.as_deref()?;
        self.custom_semantic_schemes
            .iter()
            .find(|scheme| scheme.id == active_id)
    }

    pub fn highlight_rule_set(&self, id: &str) -> Option<&HighlightRuleSet> {
        self.highlight_rule_sets
            .iter()
            .find(|rule_set| rule_set.id == id)
    }

    pub fn effective_highlight_rules(&self) -> &[HighlightRule] {
        self.default_highlight_rule_set
            .as_deref()
            .and_then(|id| self.highlight_rule_set(id))
            .map(|rule_set| rule_set.rules.as_slice())
            .unwrap_or(&self.highlight_rules)
    }

    pub fn effective_highlight_rules_mut(&mut self) -> &mut Vec<HighlightRule> {
        let selected = self.default_highlight_rule_set.clone();
        if let Some(id) = selected
            && let Some(index) = self
                .highlight_rule_sets
                .iter()
                .position(|rule_set| rule_set.id == id)
        {
            return &mut self.highlight_rule_sets[index].rules;
        }
        &mut self.highlight_rules
    }

    pub fn default_highlight_rule_set_name(&self) -> Option<&str> {
        self.default_highlight_rule_set
            .as_deref()
            .and_then(|id| self.highlight_rule_set(id))
            .map(|rule_set| rule_set.name.as_str())
    }

    /// Converts the font-natural terminal multiplier into an em-based line height for IDE inheritance.
    pub fn resolved_ide_line_height(&self) -> f64 {
        (self.line_height * self.font_family.reference_natural_line_height_ratio()).clamp(0.8, 3.0)
    }
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self {
            theme: DEFAULT_COLOR_THEME.to_string(),
            system_themes: SystemThemeSettings::default(),
            font_family: FontFamily::Jetbrains,
            custom_font_family: String::new(),
            cjk_font_family: String::new(),
            font_size: 14,
            font_weight: DEFAULT_TERMINAL_FONT_WEIGHT,
            font_ligatures: false,
            character_spacing: DEFAULT_TERMINAL_CHARACTER_SPACING,
            line_height: DEFAULT_TERMINAL_LINE_HEIGHT,
            padding_horizontal: DEFAULT_TERMINAL_PADDING_HORIZONTAL,
            padding_vertical: DEFAULT_TERMINAL_PADDING_VERTICAL,
            cursor_style: CursorStyle::Block,
            cursor_blink: true,
            cursor_trail: CursorTrailSettings::default(),
            scrollback: DEFAULT_TERMINAL_SCROLLBACK,
            smooth_scroll: true,
            optical_bloom: false,
            crt_effect: false,
            bell_style: TerminalBellStyle::default(),
            renderer: RendererType::default(),
            terminal_encoding: TerminalEncoding::Utf8,
            backspace_sequence: TerminalBackspaceSequence::default(),
            delete_sequence: TerminalDeleteSequence::default(),
            adaptive_renderer: AdaptiveRendererMode::Auto,
            show_fps_overlay: false,
            highlight_tab_on_new_output: true,
            paste_protection: true,
            smart_copy: true,
            osc52_clipboard: true,
            osc52_clipboard_read: false,
            osc_notifications: false,
            osc_png_read: false,
            osc_png_write: false,
            local_resume: false,
            copy_on_select: false,
            middle_click_paste: false,
            right_click_paste: false,
            right_click_paste_respects_mouse_tracking: false,
            open_links_with_modifier: true,
            detect_file_paths_as_links: true,
            timestamp_hover: true,
            timestamp_precision: TerminalTimestampPrecision::Milliseconds,
            confirm_before_closing_ssh: true,
            application_mouse_first: default_application_mouse_first(),
            selection_requires_shift: false,
            free_type_mode: false,
            autosuggest: TerminalAutosuggestSettings::default(),
            command_bar: TerminalCommandBarSettings::default(),
            broadcast_groups: Vec::new(),
            session_log: TerminalSessionLogSettings::default(),
            triggers: TerminalTriggerSettings::default(),
            remote_shell_integration_mode: RemoteShellIntegrationMode::Ask,
            remote_shell_integration_deferred: Default::default(),
            command_marks: TerminalCommandMarksSettings::default(),
            background_enabled: true,
            background_image: None,
            background_opacity: DEFAULT_TERMINAL_BACKGROUND_OPACITY,
            background_blur: 0,
            background_fit: BackgroundFit::Cover,
            background_alignment: BackgroundAlignment::default(),
            background_effect: None,
            background_readability: 0.0,
            background_surface_opacity: None,
            background_pause_on_input: false,
            background_parallax: false,
            background_camera: None,
            background_day_cycle: false,
            system_backgrounds: SystemBackgroundSettings::default(),
            background_max_width: None,
            background_max_height: None,
            background_max_fps: None,
            background_scope: BackgroundScope::Content,
            background_enabled_tabs: vec!["terminal".to_string(), "local_terminal".to_string()],
            semantic_coloring: false,
            selection_highlighting: false,
            semantic_scheme: TerminalSemanticScheme::default(),
            semantic_custom_scheme: None,
            custom_semantic_schemes: Vec::new(),
            highlight_rules: Vec::new(),
            highlight_rule_sets: Vec::new(),
            default_highlight_rule_set: None,
            in_band_transfer: InBandTransferSettings::default(),
            terminal_drop_fallback: TerminalDropFallback::default(),
            xmodem_block_size: XmodemBlockSize::default(),
            kermit: KermitTransferSettings::default(),
            graphics: TerminalGraphicsSettings::default(),
            unicode: TerminalUnicodeSettings::default(),
            extra: ExtraFields::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_workspace_restore_defaults_to_layout_only_and_round_trips_modes() {
        use StartupWorkspaceRestoreMode::*;

        let mut general = serde_json::to_value(GeneralSettings::default()).unwrap();
        assert_eq!(
            general
                .as_object_mut()
                .unwrap()
                .remove("startupWorkspaceRestore"),
            Some(json!("layout_only"))
        );
        let defaults: GeneralSettings = serde_json::from_value(general).unwrap();
        assert_eq!(defaults.startup_workspace_restore, LayoutOnly);
        for (value, mode) in [
            ("off", Off),
            ("layout_only", LayoutOnly),
            ("restore_and_reconnect", RestoreAndReconnect),
        ] {
            let settings = crate::sanitize_settings_value(json!({
                "general": { "startupWorkspaceRestore": value }
            }))
            .unwrap()
            .settings;
            assert_eq!(settings.general.startup_workspace_restore, mode);
            assert_eq!(
                settings.to_value()["general"]["startupWorkspaceRestore"],
                value
            );
        }
    }

    #[test]
    fn general_offline_mode_defaults_off_and_preserves_explicit_opt_in() {
        let mut general = serde_json::to_value(GeneralSettings::default()).unwrap();
        assert_eq!(
            general.as_object_mut().unwrap().remove("offlineMode"),
            Some(false.into())
        );
        assert!(
            !serde_json::from_value::<GeneralSettings>(general)
                .unwrap()
                .offline_mode
        );

        let settings = crate::sanitize_settings_value(serde_json::json!({
            "general": { "offlineMode": true }
        }))
        .unwrap()
        .settings;
        assert!(settings.general.offline_mode);
        assert_eq!(settings.to_value()["general"]["offlineMode"], true);
    }

    #[test]
    fn missing_terminal_fields_preserve_legacy_and_safe_defaults() {
        let defaults: [(&str, bool, fn(&TerminalSettings) -> bool); 16] = [
            ("applicationMouseFirst", true, |settings| {
                settings.application_mouse_first
            }),
            ("smoothScroll", true, |settings| settings.smooth_scroll),
            ("osc52ClipboardRead", false, |settings| {
                settings.osc52_clipboard_read
            }),
            ("oscNotifications", false, |settings| {
                settings.osc_notifications
            }),
            ("oscPngRead", false, |settings| settings.osc_png_read),
            ("oscPngWrite", false, |settings| settings.osc_png_write),
            ("localResume", false, |settings| settings.local_resume),
            ("confirmBeforeClosingSsh", true, |settings| {
                settings.confirm_before_closing_ssh
            }),
            ("openLinksWithModifier", true, |settings| {
                settings.open_links_with_modifier
            }),
            ("detectFilePathsAsLinks", true, |settings| {
                settings.detect_file_paths_as_links
            }),
            ("highlightTabOnNewOutput", true, |settings| {
                settings.highlight_tab_on_new_output
            }),
            ("freeTypeCursorPositioning", false, |settings| {
                settings.free_type_mode
            }),
            ("fontLigatures", false, |settings| settings.font_ligatures),
            ("rightClickPaste", false, |settings| {
                settings.right_click_paste
            }),
            ("semanticColoring", false, |settings| {
                settings.semantic_coloring
            }),
            ("selectionHighlighting", false, |settings| {
                settings.selection_highlighting
            }),
        ];

        let mut fresh = TerminalSettings::default();
        assert!(fresh.application_mouse_first);
        fresh.application_mouse_first = false;
        let mut value = serde_json::to_value(fresh).expect("settings value");
        assert_eq!(value["applicationMouseFirst"], false);
        let personal: TerminalSettings = serde_json::from_value(value.clone()).unwrap();
        assert!(!personal.application_mouse_first);
        for field in [
            "sessionLog",
            "triggers",
            "broadcastGroups",
            "backgroundScope",
            "backspaceSequence",
            "deleteSequence",
            "remoteShellIntegrationMode",
            "terminalDropFallback",
            "xmodemBlockSize",
            "semanticScheme",
        ] {
            value.as_object_mut().unwrap().remove(field);
        }

        for (field, _, _) in defaults {
            value.as_object_mut().unwrap().remove(field);
        }
        for field in [
            "currentDirectoryAwareness",
            "projectTasks",
            "quickBarEnabled",
            "sshLatency",
            "sshLatencyIntervalSecs",
        ] {
            value["commandBar"].as_object_mut().unwrap().remove(field);
        }

        value["autosuggest"]
            .as_object_mut()
            .unwrap()
            .remove("enabled");
        value["unicode"]
            .as_object_mut()
            .unwrap()
            .remove("widthMode");
        let settings: TerminalSettings = serde_json::from_value(value).expect("terminal settings");

        for (field, expected, read) in defaults {
            assert_eq!(read(&settings), expected, "legacy {field} default");
        }
        assert_eq!(settings.semantic_scheme, TerminalSemanticScheme::Balanced);
        assert_eq!(
            settings.unicode.width_mode,
            TerminalUnicodeWidthMode::Codepoint
        );
        assert!(settings.command_bar.show_command_sender);
        assert!(settings.command_bar.current_directory_awareness);
        assert!(settings.command_bar.project_tasks);
        assert!(settings.command_bar.ssh_latency);
        assert_eq!(settings.command_bar.ssh_latency_interval_secs, 10);
        let mut saved_command_bar = serde_json::to_value(&settings.command_bar).unwrap();
        saved_command_bar["sshLatency"] = serde_json::json!(false);
        saved_command_bar["showCommandSender"] = serde_json::json!(false);
        let disabled_latency: TerminalCommandBarSettings =
            serde_json::from_value(saved_command_bar).unwrap();
        assert!(!disabled_latency.ssh_latency);
        assert!(!disabled_latency.show_command_sender);
        assert!(!settings.command_bar.quick_bar_enabled);
        assert_eq!(settings.command_bar.quick_bar_category, None);
        assert!(settings.autosuggest.enabled);
        let disabled: TerminalAutosuggestSettings =
            serde_json::from_str(r#"{"enabled":false,"localShellHistory":true}"#).unwrap();
        assert!(!disabled.enabled);
        assert!(!disabled.save_history);
        assert_eq!(disabled.history_retention_days, 90);
        assert_eq!(settings.background_scope, BackgroundScope::Content);
        assert_eq!(
            settings.backspace_sequence,
            TerminalBackspaceSequence::Delete
        );
        assert_eq!(settings.delete_sequence, TerminalDeleteSequence::Csi3Tilde);
        assert_eq!(
            settings.remote_shell_integration_mode,
            RemoteShellIntegrationMode::Ask
        );
        assert!(!settings.triggers.explicit_shell_enabled);
        assert_eq!(settings.terminal_drop_fallback, TerminalDropFallback::Off);
        assert_eq!(settings.xmodem_block_size, XmodemBlockSize::Bytes128);
        assert!(settings.broadcast_groups.is_empty());
        assert!(!settings.session_log.automatic);
        assert!(!settings.session_log.include_control_sequences);
        assert_eq!(settings.session_log.retention_days, 30);
        assert_eq!(settings.session_log.max_file_size_mib, 100);
        assert_eq!(
            settings.session_log.file_name_template,
            "{date}_{time}_{protocol}_{session}.log"
        );
        assert_eq!(
            settings.session_log.content_template,
            "[{timestamp}] {text}"
        );
        assert_eq!(
            settings.session_log.file_mode,
            TerminalSessionLogFileMode::Unique
        );
        assert_eq!(
            settings.session_log.size_limit_policy,
            TerminalSessionLogSizeLimitPolicy::Stop
        );
        let rotated: TerminalSessionLogSettings =
            serde_json::from_str(r#"{"sizeLimitPolicy":"rotate"}"#).unwrap();
        assert_eq!(
            rotated.size_limit_policy,
            TerminalSessionLogSizeLimitPolicy::Rotate
        );
    }

    #[test]
    fn terminal_broadcast_groups_round_trip_stable_connection_ids() {
        let group_id = uuid::Uuid::parse_str("018f5d5e-7b6c-7ef0-a765-32109abcdef0").unwrap();
        let mut settings = TerminalSettings::default();
        settings.broadcast_groups.push(TerminalBroadcastGroup {
            id: group_id,
            name: "Production".to_string(),
            members: vec![TerminalBroadcastTargetRef {
                kind: TerminalBroadcastTargetKind::Ssh,
                saved_connection_id: "ssh-production-1".to_string(),
            }],
        });

        let value = serde_json::to_value(&settings).expect("serialize terminal settings");
        let restored: TerminalSettings =
            serde_json::from_value(value).expect("deserialize terminal settings");

        assert_eq!(restored.broadcast_groups, settings.broadcast_groups);
    }

    #[test]
    fn custom_semantic_schemes_round_trip_and_resolve_by_id() {
        let mut scheme = oxideterm_terminal_semantic::built_in_scheme_document(
            oxideterm_terminal_semantic::SemanticScheme::Balanced,
        );
        scheme.id = "custom:operations".to_string();
        scheme.name = "Operations".to_string();

        let mut settings = TerminalSettings::default();
        settings.semantic_custom_scheme = Some(scheme.id.clone());
        settings.custom_semantic_schemes.push(scheme.clone());
        let value = serde_json::to_value(settings).unwrap();
        let decoded: TerminalSettings = serde_json::from_value(value).unwrap();

        assert_eq!(decoded.active_custom_semantic_scheme(), Some(&scheme));
    }

    #[test]
    fn selected_highlight_rule_set_replaces_global_base_rules() {
        let mut settings = TerminalSettings::default();
        settings.highlight_rules.push(HighlightRule {
            id: "base".to_string(),
            ..HighlightRule::default()
        });
        settings.highlight_rule_sets.push(HighlightRuleSet {
            id: "operations".to_string(),
            name: "Operations".to_string(),
            rules: vec![HighlightRule {
                id: "override".to_string(),
                ..HighlightRule::default()
            }],
        });

        assert_eq!(settings.effective_highlight_rules()[0].id, "base");
        settings.default_highlight_rule_set = Some("operations".to_string());
        assert_eq!(settings.effective_highlight_rules()[0].id, "override");
        settings.effective_highlight_rules_mut()[0].label = "edited".to_string();
        assert_eq!(settings.highlight_rule_sets[0].rules[0].label, "edited");
    }

    #[test]
    fn terminal_settings_preserve_explicit_values_and_legacy_wire_names() {
        let mut settings = TerminalSettings::default();
        settings.semantic_scheme = TerminalSemanticScheme::Conservative;
        assert!(!settings.command_marks.auto_detect_command_boundaries);
        settings.command_marks.auto_detect_command_boundaries = true;
        settings.selection_highlighting = true;
        settings.free_type_mode = true;
        settings.backspace_sequence = TerminalBackspaceSequence::ControlH;
        settings.delete_sequence = TerminalDeleteSequence::Delete;
        settings.set_right_click_action(TerminalRightClickAction::PasteWithoutMouseTracking);

        let value = serde_json::to_value(settings).expect("serialize terminal settings");

        assert_eq!(value["semanticScheme"], serde_json::json!("conservative"));
        assert_eq!(value["backspaceSequence"], serde_json::json!("controlH"));
        assert_eq!(value["deleteSequence"], serde_json::json!("delete"));
        assert_eq!(value["selectionHighlighting"], serde_json::json!(true));
        assert_eq!(value["freeTypeCursorPositioning"], serde_json::json!(true));
        assert!(value.get("freeTypeMode").is_none());
        assert_eq!(value["rightClickPaste"], true);
        assert_eq!(value["rightClickPasteRespectsMouseTracking"], true);
        assert_eq!(value["commandMarks"]["autoDetectCommandBoundaries"], true);
        let mut legacy = value.clone();
        legacy["commandMarks"]
            .as_object_mut()
            .unwrap()
            .remove("autoDetectCommandBoundaries");
        legacy
            .as_object_mut()
            .unwrap()
            .remove("rightClickPasteRespectsMouseTracking");
        let legacy: TerminalSettings = serde_json::from_value(legacy).unwrap();
        assert!(!legacy.command_marks.auto_detect_command_boundaries);
        assert_eq!(
            legacy.right_click_action(),
            TerminalRightClickAction::PasteAlways
        );
        let restored: TerminalSettings = serde_json::from_value(value).unwrap();
        assert!(restored.command_marks.auto_detect_command_boundaries);
        assert_eq!(
            restored.right_click_action(),
            TerminalRightClickAction::PasteWithoutMouseTracking
        );
        assert!(restored.selection_highlighting);
        assert!(restored.free_type_mode);
        assert_eq!(
            restored.backspace_sequence,
            TerminalBackspaceSequence::ControlH
        );
        assert_eq!(restored.delete_sequence, TerminalDeleteSequence::Delete);
    }
}
