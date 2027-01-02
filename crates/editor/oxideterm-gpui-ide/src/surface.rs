// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

mod file_jobs;
use file_jobs::{ConflictRequest, FileOrigin, FileRequest};
mod modal;
pub use modal::IdeModalLayer;

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    ops::Range,
    path::Path,
    sync::Arc,
    time::Duration,
};

#[cfg(target_family = "wasm")]
use crate::portable::{IdeSearchMatch, PortableIdeHost};
use gpui::Instant;
use gpui::{
    Anchor, AnchoredPositionMode, AnyElement, App, AppContext, Bounds, ClipboardItem, Context,
    Entity, EventEmitter, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels,
    Point, Render, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Task, TextRun,
    UniformListScrollHandle, Window, anchored, deferred, div, font, prelude::*, px, rgb, rgba, svg,
    uniform_list,
};
use oxideterm_editor_syntax::LanguageId;
use oxideterm_gpui_editor::{EditorContextMenuLabels, TextEditorView};
use oxideterm_gpui_ui::{
    Scrollbar, ScrollbarAxis,
    button::{
        ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, ToolbarButtonOptions, button_with,
        toolbar_button,
    },
    context_menu::{
        context_menu_action, context_menu_content, context_menu_event_boundary,
        context_menu_item_with_icon, context_menu_item_with_icon_and_shortcut,
        context_menu_separator, context_menu_shortcut,
    },
    modal::{
        dialog_backdrop, dialog_content, dialog_description, dialog_footer, dialog_header,
        dialog_title, modal_body, popover_backdrop,
    },
    select::{SelectAnchorId, select_anchor_probe},
    separator::{MODERN_SIDEBAR_RESIZE_HOTZONE_INSET, modern_workbench_split_hotzone},
    text_input::{
        TextInputAnchor, TextInputAnchorId, TextInputView, text_input as text_input_control,
        text_input_anchor_probe,
    },
};
use oxideterm_ide_core::SharedText;
#[cfg(not(target_family = "wasm"))]
use oxideterm_ide_core::{AsyncIdeFileSystem, IdeFileCheck};
use oxideterm_ide_core::{
    CloseRequestId, DirtyCloseDecision, EditorTabId, FileKind, FileTreeEntry, IdeFileError,
    IdeFileErrorKind, IdeLocation, IdePluginFileSnapshot, IdePluginProjectSnapshot,
    IdePluginSnapshot, IdeSearchQuery, IdeWorkspace, SavedFileVersion, WorkspaceSnapshot,
    WriteMode,
};
#[cfg(not(target_family = "wasm"))]
use oxideterm_ide_fs::{AgentStatus, IdeSearchMatch, NodeAgentIdeFileSystem, NodeAgentMode};
#[cfg(not(target_family = "wasm"))]
use oxideterm_ssh::ReconnectIdeSnapshot;
#[cfg(not(target_family = "wasm"))]
use std::sync::Mutex;
#[cfg(not(target_family = "wasm"))]
type FileHost = NodeAgentIdeFileSystem;
#[cfg(target_family = "wasm")]
type FileHost = std::rc::Rc<dyn PortableIdeHost>;
use oxideterm_theme::ThemeTokens;
use unicode_segmentation::UnicodeSegmentation;

use crate::labels::IdeLabels;
use oxideterm_gpui_ui::file_icons;

