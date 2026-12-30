use std::{borrow::Cow, collections::HashMap, env, path::PathBuf, sync::Arc, thread::JoinHandle};

use anyhow::{Context, Result};
use crossbeam_channel::{Receiver, Sender, unbounded};
use oxideterm_modem_transfer::{ModemTransfer, ModemTransferRequest};
use oxideterm_pty::tty::{self, Shell};
use oxideterm_terminal_encoding::TerminalInputEncoder;
use oxideterm_terminal_engine::{
    event::{Event as AlacEvent, EventListener, OnResize},
    grid::{Dimensions, Scroll},
    screen::{Config, Osc52, Term},
    sync::FairMutex,
};
use oxideterm_terminal_graphics::TerminalGraphicsEvent;

mod activity;
mod backpressure;
mod history;
#[cfg(test)]
mod logical_context;
pub use history::{
    TerminalHistoryCapture, TerminalHistoryError, TerminalHistoryRow, TerminalHistoryStamp,
};
pub mod command_completion;
mod editor_integration;
mod integration_scripts;
mod local_command;
mod local_graphics_event_loop;
mod local_shell;
mod local_shell_integration;
mod output;
mod privilege_prompt;
pub mod resume;
pub use output::OutputCapture;
pub mod login;
mod process;
mod process_lifecycle;
#[cfg(unix)]
pub use process_lifecycle::finish_local_pty_closes;
mod recording_output;
#[cfg(test)]
#[path = "../tests/support/recording.rs"]
mod recording_test_support;
mod remote_shell_integration;
mod search;
mod selection;
mod session;
mod shell_channel;
mod shell_completion;
pub use shell_channel::{ShellChannel, ShellChannelAcquisition};
mod shell_integration;
mod tmux;

pub use tmux::{
    TmuxAction, TmuxReplyTarget, TmuxSeparator, TmuxSeparatorDirection, TmuxSessionInfo,
    TmuxUiState, TmuxWindowInfo,
};

pub use activity::TerminalActivityReceiver;
pub use editor_integration::{
    EMACS_FREE_TYPE_INTEGRATION_SOURCE, TerminalEditorApplication, TerminalEditorCapabilities,
    TerminalEditorClipboardEvent, TerminalEditorClipboardOperation, TerminalEditorIntegrationEvent,
    TerminalEditorMode, TerminalEditorSelection, VIM_FREE_TYPE_INTEGRATION_SOURCE,
};
pub use local_command::{
    LocalCommandFailure, PRE_CONNECT_COMMAND_MAX_BYTES, PRE_CONNECT_COMMAND_TIMEOUT,
    normalize_pre_connect_command, pre_connect_failure_message, run_pre_connect_command_async,
    run_pre_connect_command_cancellable,
};
pub use local_shell::{
    LocalCommand, LocalPtyConfig, ShellInfo, default_shell, is_shell_executable, scan_shells,
    scan_shells_fast,
};
pub use local_shell_integration::TerminalCwdIntegrationLaunchState;
pub use oxideterm_modem_transfer::{
    DetectedModemProtocol, ModemTransferDirection,
    ModemTransferRequest as TerminalModemTransferRequest,
};
pub use oxideterm_terminal_emulator::logical_viewport::{
    LogicalDisplayRow, LogicalPhysicalSegment, LogicalRowKind, LogicalViewport,
    LogicalViewportAnchor, LogicalViewportRequest, MAX_LOGICAL_CHAIN_SEGMENTS,
    MAX_LOGICAL_VIEWPORT_SEGMENTS, capture_logical_viewport_from_term,
};
pub use oxideterm_terminal_emulator::{
    GraphicsOptions, KittyFileTransmissionControl, KittyFileTransmissionPrompt, TerminalAttrs,
    TerminalCell, TerminalColor, TerminalCursorShape, TerminalImageAnimationState,
    TerminalImageData, TerminalImageFrame, TerminalImageId, TerminalImageProtocol,
    TerminalImageSnapshot, TerminalLogicalContext, TerminalLogicalContextRow,
    TerminalLogicalMember, TerminalRow, TerminalSearchMatch, TerminalSearchRange, TerminalSnapshot,
    TerminalStyleOrigin, TerminalUnderlineStyle,
};
pub use oxideterm_terminal_emulator::{
    GridTextExtractMode, GridTextExtractRequest, GridTextExtractResult, TerminalRetainedBounds,
};
use oxideterm_terminal_emulator::{extract_grid_text_from_term, retained_grid_bounds_from_term};
pub use oxideterm_terminal_encoding::command_sender::{
    TerminalSenderFrame, TerminalSenderInputMode, TerminalSenderPacing, TerminalSenderPlan,
    TerminalSenderPlanError, build_terminal_sender_plan,
};
pub use oxideterm_terminal_encoding::{
    EncodingHint, EncodingMismatchDetector, TERMINAL_ENCODINGS, TerminalEncoding,
    TerminalInputEncoder as RawTerminalInputEncoder, TerminalOutputDecoder,
};
pub use oxideterm_terminal_engine::clipboard as mime_clipboard;
pub use oxideterm_terminal_engine::screen::{
    ClipboardType, TERMINAL_EMULATION_MODES, TermMode, TerminalEmulationMode, UnicodeWidthPolicy,
};
pub use oxideterm_terminal_engine::signals;
pub use oxideterm_terminal_graphics::GraphicsLimits;
pub use oxideterm_trzsz::{TrzszTransferDirection, TrzszTransferPolicy, TrzszTransferSelection};
pub use privilege_prompt::{
    TerminalPrivilegePrompt, TerminalPrivilegePromptEvent, detect_terminal_privilege_prompt,
};
pub use process::{TerminalLifecycle, TerminalProcessInfo, TerminalProcessProbe};
pub use remote_shell_integration::{
    REMOTE_SHELL_INTEGRATION_RELATIVE_DIR, REMOTE_SHELL_INTEGRATION_VERSION,
    RemoteShellIntegrationError, RemoteShellIntegrationState, RemoteShellIntegrationStatus,
    RemoteShellKind, inspect_remote_shell_integration, install_remote_shell_integration,
    remove_remote_shell_integration,
};
pub use search::{
    TerminalFindContextRow, TerminalFindResult, TerminalSearchOptions, TerminalSearchQuery,
    TerminalSearchResult, TerminalSearchSource,
};
pub use selection::TerminalSelectionRange;
// Re-exported so UI layers can hold the scan adapter without depending on
// oxideterm-ble directly alongside oxideterm-terminal.
pub use oxideterm_ble::BleAdapterGuard;
pub use session::{
    BLE_GATT_PROPERTY_INDICATE, BLE_GATT_PROPERTY_NOTIFY, BLE_GATT_PROPERTY_READ,
    BLE_GATT_PROPERTY_WRITE, BLE_GATT_PROPERTY_WRITE_WITHOUT_RESPONSE, FoldAccess, InProcessInput,
    InProcessOutput, InProcessTerminalHandle, InProcessTerminalSession,
};
pub use session::{
    BleConnectionStatus, BleGattCharacteristicInfo, BleGattError, BleGattHandle,
    BleGattServiceInfo, BleResolveError, BleResolveStage, BleResolvedLink, BleSessionConfig,
    CheckedSerialConfig, DockerExecSessionConfig, EtConnectionStatus, EtTerminalConfig,
    EtTerminalSession, EtTerminalStatus, EtTunnelStatus, MoshConnectionStatus,
    MoshPredictionDisplay, MoshTerminalConfig, ObservedInputOutcome, SerialControlLine,
    SerialControlState, SerialDisplayMode, SerialError, SerialErrorCode, SerialFlowControl,
    SerialLineEnding, SerialParity, SerialPortInfo, SerialRuntimeOptions, SerialSendMode,
    SerialSessionConfig, SshPtySession, SshSessionConfig, SshShellReadiness, TelnetControlCommand,
    TelnetLineEndings, TelnetLoginCredentials, TelnetSessionConfig, TerminalDrainBudget,
    TerminalDrainReport, TerminalMagicKind, TerminalOutputProcessor, TerminalResize,
    TerminalSession, TerminalSessionBackend, TerminalSessionKind, TerminalSessionStatus,
    ble_device_reservation_label, ble_inspect_discovered_device, ble_resolve_profile_to_session,
    serial_list_ports,
};
pub use shell_completion::{
    LocalShellHistoryFile, TerminalShellParseResult, TerminalShellToken,
    escape_terminal_path_for_shell, folded_score as folded_autosuggest_score,
    normalize_terminal_autosuggest_command, terminal_autosuggest_fuzzy_score,
    tokenize_terminal_command_line,
};
pub use shell_integration::{
    CommandGrid, CommandSubmission, ShellIntegrationEvent, ShellIntegrationEventKind,
    ShellIntegrationLifecycleState, ShellIntegrationSource, ShellIntegrationStatus,
    TerminalCommandMark, TerminalCommandMarkClosedBy, TerminalCommandMarkConfidence,
    TerminalCommandMarkDetectionSource, TerminalCommandMarkEvent, TerminalCommandPosition,
};

