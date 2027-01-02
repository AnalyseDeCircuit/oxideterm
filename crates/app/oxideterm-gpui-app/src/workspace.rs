mod acp_workspace;
mod actions;
use oxideterm_gpui_ai::background as ai_background_tasks;
mod ai_runtime_context;
use ai_views::AiWorkspaceViews;
use oxideterm_gpui_ai::state as ai_state;
mod ai_views;
mod app_lock;
pub(crate) use app_lock::visual as lock_screen_visual;
mod audit;
mod background_tasks;
mod browser_behavior;
mod cloud_sync;
mod command_palette;
mod connection_monitor;
mod delivery;
mod detached_tab_window;
mod discovery;
mod file_manager;
mod forwards;
mod graphics;
mod history_quit;
pub(crate) use history_quit::request_app_quit;
mod acp_plugins;
mod ide;
mod ime;
mod knowledge;
mod local_sessions;
mod local_shell_launcher;
mod local_terminal_background;
mod new_connection;
mod notification_center;
mod onboarding;
mod overlay;
mod pane_tree;
mod plugin_connections;
mod sqlite;
use oxideterm_gpui_plugins::plugin_entity;
mod plugin_discovery;
mod plugin_lifecycle;
mod plugin_manager;
use oxideterm_gpui_plugins::preview as plugin_preview;
mod plugin_toolbar;
mod plugin_ui;
mod public_mcp;
mod quick_commands;
mod remote_desktop;
use oxideterm_gpui_ssh_runtime::runtime as runtime_entity;
mod root {
    pub(super) mod background;
    pub(super) mod helpers;
    pub(super) mod host_tools;
    pub(super) mod init;
    pub(super) mod modal_owner;
    pub(super) mod modern_ui_prompt;
    pub(super) mod render;
    pub(super) mod runtime_settings;
    #[cfg(test)]
    pub(super) mod tests;
    pub(super) mod window_state;
}
mod disclosure_motion;
mod selectable_text;
mod selection_motion;
mod session_icons;
mod session_manager;
mod session_retention;
mod settings;
mod sftp;
mod sidebar;
mod ssh_tunnels;
mod standalone_connections;
mod tabs;
mod terminal_archive;
mod terminal_cast;
mod terminal_command_bar;
use oxideterm_gpui_command_sender as terminal_command_sender;
mod terminal_context_actions;
mod terminal_cwd;
mod terminal_entity;
mod terminal_git;
mod terminal_project;
mod terminal_triggers_runtime;
mod virtual_list;
mod window_intent;
mod window_registry;
mod window_shell;
mod workspace_layout;
mod zen_exit;

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet, VecDeque, hash_map::DefaultHasher},
    fs,
    hash::{Hash, Hasher},
    io,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use self::sidebar::{ContextSidebarPanel, ContextSidebarTool};