// Tauri IdeWorkspace.tsx uses a 280px default with 200px/500px resize bounds.
const IDE_TREE_DEFAULT_WIDTH: f32 = 280.0;
const IDE_TREE_MIN_WIDTH: f32 = 200.0;
const IDE_TREE_MAX_WIDTH: f32 = 500.0;
// The project header and editor tab strip align with the main shell tabbar height.
const IDE_WORKSPACE_HEADER_HEIGHT: f32 = 34.0;
const IDE_TAB_PADDING_X: f32 = 12.0;
const IDE_TAB_PADDING_Y: f32 = 6.0;
const IDE_ICON_SIZE: f32 = 16.0;
const IDE_EMPTY_ICON_SIZE: f32 = 24.0;
const IDE_ROW_HEIGHT: f32 = 22.0;
const IDE_TREE_INDENT_STEP: f32 = 12.0;
const IDE_FILE_ICON_SIZE: f32 = 14.0;
const IDE_TREE_TOOLBAR_BUTTON_SIZE: f32 = 24.0;
const IDE_TREE_TOOLBAR_ICON_SIZE: f32 = 14.0;

// Named alpha constants preserve the Tailwind source classes:
// bg-theme-bg/50, hover:bg-theme-bg-hover/30,
// and the disconnected overlay's bg-black/50.
const IDE_BG_HALF_ALPHA: u32 = 0x80;
const IDE_HOVER_ALPHA: u32 = 0x4d;
const IDE_OVERLAY_ALPHA: u32 = 0x80;
const IDE_TREE_SELECTED_ALPHA: u32 = 0x1a;

// Tauri `IdeRemoteFolderDialog.tsx` source classes translated to named
// constants: sm:max-w-lg, px-4, space-y-4, h-64, p-1, px-2 py-1.5,
// bg-theme-accent/20, and hover:bg-theme-bg-hover.
const IDE_FOLDER_DIALOG_WIDTH: f32 = 512.0;
const IDE_FOLDER_DIALOG_BODY_PADDING_X: f32 = 16.0;
const IDE_FOLDER_DIALOG_BODY_GAP: f32 = 16.0;
const IDE_FOLDER_DIALOG_LIST_HEIGHT: f32 = 256.0;
const IDE_FOLDER_DIALOG_LIST_PADDING: f32 = 4.0;
const IDE_FOLDER_DIALOG_ROW_PADDING_X: f32 = 8.0;
const IDE_FOLDER_DIALOG_ROW_PADDING_Y: f32 = 6.0;
const IDE_FOLDER_DIALOG_ICON_SIZE: f32 = 16.0;
const IDE_FOLDER_DIALOG_SELECTED_ALPHA: u32 = 0x33;
const IDE_FOLDER_PATH_INPUT_ANCHOR_ID: TextInputAnchorId = TextInputAnchorId(1);
const IDE_TAB_CONTEXT_MENU_WIDTH: f32 = 156.0;
const IDE_TAB_CONTEXT_MENU_ITEM_HEIGHT: f32 = 28.0;
const IDE_TAB_CONTEXT_MENU_Z: usize = 50;
const IDE_TAB_REORDER_ACTIVATION_PX: f32 = 5.0;
const IDE_TREE_CONTEXT_MENU_WIDTH: f32 = 196.0;
const IDE_TREE_CONTEXT_MENU_MAX_HEIGHT: f32 = 308.0;
const IDE_TREE_CONTEXT_MENU_Z: usize = 100;
const IDE_AGENT_MENU_ITEM_HEIGHT: f32 = 28.0;
const IDE_AGENT_MENU_Z: usize = 110;
const IDE_SEARCH_DEBOUNCE_MS: u64 = 300;
const IDE_SEARCH_CACHE_TTL_SECS: u64 = 60;
const IDE_SEARCH_CACHE_MAX_ENTRIES: usize = 50;
const IDE_SEARCH_MAX_RESULTS: u32 = 200;

