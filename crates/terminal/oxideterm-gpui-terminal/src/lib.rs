mod app;
mod background_cache;
mod command_facts;
mod cursor_trail;
mod image_budget;
mod modem_worker;
mod privilege_prompt;
mod session_log;
mod session_log_prompt;
pub use oxideterm_gpui_terminal_view::activity;
pub mod terminal_ui;
mod terminal_view;
mod trzsz_worker;

#[cfg(feature = "bench")]
pub use app::TerminalPlaybackUpdateTimings;
pub use app::{
    BroadcastKey, DirectorySyncStatus, LinePasteBroadcast, LinePasteBroadcastFactory,
    RoutedInputBroadcaster, SharedTerminalSession, TerminalBroadcastInputKind,
    TerminalClipboardImage, TerminalContextAction, TerminalCursorAnchor,
    TerminalCwdShellIntegrationStatus, TerminalInputBroadcaster, TerminalInputInterceptor,
    TerminalInputInterceptorResult, TerminalKeybindings, TerminalPane, TerminalPaneEvent,
    TerminalPluginTextAction, TerminalSearchStatus, TerminalSerialAction, TerminalSerialStatus,
    TerminalShortcut, TerminalTelnetAction, TerminalWorkingDirectorySource,
};
pub use app::{TerminalRenderedImage, TerminalRowTimestamp, TerminalRowTimestampStore};
pub use background_cache::{
    BackgroundImageRenderCache, BackgroundImageTargetSize, background_display_target,
};
pub use command_facts::{
    LocalShellHistories, SharedTerminalCommandHistory, TerminalAiCommandRecord,
    TerminalAutosuggestCommandRecord, TerminalAutosuggestInputState, TerminalCommandFact,
    TerminalCommandFactStatus, TerminalHistoryStore, TerminalQuickCommandSuggestion,
};
pub use oxideterm_gpui_terminal_view::metrics::TerminalCjkLoader;
pub use oxideterm_gpui_terminal_view::theme::terminal_highlight_rules;
pub use oxideterm_gpui_terminal_view::{
    CommandMarkAnnotation, TerminalSearchAction, TerminalSearchBar, TerminalSheetCorners,
    TransientCommandHighlight,
};
pub use oxideterm_terminal::TerminalOutputProcessor;
pub use oxideterm_terminal_recording::{TerminalRecordingState, TerminalRecordingStatus};
mod cast_stream;
pub use cast_stream::{CastStep, CastStream};
pub use oxideterm_terminal_semantic::SemanticShellDialect;
pub use privilege_prompt::{
    PrivilegePromptConfidence, PrivilegePromptMatch, PrivilegePromptSnapshot,
    detect_custom_privilege_prompt, detect_privilege_prompt,
};
pub use session_log::{
    TerminalSessionLog, TerminalSessionLogContext, TerminalSessionLogOptions,
    TerminalSessionLogState, TerminalSessionLogStatus, prune_terminal_session_logs,
};
pub use session_log_prompt::{SessionLogDirectoryPrompt, prompt_session_log_directory};
pub use terminal_ui::{
    TerminalAutosuggestLabels, TerminalBackgroundFit, TerminalBackgroundPreferences,
    TerminalBellPolicy, TerminalBellStyle, TerminalCommandSelectionLabels,
    TerminalDropFallbackLabels, TerminalHighlightMatchScope, TerminalHighlightRenderMode,
    TerminalHighlightRule, TerminalHighlightRuleSetOverride, TerminalKittyFileTransmissionLabels,
    TerminalModemLabels, TerminalNotice, TerminalNoticeVariant, TerminalPasteLabels,
    TerminalPerformanceOverlayLabels, TerminalSemanticSchemeSource, TerminalSerialControlLabels,
    TerminalSessionLogLabels, TerminalTmuxLabels, TerminalToolbarActionSpec, TerminalTrzszLabels,
    TerminalUiPreferenceOverrides, TerminalUiPreferences, TerminalUiTheme,
    resolved_terminal_semantic_scheme, terminal_semantic_color, terminal_semantic_line_band,
    terminal_semantic_variant_color,
};