use anyhow::Result;
use gpui::{
    Animation, AnimationExt, AnyElement, AnyWindowHandle, App, Bounds, ClipboardItem, Context,
    CursorStyle, Entity, FocusHandle, Focusable, FontWeight, Image, IntoElement, KeyDownEvent,
    KeyUpEvent, ListAlignment, ListState, ModifiersChangedEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ObjectFit, ParentElement, PathPromptOptions, Pixels, Point,
    Render, Rgba, ScrollEvent, ScrollHandle, SharedString, Styled, StyledImage, Subscription, Task,
    TextLayout, Timer, UniformListScrollHandle, Window, anchored, canvas, deferred, div,
    prelude::*, px, relative, rgb, rgba, svg,
};
use oxideterm_connection_monitor::ConnectionPoolEntryState;
use oxideterm_connections::{
    ConnectionStore, ConnectionTerminalOptions, MoshIpFamily as SavedMoshIpFamily,
    MoshPredictionMode, MoshUdpPortSelection as SavedMoshUdpPortSelection, PrivilegeResponseMode,
    SaveConnectionWithSftpPolicy, SavedPrivilegeCredential, SshConfigSyncService,
};
use oxideterm_forwarding::{
    ForwardEventDeliverySender, ForwardStatus, ForwardingRegistry, SavedForwardStore,
};
use oxideterm_gpui_platform::{
    rendering::detect_graphics,
    screen_capture::apply_screen_capture_protection,
    vibrancy::{NativeVibrancyMode, VibrancySupport, apply_window_vibrancy},
    window_opacity::{apply_window_opacity, normalized_window_opacity},
};
use oxideterm_gpui_shell::{
    RailSide, ShellContent, ShellEnvironment, ShellFrameSlots, ShellHost, ShellRequest,
    WorkspaceRails, WorkspaceShell,
};
use oxideterm_gpui_terminal::{
    BackgroundImageRenderCache, PrivilegePromptMatch, SemanticShellDialect,
    SharedTerminalCommandHistory, SharedTerminalSession, TerminalBackgroundPreferences,
    TerminalBroadcastInputKind, TerminalContextAction, TerminalHighlightRule as UiHighlightRule,
    TerminalHighlightRuleSetOverride, TerminalHistoryStore, TerminalInputInterceptor,
    TerminalNotice, TerminalNoticeVariant, TerminalOutputProcessor, TerminalPane,
    TerminalPaneEvent, TerminalRecordingState, TerminalRecordingStatus, TerminalSearchStatus,
    TerminalSessionLogContext, TerminalSessionLogState, TerminalSessionLogStatus,
    TerminalUiPreferenceOverrides, TerminalUiPreferences, TerminalUiTheme,
    TerminalWorkingDirectorySource, prune_terminal_session_logs,
};
use oxideterm_gpui_ui::scroll::ScrollableElement;
use oxideterm_gpui_ui::{
    ConfirmDialogAction, ConfirmDialogVariant, ConfirmDialogView, checkbox,
    modal::{set_in_app_frosted_glass_state, set_tauri_backdrop_blur_allowed},
    text_input::TextInputView,
    toast::ToastVariant,
};
use oxideterm_i18n::{I18n, Locale};
use oxideterm_ide_fs::NodeAgentIdeFileSystem;
use oxideterm_notification_center::{
    ActivityView as WorkspaceActivityView, EventCategory as WorkspaceEventCategory,
    EventSeverity as WorkspaceEventSeverity, NotificationCenterState,
    NotificationEntry as WorkspaceNotificationEntry, NotificationKind as WorkspaceNotificationKind,
    NotificationScope as WorkspaceNotificationScope,
    NotificationSeverity as WorkspaceNotificationSeverity,
};
use oxideterm_plugin_host_api::runtime as plugin_runtime;
use oxideterm_plugin_registry as plugin_host;
use oxideterm_render_policy::{
    DetectedGraphics, EffectiveRenderPolicy, RenderProfile, compute_render_policy,
};
use oxideterm_session_adapter::{
    managed_key_resolver_from_store, reconnect_max_attempts_from_settings,
    reconnect_timing_from_settings, sftp_runtime_settings_from_settings,
    terminal_encoding_from_settings as session_terminal_encoding,
};
use oxideterm_settings::{
    BackgroundScope, FrostedGlassMode, GLOBAL_HIGHLIGHT_RULE_SET_ID, HighlightRule, Language,
    PersistedSettings, SettingsStore, background_images_directory, default_settings_path,
    ensure_bundled_background_image, list_background_images,
};
use oxideterm_sftp::{
    BackgroundTransferState, LazyProgressStore, ProgressStore, SftpTransferManager,
};
#[cfg(test)]
use oxideterm_ssh::ConnectionConsumer;
#[cfg(test)]
use oxideterm_ssh::DedicatedConnectionLease;
use oxideterm_ssh::{
    AuthMethod, ConnectionConsumerLease, ConnectionPoolConfig, ConnectionState,
    ConnectionTraceEvent, ConnectionTraceMode, ConnectionTracePlan, ConnectionTraceStage,
    ConnectionTraceStatus, ManagedKeyResolver, NodeId, NodeOrigin, NodeReadiness, NodeRouter,
    NodeRuntimeStore, NodeStateEvent, NodeTreeExpansion, NodeTreePersistenceSnapshot, PhaseResult,
    ReconnectForwardRuleSnapshot, ReconnectPhase, ReconnectProgress, ReconnectSnapshot,
    SshAlgorithmDiagnosticKind, SshConfig, SshConnectionRegistry, SshPromptHandler,
    TerminalEndpoint,
};
use oxideterm_ssh_launch::{
    NativeConnectionLaunch, TemporaryEtLaunch, TemporaryMoshLaunch, TemporarySshLaunch,
    TemporaryTelnetLaunch,
};
use oxideterm_terminal::{
    BleGattHandle, BleSessionConfig, EtTerminalConfig, LocalPtyConfig, MoshTerminalConfig,
    SerialSessionConfig, ShellInfo, SshSessionConfig, TelnetSessionConfig,
    TerminalCommandMarkDetectionSource, TerminalLifecycle, scan_shells_fast,
};
use oxideterm_theme::{ThemeTokens, UiDensityProfile, UiMotionProfile, UiRadii};
use oxideterm_workspace::{
    ActiveSessionReadiness, MAX_PANES_PER_TAB, PaneId, PaneNode, SplitDirection, Tab, TabId,
    TabKind, TabTitleSource, TerminalSessionId,
};