#[cfg(not(target_family = "wasm"))]
#[derive(Clone)]
pub struct IdePreviewBridge {
    /// Returns the MIME type handled by an enabled file preview plugin for `path`, if any.
    pub plugin_mime_for_path: std::rc::Rc<dyn Fn(&str, &App) -> Option<String>>,
    /// Returns true when an enabled plugin handles `mime_type`.
    pub has_plugin_provider: std::rc::Rc<dyn Fn(&str, &App) -> bool>,
    /// Instantiates a host-backed plugin preview view bound to `owner`, returning the view
    /// plus a lightweight appearance-update hook for theme/locale changes.
    pub create_plugin_preview: std::rc::Rc<
        dyn Fn(
            oxideterm_preview::PreviewAssetOwner,
            ThemeTokens,
            oxideterm_i18n::I18n,
            &mut App,
        ) -> (
            gpui::AnyView,
            std::rc::Rc<dyn Fn(ThemeTokens, oxideterm_i18n::I18n, &mut App)>,
        ),
    >,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum IdeSurfaceEvent {
    ShellReturnReady,
    ShellOpenFailed,
    ProjectOpened,
    TransientFolderPickerCancelled,
    #[cfg(not(target_family = "wasm"))]
    OpenSqliteSnapshot {
        snapshot_dir: oxideterm_ide_fs::IdeSqliteSnapshotDir,
        local_path: std::path::PathBuf,
        file_name: String,
        is_shell_ide: bool,
    },
    ReconnectRestoreProjectOpened {
        reconnect_node_id: String,
    },
    ReconnectRestoreProjectFailed {
        reconnect_node_id: String,
        message: String,
    },
}

#[derive(Clone, Debug, Default)]
struct FolderPickerState {
    open: bool,
    node_id: Option<String>,
    current_path: String,
    path_input: String,
    folders: Vec<FileTreeEntry>,
    loading: bool,
    error: Option<String>,
    selected_folder: Option<String>,
    path_input_focused: bool,
    path_selection_range: Option<Range<usize>>,
    path_selection_reversed: bool,
    path_selection_drag_anchor: Option<usize>,
    path_marked_text: Option<IdeMarkedText>,
    path_input_anchor: Option<TextInputAnchor>,
    generation: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum IdeLoadState {
    Empty,
    Loading,
    Ready,
    Error(String),
    Disconnected,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum IdeSurfaceMount {
    #[default]
    Hidden,
    MainWindow,
    DetachedWindow,
}

impl IdeSurfaceMount {
    fn is_visible(self) -> bool {
        !matches!(self, Self::Hidden)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct IdeRuntimeSettings {
    pub auto_save: bool,
    pub editor_font_family: String,
    pub editor_font_weight: f32,
    pub editor_font_fallback: Option<String>,
    pub editor_font_size: f32,
    pub editor_line_height: f32,
    pub word_wrap: bool,
    pub background_active: bool,
    #[cfg(not(target_family = "wasm"))]
    pub preview_max_size_bytes: u64,
    #[cfg(not(target_family = "wasm"))]
    pub agent_mode: NodeAgentMode,
}

impl Default for IdeRuntimeSettings {
    fn default() -> Self {
        Self {
            auto_save: false,
            editor_font_family: oxideterm_theme::default_tokens()
                .metrics
                .markdown_code_font_family
                .into(),
            editor_font_weight: 400.0,
            editor_font_fallback: None,
            editor_font_size: 14.0,
            editor_line_height: 1.2,
            word_wrap: false,
            background_active: false,
            #[cfg(not(target_family = "wasm"))]
            preview_max_size_bytes: 10 * 1024 * 1024,
            #[cfg(not(target_family = "wasm"))]
            agent_mode: NodeAgentMode::Ask,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IdeAiContextSnapshot {
    pub project_root: String,
    pub project_name: String,
    pub git_branch: Option<String>,
    pub active_file: Option<String>,
    pub active_language: Option<String>,
    pub is_dirty: bool,
    pub open_tab_count: usize,
    pub open_tab_paths: Vec<String>,
    pub code_snippet: Option<String>,
    pub snippet_start_line: usize,
}

#[derive(Clone, Debug)]
struct ProjectOpenResult {
    node_id: String,
    root: IdeLocation,
    title: String,
    git_branch: Option<String>,
    children: Vec<FileTreeEntry>,
}

#[derive(Clone, Debug)]
struct FileOpenResult {
    format: oxideterm_ide_core::TextFileFormat,
    location: IdeLocation,
    text: String,
    version: SavedFileVersion,
}

#[derive(Clone, Debug)]
struct TreeRenderRow {
    entry: FileTreeEntry,
    depth: usize,
    expanded: bool,
}

#[derive(Clone, Debug)]
struct TreeRowsCache {
    root_key: String,
    tree_revision: u64,
    rows: Arc<Vec<TreeRenderRow>>,
}

#[derive(Clone, Debug)]
struct SearchResultGroup {
    path: String,
    matches: Vec<IdeSearchMatch>,
}

#[derive(Clone, Debug)]
struct SearchCacheEntry {
    results: Vec<SearchResultGroup>,
    timestamp: Instant,
    truncated: bool,
}

#[derive(Clone, Debug, Default)]
struct ProjectSearchState {
    open: bool,
    query: String,
    selection_range: Option<Range<usize>>,
    marked_text: Option<IdeMarkedText>,
    results: Vec<SearchResultGroup>,
    searching: bool,
    error: Option<String>,
    expanded_paths: HashSet<String>,
    truncated: bool,
    generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TabContextMenu {
    tab_id: EditorTabId,
    x: f32,
    y: f32,
}

#[derive(Clone, Debug, PartialEq)]
struct TreeContextMenu {
    location: IdeLocation,
    is_directory: bool,
    name: String,
    x: f32,
    y: f32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TreeNameInputKind {
    NewFile,
    NewFolder,
    Rename,
}

#[derive(Clone, Debug, PartialEq)]
struct TreeNameInputState {
    kind: TreeNameInputKind,
    target: IdeLocation,
    parent_path: String,
    original_name: Option<String>,
    value: String,
    selection_range: Option<Range<usize>>,
    marked_text: Option<IdeMarkedText>,
    error: Option<String>,
    submitting: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct IdeMarkedText {
    replacement_range: Range<usize>,
    text: String,
}

#[derive(Clone, Debug, PartialEq)]
struct DeleteConfirmState {
    entries: Vec<FileTreeEntry>,
    name: String,
    is_directory: bool,
    affected_tab_count: usize,
    unsaved_tab_count: usize,
    deleting: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TreeClipboardOperation {
    Copy,
    Cut,
}

#[derive(Clone, Debug, PartialEq)]
struct TreeClipboardState {
    operation: TreeClipboardOperation,
    entries: Vec<FileTreeEntry>,
}

#[derive(Clone, Debug, PartialEq)]
struct ConflictState {
    tab_id: EditorTabId,
    title: String,
    local_mtime: Option<i64>,
    remote_mtime: Option<i64>,
    close_request: Option<CloseRequestId>,
    error_message: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TabDrag {
    tab_id: EditorTabId,
    start_position: Point<Pixels>,
    over_tab_id: EditorTabId,
    activated: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PendingEditorReveal {
    line: u32,
    column: u32,
}

struct PendingFileSave {
    audit_request: FileRequest,
    source: FileOrigin,
    close_request: Option<CloseRequestId>,
}

struct FileSaveRequest {
    audit_request: FileRequest,
    tab_id: EditorTabId,
    buffer: oxideterm_ide_core::EditorBuffer,
    close_request: Option<CloseRequestId>,
}

enum TabCloseBatch {
    Files(HashSet<EditorTabId>),
    ReturnToTerminal,
}

/// Owns the project and its open editors independently of terminal panes.
/// On desktop the file adapter acquires SFTP through the node router.
pub struct IdeSurface {
    workspace: IdeWorkspace,
    tab_close_batch: Option<TabCloseBatch>,
    fs: FileHost,
    #[cfg(not(target_family = "wasm"))]
    desktop: DesktopSession,
    tokens: ThemeTokens,
    labels: IdeLabels,
    runtime_settings: IdeRuntimeSettings,
    focus_handle: FocusHandle,
    modal_focus_handle: FocusHandle,
    #[cfg(not(target_family = "wasm"))]
    backend_runtime: Arc<tokio::runtime::Runtime>,
    load_state: IdeLoadState,
    node_id: Option<String>,
    root_path: Option<String>,
    git_branch: Option<String>,
    tree_width: f32,
    tree_resize: Option<(Pixels, f32)>,
    tree_resize_activation: Option<gpui::Subscription>,
    generation: u64,
    editors: HashMap<EditorTabId, Entity<TextEditorView>>,
    markdown_previews: HashMap<EditorTabId, MarkdownPreviewState>,
    loading_paths: HashSet<String>,
    watch_reload: HashSet<String>,
    expand_after_load: HashSet<String>,
    loading_file_tabs: HashSet<EditorTabId>,
    saving_tabs: HashSet<EditorTabId>,
    pending_saves: HashMap<EditorTabId, PendingFileSave>,
    file_open_errors: HashMap<EditorTabId, IdeFileError>,
    save_after_close: Option<CloseRequestId>,
    conflict_state: Option<ConflictState>,
    pending_restore_files: Vec<String>,
    pending_restore_dirty_contents: BTreeMap<String, String>,
    pending_restore_file_formats: BTreeMap<String, TextFileFormat>,
    pending_reconnect_restore_node_id: Option<String>,
    pending_reconnect_restore_files_remaining: usize,
    last_error: Option<String>,
    folder_picker: FolderPickerState,
    folder_switch_confirm_open: bool,
    tree_rows_cache: Option<TreeRowsCache>,
    tree_scroll_handle: UniformListScrollHandle,
    tab_scroll_handle: ScrollHandle,
    search: ProjectSearchState,
    search_task: Option<gpui::Task<()>>,
    quick_open: Option<QuickOpenState>,
    quick_index: Option<(IdeLocation, Instant, QuickIndex)>,
    quick_open_focus: Option<EditorTabId>,
    search_cache: HashMap<String, SearchCacheEntry>,
    search_cache_order: Vec<String>,
    pending_search_queries: HashMap<EditorTabId, (String, PendingEditorReveal)>,
    pending_editor_reveals: BTreeMap<String, PendingEditorReveal>,
    tab_context_menu: Option<TabContextMenu>,
    tree_context_menu: Option<TreeContextMenu>,
    tree_name_input: Option<TreeNameInputState>,
    delete_confirm: Option<DeleteConfirmState>,
    tree_clipboard: Option<TreeClipboardState>,
    tab_drag: Option<TabDrag>,
    file_format_menu: Option<FileFormatMenu>,
    file_format_bounds: [Option<Bounds<Pixels>>; 2],
    mount: IdeSurfaceMount,
}

#[cfg(not(target_family = "wasm"))]
include!("surface/desktop_session.rs");
#[cfg(not(target_family = "wasm"))]
include!("surface/file_preview.rs");
#[cfg(not(target_family = "wasm"))]
include!("surface/transfer.rs");
#[cfg(not(target_family = "wasm"))]
include!("surface/node_watch.rs");
#[cfg(not(target_family = "wasm"))]
include!("surface/node_symbols.rs");
include!("surface/lifecycle.rs");
include!("surface/folder_picker.rs");
include!("surface/editor_actions.rs");
include!("surface/quick_open.rs");
include!("surface/tree_name_input.rs");
include!("surface/render_root.rs");
include!("surface/render_tree.rs");
include!("surface/render_tabs.rs");
include!("surface/markdown_preview.rs");
include!("surface/markdown_selection.rs");
#[cfg(not(target_family = "wasm"))]
include!("surface/render_agent.rs");
include!("surface/status_bar.rs");
include!("surface/render_dialogs.rs");
include!("surface/render_helpers.rs");
include!("surface/tree_row.rs");
include!("surface/helpers.rs");

include!("surface/file_format.rs");