pub use oxideterm_terminal_emulator::TerminalPalette;
pub use oxideterm_terminal_emulator::terminal_image_data_bytes;
use oxideterm_terminal_emulator::{
    TerminalGraphicsState, TerminalSize,
    convert::{
        blank_snapshot_row, default_terminal_cell, incremental_snapshot_from_term,
        scroll_snapshot_from_term, snapshot_from_term, snapshot_from_term_with_display_offset,
    },
    palette::color_for_alacritty_request,
    size::window_size,
};

use local_graphics_event_loop::{
    LocalGraphicsEventLoop, LocalGraphicsMsg, LocalGraphicsNotifier,
    backlog::{OutputReceiver, ReadReports, graphics_bytes, output_channel},
};
use local_shell::shell_args_for_profile;
use local_shell_integration::{LocalShellIntegration, prepare_local_shell_launch};
use oxideterm_terminal_emulator::search::append_grid_line_text;
#[cfg(test)]
use oxideterm_terminal_emulator::search::search_logical_line_matches;
pub(crate) use oxideterm_terminal_emulator::search::search_matches_from_term;
#[cfg(test)]
use oxideterm_terminal_engine::graphics::graphics_cursor_from_term;
use process::{ProcessState, TerminalSignal, signal_process_group};
use process_lifecycle::LocalPtyProcessTree;

fn desktop_graphics_state() -> TerminalGraphicsState {
    TerminalGraphicsState::with_error_reporter(
        |error| tracing::debug!(%error, "terminal graphics protocol error"),
    )
}

fn interactive_terminal_config(scrollback_lines: usize) -> Config {
    let mut config = Config::default();
    config.scrolling_history = scrollback_lines;
    config.kitty_keyboard = true;
    config.program_version = Some(oxideterm_environment::app_version());
    // Parse OSC 52 queries for interactive sessions; the GPUI permission gate decides whether
    // local clipboard contents are returned to the requesting process.
    config.osc52 = Osc52::CopyPaste;
    config
}

// Local PTY pieces stay included in this module so crate-private terminal
// state and the public `oxideterm_terminal` API remain unchanged while the
// previous monolithic lib.rs is split by responsibility.
include!("local/events.rs");
include!("local/env.rs");
include!("local/pty.rs");
include!("local/controls.rs");
#[cfg(test)]
include!("local/tests.rs");