use self::connection_monitor::{
    ConnectionRuntimeSection, HostToolsEntity, HostToolsEvent, HostToolsKeyRoute,
    HostToolsMessages, HostToolsWindowIntent, HostToolsWindowRequest,
};
use self::graphics::GraphicsWorkspaceEntity;
use self::ime::{
    TextInputAnchorStore, WorkspaceImeDragSelection, WorkspaceImeElement, WorkspaceImeSelection,
    WorkspaceImeTarget, active_ime_should_defer_input_key,
    workspace_ime_target_for_plain_host_tools_input,
};
use self::knowledge::KNOWLEDGE_WORKSPACE_SECTION_ESTIMATED_HEIGHT;
use self::new_connection::{
    ConnectionFlowEvent, NewConnectionField, NewConnectionForm, SavedConnectionPromptAction,
    SshConnectionIntent,
};
use self::onboarding::OnboardingState;
use self::overlay::{
    WorkspaceOverlayConfirmEffect, WorkspaceOverlayConfirmKeyAction, WorkspaceOverlayConfirmKind,
    WorkspaceOverlayEntity, WorkspaceOverlayIntent,
};
use self::pane_tree::SplitDrag;
pub(crate) use self::root::helpers::{
    render_profile_from_env, tokens_from_settings as portable_bootstrap_tokens_from_settings,
};
use self::root::{background::*, helpers::*};
use self::session_manager::{SessionManagerInput, SessionManagerWorkspaceEvent};
use self::sidebar::SidebarSection;
use self::tabs::{TabRemovalTransition, TerminalLocation};
use self::terminal_entity::WorkspaceTerminalEntity;
use self::window_intent::WorkspaceWindowIntentEntity;
use crate::{
    CloseOtherTabs, ClosePane, CloseSearch, CloseTab, CommandPalette, Copy, Cut, DuplicateTerminal,
    Find, FindNext, FindPrev, FontDecrease, FontIncrease, FontReset, GoToTab1, GoToTab2, GoToTab3,
    GoToTab4, GoToTab5, GoToTab6, GoToTab7, GoToTab8, GoToTab9, NewConnection, NewTerminal,
    NextTab, OpenSettings, PaletteAiSidebar, PaletteBroadcast, PaletteCancelReconnect,
    PaletteCleanupDead, PaletteDetachTerminal, PaletteDisconnectAll, PaletteEventLog,
    PaletteHealthCheck, PaletteReconnectAll, PaletteResetPanes, Paste, PrevTab, Quit,
    ShellLauncher, ShowShortcuts, SplitHorizontal, SplitNavLeft, SplitNavRight, SplitVertical,
    SwitchLocaleChinese, SwitchLocaleEnglish, SwitchLocaleFrench, SwitchLocaleGerman,
    SwitchLocaleIndonesian, SwitchLocaleItalian, SwitchLocaleJapanese, SwitchLocaleKorean,
    SwitchLocalePolish, SwitchLocalePortugueseBrazil, SwitchLocaleRussian, SwitchLocaleSpanish,
    SwitchLocaleTraditionalChinese, SwitchLocaleTurkish, SwitchLocaleUkrainian,
    SwitchLocaleVietnamese, TerminalAiPanel, TerminalClearScreen, TerminalFreeTypeMode,
    TerminalRecording, ToggleFullscreen, TogglePrivacyMode, ToggleSidebar, ZenMode,
};
use crate::{assets::LucideIcon, bundled_fonts};
use oxideterm_gpui_connections::form_state::TerminalLaunchOrigin;
use oxideterm_gpui_file_manager::FileManagerViews;
use oxideterm_gpui_markdown::{
    MarkdownCodeBlockActions, MarkdownMermaidZoomHandler, MarkdownOptions,
    MarkdownVirtualListScrollHandle,
};
use oxideterm_gpui_ssh_runtime::nodes::{
    WorkspaceSshNode, WorkspaceSshNodeEndpoint, saved_tree_node_title,
};
use oxideterm_gpui_terminal_tools::{TerminalTools, ToolEvent as WorkspaceTerminalEvent};

const MERMAID_MODAL_RASTER_SCALE: f32 = 3.0;

pub(crate) fn locale_from_settings(language: Language) -> Locale {
    root_locale_from_settings(language)
}

use oxideterm_gpui_settings_view::{
    ActiveSurface, SettingsInput, SettingsSelect, SettingsSlider, SettingsTab,
};
use oxideterm_gpui_ui::select::{OverlayAnchor, SelectAnchorId, select_anchor_probe};
use oxideterm_gpui_ui::typography::tauri_ui_font_family as settings_ui_font_family;
pub(super) use selectable_text::{SelectableTextRole, SelectableTextScrollExt};
pub(super) use virtual_list::{TauriVirtualListSpec, tauri_virtual_list};
use virtual_list::{VirtualListSignatureCache, sync_tauri_variable_list_state_by_signatures};

const SETTINGS_SCROLL_CARET_PAUSE_MS: u64 = 700;
const DETACHED_LOCAL_TERMINAL_LIST_INITIAL_ITEM_COUNT: usize = 0;
const DETACHED_LOCAL_TERMINAL_LIST_ESTIMATED_HEIGHT: f32 = 56.0;
const DETACHED_LOCAL_TERMINAL_LIST_OVERSCAN: usize = 4;

// AI composer footer uses the same explicit action list as dialog footers so
// keyboard focus order stays centralized even though it is not a modal trap.

const CONFIRM_DIALOG_FOOTER_ACTIONS: [ConfirmDialogAction; 2] =
    [ConfirmDialogAction::Cancel, ConfirmDialogAction::Confirm];

// Tauri NotificationsPanel uses variable-height grouped rows. Keep the native
// estimate/overscan as a virtual-list spec instead of a raw overdraw number so
// notification/event-log surfaces share the same browser virtualizer contract.

use oxideterm_gpui_ai::state::AiContextTokenBreakdown;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ConfirmKeyboardAction {
    Cancel,
    Confirm,
    Handled,
}

use oxideterm_gpui_palette::shortcuts::ShortcutsModalState;

use oxideterm_gpui_ai::state::AiModelSelectorScope;

use oxideterm_gpui_shell::tabs::{
    geometry::{ExitingTabVisual, TabDragMode, TabDragState},
    strip::{MeasuredTabStrip, ShellTabRequest},
};

#[derive(Clone, Debug, Eq, PartialEq)]
struct TabRenameDialog {
    // The dialog edits display metadata for one canonical terminal tab only.
    tab_id: TabId,
    draft: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::workspace) enum TabCloseConfirm {
    ApplicationQuit,
    Single { tab_id: TabId },
    SshPane { tab_id: TabId, pane_id: PaneId },
    SshPanes { tab_id: TabId, panes: Vec<PaneId> },
    LocalChildPanes { tab_id: TabId, panes: Vec<PaneId> },
    LocalChildPane { tab_id: TabId, pane_id: PaneId },
    LocalChildProcess { tab_id: TabId },
    LocalChildProcessBatch { tab_ids: Vec<TabId> },
    Other { tab_ids: Vec<TabId> },
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum LocalTerminalCloseCheck {
    Panes { tab_id: TabId, panes: Vec<PaneId> },
    Pane { tab_id: TabId, pane_id: PaneId },
    Single { tab_id: TabId },
    Batch { tab_ids: Vec<TabId> },
}

impl LocalTerminalCloseCheck {
    fn tab_ids(&self) -> Vec<TabId> {
        match self {
            Self::Panes { tab_id, .. } | Self::Pane { tab_id, .. } | Self::Single { tab_id } => {
                vec![*tab_id]
            }
            Self::Batch { tab_ids } => tab_ids.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct DetachedTabReturnDrag {
    tab_id: TabId,
    source_bounds: Bounds<Pixels>,
    native_window_move: bool,
    start_screen_x: f32,
    start_screen_y: f32,
    current_screen_x: f32,
    current_screen_y: f32,
    active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TabWindowHandoffOrigin {
    screen_left: f32,
    screen_top: f32,
    width: f32,
    height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct DetachedTabReturnHandoff {
    tab_id: TabId,
    origin: TabWindowHandoffOrigin,
    generation: u64,
}

#[derive(Clone, Copy)]
pub(super) struct ThemeTransitionState {
    pub from: ThemeTokens,
    pub to: ThemeTokens,
    pub started: std::time::Instant,
    pub duration: Duration,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum ChromeMenuAction {
    NewTerminalInGroup,
    SwapSidebars,
    PrivacyControls,
}

pub(crate) struct WorkspaceApp {
    chrome_menu: Option<(ChromeMenuAction, Point<Pixels>)>,
    focus_handle: FocusHandle,
    main_window_tabs: Entity<MeasuredTabStrip>,
    right_window_tabs: Entity<MeasuredTabStrip>,
    group_resize: Option<tabs::GroupResize>,
    tab_context_menu: Option<(TabId, Entity<oxideterm_gpui_shell::tabs::menu::TabMenu>)>,
    tab_rename_dialog: Option<TabRenameDialog>,
    detached_tab_return_drag: Option<DetachedTabReturnDrag>,
    detached_tab_return_handoff: Option<DetachedTabReturnHandoff>,
    next_tab_window_handoff_generation: u64,
    tab_strip_window_origin: Option<Point<Pixels>>,
    split_drop_regions: Rc<RefCell<Vec<tabs::split_drop::SplitDropRegion>>>,
    split_drop_target: Option<tabs::split_drop::SplitDropTarget>,
    pending_auto_close_terminal_sessions: HashSet<TerminalSessionId>,
    auto_close_terminal_sessions_scheduled: bool,
    tab_host: Entity<tabs::WorkspaceTabHostEntity>,
    workspace_layout: workspace_layout::WorkspaceLayoutState,
    _tab_host_subscription: Subscription,
    search: actions::TerminalSearchState,
    terminal_recording_menu_open: bool,
    privilege_credential_picker: Option<terminal_command_bar::PrivilegeCredentialPicker>,
    pending_privilege_totp: Option<terminal_command_bar::PendingPrivilegeTotp>,
    privilege_prompt_sync_task: Option<Task<()>>,
    terminal_options: oxideterm_gpui_terminal_tools::options::OptionsState,
    // Settings keep the source pane stable while editing session-only trigger overrides.
    terminal_trigger_runtime: terminal_triggers_runtime::TerminalTriggerRuntimeState,
    // Runtime panes share one stable saved-profile identity index across triggers and broadcasts.
    terminal_saved_connection_refs:
        HashMap<TerminalSessionId, oxideterm_terminal_triggers::SavedConnectionRef>,
    terminal_command_sender: Entity<terminal_command_sender::TerminalCommandSenderEntity>,
    sender_views: terminal_command_sender::compact::SenderViews<Self>,
    local_terminal_histories: oxideterm_gpui_terminal::LocalShellHistories,
    terminal_history_store: TerminalHistoryStore,
    _terminal_history_updates: Task<()>,
    terminal_history_all_connections: bool,
    // Active nodes retain history handles without owning or prolonging the transport.
    ssh_terminal_command_histories: HashMap<NodeId, SharedTerminalCommandHistory>,
    detached_local_terminals: HashMap<TerminalSessionId, DetachedLocalTerminalSession>,
    detached_local_terminal_order: Vec<TerminalSessionId>,
    serial_terminal_configs: HashMap<TerminalSessionId, SerialSessionConfig>,
    // A Telnet pane keeps only the stable profile owner needed for toolbar persistence.
    telnet_terminal_profile_ids: HashMap<TerminalSessionId, String>,
    session_retention: session_retention::RetentionRuntime,
    // Non-SSH connection records outlive their current terminal or desktop surface.
    standalone_connections: standalone_connections::StandaloneConnectionRegistry,
    detached_local_terminals_popover_open: bool,
    command_palette: Entity<command_palette::CommandPaletteEntity>,
    palette_surface:
        Entity<oxideterm_gpui_shell::palette::ShellPalette<command_palette::PaletteAction>>,
    _command_palette_observation: Subscription,
    modern_ui_prompt_open: bool,
    modern_ui_prompt_initial_style: oxideterm_settings::UiStyle,
    onboarding: OnboardingState,
    onboarding_view: Entity<oxideterm_gpui_onboarding::OnboardingView>,
    shortcuts_modal: ShortcutsModalState,
    settings_workspace: Entity<settings::SettingsWorkspaceEntity>,
    settings_views: oxideterm_gpui_settings_view::views::SettingsViews,
    _settings_workspace_subscription: Subscription,
    segmented_control_user_motion: selection_motion::UserSegmentedControlMotionState,
    // Prompt and memory documents are edited outside the virtual settings list.
    detached_local_terminal_list_state: ListState,
    detached_local_terminal_list_cache: RefCell<VirtualListSignatureCache>,
    plugin_entity: Entity<plugin_entity::PluginWorkspaceEntity>,
    // Shared behind a mutex so plugin host-call resolvers resolve handles per
    // call instead of holding a frozen activation-time snapshot.
    ble_gatt_handles: Arc<std::sync::Mutex<HashMap<TerminalSessionId, BleGattHandle>>>,
    ble_notification_router: plugin_lifecycle::BleNotificationRouter,
    plugin_views: oxideterm_gpui_plugins::plugin_manager::view::PluginViews,
    split_drag: Option<SplitDrag>,
    disclosure_motions: disclosure_motion::DisclosureMotions,
    rails: WorkspaceRails,
    embedded_sftp_sidebar_resizing: bool,
    zen_exit: zen_exit::ZenExitAffordance,
    ai: AiWorkspaceViews,
    mosh_plugin_sessions: Arc<oxideterm_mosh::MoshPluginSessions>,
    et_plugin_sessions: Arc<oxideterm_et::EtPluginSessions>,
    needs_active_pane_focus: bool,
    active_surface: ActiveSurface,
    active_sessions: oxideterm_gpui_connections::active_sessions::ActiveSessions,
    session_sort_menu_open: bool,
    context_tools_menu: Option<oxideterm_gpui_host_tools::rail::RailEntry>,
    context_tools_menu_scroll: ScrollHandle,
    session_search_open: bool,
    session_search_query: String,
    // Session-only presentation toggle; resets to false on restart.
    privacy_mode: bool,
    // On-demand privacy blur curtain covering the active workbench; hover reveals.
    privacy_curtain: bool,
    // Session manager sidebar search disclosure and sort menu open state.
    // These are sidebar-only flags so the tab's toolbar menus don't conflict.
    // Set only across the tabbar's "show in sidebar" handoff: it closes the
    // Session Manager tab and the sidebar form takes over, so
    // finish_tab_removal must keep the panel on Connections instead of
    // parking the sidebar on Active Sessions.
    session_manager_handoff_to_sidebar: bool,

    open_settings_select: Option<SettingsSelect>,
    // A root-mounted select portal must only use the trigger geometry from the
    // native window that opened it.
    open_settings_select_owner_window_id: Option<gpui::WindowId>,
    settings_select_focus_origin: Option<browser_behavior::BrowserFocusOrigin>,
    standard_confirm_focused_action: Option<ConfirmDialogAction>,
    pending_program_resume: Option<oxideterm_terminal::resume::Candidate>,
    skip_future_ssh_close_confirmations: bool,
    select_anchors: HashMap<SelectAnchorId, OverlayAnchor>,
    settings_select_anchors: HashMap<(gpui::WindowId, SelectAnchorId), OverlayAnchor>,
    text_input_anchors: TextInputAnchorStore,
    selectable_text_values: HashMap<u64, String>,
    selectable_text_layouts: HashMap<u64, TextLayout>,
    selectable_text_fragments: oxideterm_gpui_ui::text_selection::fragments::FragmentStore,
    selectable_text_pending_updates: Rc<RefCell<selectable_text::SelectableTextFrameUpdates>>,
    selectable_text_flush_scheduled: Rc<Cell<bool>>,
    selectable_text_scroll: oxideterm_gpui_ui::text_selection::drag::DragScroll,
    mermaid_zoom: Option<MermaidZoomState>,
    ime_marked_text: Option<ime::WorkspaceImeMarkedText>,
    pending_platform_text_commit: Option<ime::PendingPlatformTextCommit>,
    next_platform_text_commit_generation: u64,
    selected_ime_target: Option<WorkspaceImeTarget>,
    selected_ime_range: Option<WorkspaceImeSelection>,
    ime_drag_selection: Option<WorkspaceImeDragSelection>,
    focused_settings_input: Option<SettingsInput>,
    settings_input_draft: String,
    // The large command-spec document and highlight/semantic rule editors live
    // in workspace modals so the settings virtual list stays compact and single-scroll.
    workspace_input: Entity<ime::WorkspaceInputEntity>,
    _workspace_input_observation: Subscription,
    input_caret: ime::WorkspaceCaretVisibility,
    _window_intents: Entity<WorkspaceWindowIntentEntity>,
    _window_intent_subscription: Subscription,
    _window_button_layout_subscription: Subscription,
    window_registry: window_registry::WorkspaceWindowRegistry,
    window_effect_delivery_scheduled: bool,
    connections: oxideterm_gpui_connections::views::ConnectionsViews,
    _connection_flow_subscription: Subscription,
    workspace_runtime: Entity<runtime_entity::WorkspaceRuntimeEntity>,
    _workspace_runtime_subscription: Subscription,
    public_mcp: public_mcp::PublicMcpWorkspaceBridge,
    ssh_registry: SshConnectionRegistry,
    forwarding_service: forwards::ForwardingRuntimeService,
    forwarding_runtime: Arc<tokio::runtime::Runtime>,
    sftp_transfer_manager: Arc<SftpTransferManager>,
    sftp_external_edits: oxideterm_gpui_sftp::native::SftpExternalEditManager,
    background_transfers: Vec<background_tasks::TransferSummary>,
    _background_transfer_observation: Task<()>,
    sftp_progress_store: Arc<dyn ProgressStore>,
    node_router: NodeRouter,
    notification_center: NotificationCenterState,
    notification_surface:
        RefCell<Option<Entity<oxideterm_gpui_shell::notifications::NotificationCenter>>>,
    ssh_nodes: HashMap<NodeId, WorkspaceSshNode>,
    saved_ssh_nodes: HashMap<String, NodeId>,
    expanded_ssh_nodes: HashSet<NodeId>,

    expanded_standalone_connections: HashSet<String>,
    active_ssh_node_id: Option<NodeId>,

    next_ssh_node_id: u64,
    forwarding: Entity<forwards::ForwardingWorkspaceEntity>,
    _forwarding_subscription: Subscription,
    file_manager: FileManagerViews,
    sftp_tab_nodes: HashMap<TabId, NodeId>,
    sftp_surface_leases: HashMap<sftp::SftpSurfaceId, sftp::SftpSurfaceLease>,
    standalone_sftp_tabs: HashMap<TabId, sftp::StandaloneSftpTabBinding>,
    standalone_sftp_sessions: HashMap<String, sftp::StandaloneSftpRuntime>,
    sftp_consoles: HashMap<TerminalSessionId, sftp::console::SftpConsoleRuntime>,
    ftp_sessions: HashMap<String, Arc<sftp::ftp::FtpRuntime>>,
    container_file_sessions: HashMap<String, Arc<oxideterm_sftp::ContainerRuntime>>,
    dedicated_sftp_connections:
        Arc<parking_lot::Mutex<HashMap<NodeId, sftp::DedicatedSftpRouteSlot>>>,
    ssh_consumer_prompt_handler: Arc<dyn SshPromptHandler>,
    ssh_consumer_managed_key_resolver: ManagedKeyResolver,
    embedded_sftp: oxideterm_gpui_sftp::EmbeddedSftpSidebar,
    sftp_presentation_request: Option<sftp::SftpPresentationRequest>,
    ide_workspace: Entity<ide::IdeWorkspaceEntity>,
    _ide_workspace_subscription: Subscription,
    knowledge_workspace: oxideterm_gpui_ai::knowledge::workspace::KnowledgeViews,
    sqlite: sqlite::SqliteWorkbenchHandle,
    sftp_view: Entity<sftp::SftpWorkspaceEntity>,
    sftp_pages: HashMap<TabId, sftp::views::SftpPage>,
    sftp_dispatch_surface: Rc<Cell<Option<sftp::SftpSurfaceId>>>,
    sftp_focused_surface: sftp::SftpSurfaceId,
    sftp_bookmarks: Entity<oxideterm_gpui_sftp::SftpBookmarks>,
    _sftp_subscription: Subscription,
    graphics: Entity<GraphicsWorkspaceEntity>,
    graphics_surface: Entity<graphics::GraphicsSurfaceView>,
    _graphics_subscription: Subscription,
    host_tools: Entity<HostToolsEntity>,
    host_tools_panel: Entity<oxideterm_gpui_host_tools::HostToolsContextPanelView>,
    host_tool_dialogs: Entity<oxideterm_gpui_host_tools::HostToolsDialogs>,
    _host_tools_subscription: Subscription,
    cloud_sync: Entity<cloud_sync::CloudSyncWorkspaceEntity>,
    cloud_sync_panel: Entity<oxideterm_gpui_cloud_sync::panel::CloudSyncPanelView>,
    cloud_sync_confirm: Entity<cloud_sync::CloudSyncConfirmPortal>,
    _cloud_sync_subscription: Subscription,
    i18n: I18n,
    tokens: ThemeTokens,
    theme_transition: Option<ThemeTransitionState>,
    system_dark: bool,
    active_background: oxideterm_settings::BackgroundStyle,
    detected_graphics: DetectedGraphics,
    render_profile_override: Option<RenderProfile>,
    render_policy: EffectiveRenderPolicy,
    vibrancy_support: VibrancySupport,
    app_lock: app_lock::AppLockState,
    settings_store: SettingsStore,
    pending_window_ui_state: Option<oxideterm_settings::WindowUiState>,
    window_state_save_task: Option<Task<()>>,
    connection_store: ConnectionStore,
    // The connection-layer worker owns SSH config parsing and persistence.
    ssh_config_sync_service: Option<SshConfigSyncService>,
    pending_discovery_opens: HashMap<discovery::DiscoveryOpenKey, discovery::PendingDiscoveryOpen>,
    discovery: Arc<oxideterm_discovery::DiscoveryService>,
    _discovery_updates: Task<()>,
    _session_manager_subscription: Subscription,
    remote_desktop: Entity<remote_desktop::RemoteDesktopWorkspaceEntity>,
    local_shells: Vec<ShellInfo>,
    #[cfg(target_os = "windows")]
    local_shells_scan: Option<Task<()>>,
    local_shell_launcher_open: bool,
    local_shell_launcher_selected_id: Option<String>,
    archive_command: Option<terminal_archive::ArchiveCommandPreview>,
    ssh_tunnels: ssh_tunnels::SshTunnels,
    terminal: Entity<WorkspaceTerminalEntity>,
    terminal_tools: Entity<TerminalTools>,
    _terminal_subscription: Subscription,
    overlay: Entity<WorkspaceOverlayEntity>,
    _overlay_observation: Subscription,
    // Producers release before the writer, so their final cancellation records can drain.
    audit: Entity<oxideterm_gpui_audit::AuditView>,
}

impl Drop for WorkspaceApp {
    fn drop(&mut self) {
        self.archive_command = None;
        // App Lock and Cloud Sync move the focused secret into this window IME
        // adapter, so window destruction must zeroize it even without a blur event.
        zeroize::Zeroize::zeroize(&mut self.settings_input_draft);
        // WorkspaceApp owns the shared session runtime. Window, tab, and page
        // release must not stop transfers or tunnels; final owner drop must.
        self.shutdown_final_session_services();
    }
}

pub(crate) use window_shell::WorkspaceWindowShell;

struct MermaidZoomState {
    window_id: gpui::WindowId,
    source: String,
    image: Arc<Image>,
    width: f32,
    height: f32,
    render_error: Option<String>,
    _render_task: Option<Task<()>>,
}

impl WorkspaceApp {
    fn localized_markdown_options(&self) -> MarkdownOptions {
        let mut options = MarkdownOptions::from_theme(&self.tokens);
        options.body_font_family =
            settings_ui_font_family(&self.settings_store.settings().appearance.ui_font_family)
                .to_string();
        options.mermaid_error_prefix = self.i18n.t("markdown.mermaid_unsupported");
        options.mermaid_expand_label = self.i18n.t("markdown.mermaid_expand");
        options.mermaid_loading_label = self.i18n.t("markdown.mermaid_loading");
        options.html_details_label = self.i18n.t("markdown.html_details");
        options.code_copy_label = self.i18n.t("markdown.code_copy");
        options.code_copied_label = self.i18n.t("markdown.code_copied");
        options.callout_labels = [
            self.i18n.t("markdown.callout.note"),
            self.i18n.t("markdown.callout.tip"),
            self.i18n.t("markdown.callout.important"),
            self.i18n.t("markdown.callout.warning"),
            self.i18n.t("markdown.callout.caution"),
        ];
        options
    }

    fn mermaid_zoom_handler(&self, cx: &mut Context<Self>) -> MarkdownMermaidZoomHandler {
        Self::mermaid_zoom_handler_for_workspace(cx.entity())
    }

    fn mermaid_zoom_handler_for_workspace(workspace: Entity<Self>) -> MarkdownMermaidZoomHandler {
        Arc::new(move |source, image, width, height, window, cx| {
            let window_id = window.window_handle().window_id();
            let workspace = workspace.clone();
            window.defer(cx, move |_window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    let request = oxideterm_gpui_markdown::mermaid::MermaidRenderRequest::new(
                        &source,
                        &this.tokens,
                        &this.localized_markdown_options(),
                        MERMAID_MODAL_RASTER_SCALE,
                    );
                    let task = cx.spawn(async move |workspace, cx| {
                        let result = cx
                            .background_executor()
                            .spawn(async move { request.render() })
                            .await;
                        let _ = workspace.update(cx, |workspace, cx| {
                            if let Some(state) = workspace.mermaid_zoom.as_mut() {
                                match result {
                                    Ok(rendered) => {
                                        state.image = rendered.image;
                                        state.width = rendered.display_width;
                                        state.height = rendered.display_height;
                                    }
                                    Err(error) => state.render_error = Some(error),
                                }
                                state._render_task = None;
                                cx.notify();
                            }
                        });
                    });
                    this.mermaid_zoom = Some(MermaidZoomState {
                        window_id,
                        source,
                        image,
                        width,
                        height,
                        render_error: None,
                        _render_task: Some(task),
                    });
                    cx.notify();
                });
            });
        })
    }

    fn markdown_mermaid_actions(&self, cx: &mut Context<Self>) -> MarkdownCodeBlockActions {
        MarkdownCodeBlockActions {
            on_run: None,
            on_mermaid_zoom: Some(self.mermaid_zoom_handler(cx)),
            ..Default::default()
        }
    }
}

use oxideterm_terminal::command_completion::TerminalCommandSuggestion;

struct DetachedLocalTerminalSession {
    history: SharedTerminalCommandHistory,
    instance: Option<local_sessions::LocalTerminalInstance>,
    discovery_pane: Option<(Entity<TerminalPane>, Subscription)>,
    _drain: Option<Task<()>>,
    session_id: TerminalSessionId,
    title: String,
    session: SharedTerminalSession,
    detached_at: Instant,
    buffer_lines: usize,
}

#[cfg(test)]
thread_local! {
    static FAIL_NEXT_SESSION_TREE_REPLACE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
