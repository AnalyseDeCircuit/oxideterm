use std::{cell::RefCell, collections::HashMap, fmt, ops::Range, rc::Rc, time::Instant};

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, Entity, FocusHandle,
    GlobalElementId, InputHandler, InspectorElementId, InteractiveElement, IntoElement, Keystroke,
    LayoutId, MouseButton, Pixels, Point, SharedString, Style, Styled, TextRun, Timer,
    UTF16Selection, Window, font, point, px, rgb,
};
use oxideterm_editor_core::utf16::{
    byte_index_for_utf16, control_k_delete_end, floor_char_boundary, line_end_for_utf16_offset,
    line_range_for_utf16_offset, line_ranges_utf16, line_start_for_utf16_offset,
    next_utf16_boundary, next_word_boundary, previous_utf16_boundary, previous_word_boundary,
    replace_utf16, transpose_text_at_utf16_offset, utf16_offset_for_byte_index,
    utf16_offset_for_char_index, utf16_slice, vertical_line_navigation_destination,
    word_range_for_utf16_offset,
};

use super::WorkspaceApp;
use super::connection_monitor::HostToolsTextInput;
use super::file_manager::FileManagerInput;
use super::forwards::ForwardInput;
use super::graphics::GraphicsInput;
use super::new_connection::{
    CONNECTION_NOTES_LINE_HEIGHT, CONNECTION_NOTES_VERTICAL_PADDING, NewConnectionField,
};
use super::quick_commands::{
    QUICK_COMMAND_TEXTAREA_LINE_HEIGHT, QUICK_COMMAND_TEXTAREA_VERTICAL_PADDING, QuickCommandInput,
};
use super::session_manager::{SessionManagerInput, SessionManagerState};
use super::sftp::SftpInput;
use super::sidebar::{ai_input_line_index_for_offset, ai_input_visual_lines};
use super::terminal_git::TerminalGitPanelSection;
use oxideterm_gpui_ai::sidebar::editor::{AI_EDITOR_LINE_HEIGHT, AI_EDITOR_TEXT_SIZE};
use oxideterm_gpui_host_tools::{
    HOST_REDIS_VALUE_EDITOR_LINE_HEIGHT, HOST_REDIS_VALUE_EDITOR_VERTICAL_PADDING,
    HostToolsPlainTextImeFrame,
};
use oxideterm_gpui_settings_view::SettingsInput;
use oxideterm_gpui_ui::{
    tauri_ui_font_family,
    text_input::{
        TextInputAnchor, TextInputAnchorId, TextInputAnchorProbe, TextInputContentAlign,
        TextInputView, TextInputViewport, text_input_anchor_probe, text_input_secret_mask,
        text_input_visual_range, text_input_with_viewport_and_content_align,
    },
};
use zeroize::{Zeroize, Zeroizing};

mod focus;
mod history;
mod modal;
use history::{InputHistory, InputSnapshot};

const READ_ONLY_TEXT_EM_WIDTH: f32 = 16.0;
const READ_ONLY_TEXT_LINE_HEIGHT_ESTIMATE: f32 = 28.0;
const SECRET_IME_BMP_PROXY: char = '\u{2022}';
const SECRET_IME_ASTRAL_PROXY: char = '\u{1f512}';
const CARET_BLINK_INTERVAL: std::time::Duration = std::time::Duration::from_millis(530);

pub(super) fn secret_ime_proxy(secret: &str) -> String {
    // Preserve every UTF-16 boundary without copying secret content across the
    // Entity boundary. Editing ranges remain valid for both BMP and astral input.
    secret
        .chars()
        .map(|character| {
            if character.len_utf16() == 1 {
                SECRET_IME_BMP_PROXY
            } else {
                SECRET_IME_ASTRAL_PROXY
            }
        })
        .collect()
}

fn ime_text_snapshot(target: WorkspaceImeTarget, value: &str) -> String {
    if ime_target_is_secret(target) {
        secret_ime_proxy(value)
    } else {
        value.to_owned()
    }
}

fn session_manager_ime_text(
    session_manager: &SessionManagerState,
    input: SessionManagerInput,
) -> Option<String> {
    if session_manager.focused_input() != Some(input) {
        return None;
    }
    let value = session_manager.input_value(input)?;
    Some(ime_text_snapshot(
        WorkspaceImeTarget::SessionManager(input),
        value,
    ))
}

/// Shares layout-only text input anchors without retaining the workspace entity.
#[derive(Clone, Default)]
pub(super) struct TextInputAnchorStore {
    anchors: Rc<RefCell<HashMap<TextInputAnchorId, TextInputAnchor>>>,
    viewports: Rc<RefCell<HashMap<TextInputAnchorId, TextInputViewport>>>,
}

impl TextInputAnchorStore {
    pub(super) fn viewport(&self, id: TextInputAnchorId) -> TextInputViewport {
        self.viewports.borrow_mut().entry(id).or_default().clone()
    }

    fn rendered_viewport(&self, id: TextInputAnchorId) -> Option<TextInputViewport> {
        self.viewports.borrow().get(&id).cloned()
    }
    pub(super) fn get(&self, id: TextInputAnchorId) -> Option<TextInputAnchor> {
        self.anchors.borrow().get(&id).copied()
    }

    pub(super) fn changed(&self, anchor: TextInputAnchor) -> bool {
        self.get(anchor.id) != Some(anchor)
    }

    pub(super) fn update(&self, anchor: TextInputAnchor) {
        if self.changed(anchor) {
            // Anchor probes run during layout, so geometry updates must not
            // trigger a second render loop.
            self.anchors.borrow_mut().insert(anchor.id, anchor);
        }
    }

    pub(super) fn bounds(&self, id: TextInputAnchorId) -> Option<Bounds<Pixels>> {
        self.get(id).map(|anchor| anchor.bounds)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub(super) enum WorkspaceImeTarget {
    ReadOnlyText(u64),
    CommandPalette,
    ShortcutsModalSearch,
    ActiveSessionSearch,
    KnowledgeSearch,
    KnowledgeRename,
    TerminalCommandSenderCompact,
    TerminalCwdSearch,
    TerminalGitBranchSearch,
    TerminalGitCommitMessage,
    TerminalProjectSearch,
    TerminalBroadcastGroupName,
    TerminalCastSearch,
    HostProcessSearch,
    HostProcessRenice,
    HostServiceSearch,
    HostLogSearch,
    HostTmuxSearch,
    HostTmuxDialogInput,
    HostMuxDialog,
    HostPortSearch,
    HostScheduleSearch,
    HostFilesystemSearch,
    HostPackageSearch,
    HostContainerSearch,
    HostContainerDialog,
    HostContainerDialogRegistry,
    HostContainerRunName,
    HostContainerRunPorts,
    HostContainerRunVolumes,
    HostContainerRunCommand,
    HostRedisPassword,
    HostRedisRename,
    HostRedisSetValue,
    HostRedisSetValueField,
    HostRedisCreateKeyName,
    HostRedisCreateKeyValue,
    HostRedisCreateKeyField,
    HostRedisCreateKeyTtl,
    HostRedisTtl,
    HostRedisSearch,
    QuickCommand(QuickCommandInput),
    Settings(SettingsInput),
    SessionManager(SessionManagerInput),
    Forwards(super::TabId, ForwardInput),
    FileManager(FileManagerInput),
    Graphics(GraphicsInput),
    TabRename,
    AiModelSelectorSearch,
    AiInlinePrompt,
    AiChatInput,
    AiConversationRename,
    AiMessageEdit,
    PluginControl { key: u64, secret: bool },
    Sftp(crate::workspace::sftp::SftpSurfaceId, SftpInput),
    NewConnection(NewConnectionField),
    KeyboardInteractive(usize),
}

/// Read-only caret projection shared with render code without exposing timer writes.
#[derive(Clone, Default)]
pub(super) struct WorkspaceCaretVisibility {
    visible: Rc<std::cell::Cell<bool>>,
}

impl WorkspaceCaretVisibility {
    pub(super) fn visible(&self) -> bool {
        self.visible.get()
    }

    fn set_visible(&self, visible: bool) -> bool {
        if self.visible.get() == visible {
            return false;
        }
        self.visible.set(visible);
        true
    }
}

#[derive(Clone, Copy)]
struct CaretBlinkPause {
    target: WorkspaceImeTarget,
    until: Instant,
}

struct WorkspaceCaretState {
    active_target: Option<WorkspaceImeTarget>,
    visibility: WorkspaceCaretVisibility,
    pause: Option<CaretBlinkPause>,
    window_active_and_visible: bool,
}

impl WorkspaceCaretState {
    fn new(visibility: WorkspaceCaretVisibility) -> Self {
        visibility.visible.set(true);
        Self {
            active_target: None,
            visibility,
            pause: None,
            window_active_and_visible: true,
        }
    }

    fn set_window_active_and_visible(&mut self, active_and_visible: bool) -> bool {
        if self.window_active_and_visible == active_and_visible {
            return false;
        }
        self.window_active_and_visible = active_and_visible;
        self.visibility.set_visible(true);
        true
    }

    fn sync_active_target(&mut self, target: Option<WorkspaceImeTarget>) -> bool {
        if self.active_target == target {
            return false;
        }
        self.active_target = target;
        self.pause = self
            .pause
            .filter(|pause| Some(pause.target) == self.active_target);
        self.visibility.set_visible(true);
        true
    }

    fn show_caret(&mut self) {
        self.visibility.set_visible(true);
    }

    fn pause_settings_caret(&mut self, until: Instant) -> bool {
        let Some(target @ WorkspaceImeTarget::Settings(_)) = self.active_target else {
            return false;
        };
        self.pause = Some(CaretBlinkPause { target, until });
        self.visibility.set_visible(true);
        true
    }

    fn next_tick_delay(&self, now: Instant) -> Option<std::time::Duration> {
        if !self.window_active_and_visible {
            return None;
        }
        let target = self
            .active_target
            .filter(|target| ime_target_should_blink_caret(*target))?;
        if let Some(pause) = self
            .pause
            .filter(|pause| pause.target == target && now < pause.until)
        {
            return Some(pause.until.saturating_duration_since(now));
        }
        Some(CARET_BLINK_INTERVAL)
    }

    fn advance_tick(&mut self, now: Instant) -> bool {
        let Some(target) = self
            .active_target
            .filter(|target| ime_target_should_blink_caret(*target))
        else {
            return false;
        };
        if self
            .pause
            .is_some_and(|pause| pause.target == target && now < pause.until)
        {
            return false;
        }
        self.pause = None;
        self.visibility.set_visible(!self.visibility.visible())
    }
}

/// Owns the window-scoped caret phase and its only long-lived blink task.
pub(super) struct WorkspaceInputEntity {
    history: InputHistory,
    connection_form_presence: Option<oxideterm_gpui_ui::motion::ExitPresence>,
    caret: WorkspaceCaretState,
    blink_generation: u64,
    blink_task: Option<gpui::Task<()>>,
}

impl WorkspaceInputEntity {
    pub(super) fn new(visibility: WorkspaceCaretVisibility) -> Self {
        Self {
            history: InputHistory::default(),
            connection_form_presence: None,
            caret: WorkspaceCaretState::new(visibility),
            blink_generation: 0,
            blink_task: None,
        }
    }

    pub(super) fn sync_active_target(
        &mut self,
        target: Option<WorkspaceImeTarget>,
        cx: &mut Context<Self>,
    ) {
        if self.caret.sync_active_target(target) {
            self.restart_blink_task(cx);
        }
    }

    pub(super) fn show_caret(&mut self, cx: &mut Context<Self>) {
        self.caret.show_caret();
        self.restart_blink_task(cx);
    }

    pub(super) fn pause_settings_caret_until(&mut self, until: Instant, cx: &mut Context<Self>) {
        if self.caret.pause_settings_caret(until) {
            self.restart_blink_task(cx);
        }
    }

    pub(super) fn set_window_active_and_visible(
        &mut self,
        active_and_visible: bool,
        cx: &mut Context<Self>,
    ) {
        if self.caret.set_window_active_and_visible(active_and_visible) {
            self.restart_blink_task(cx);
            cx.notify();
        }
    }

    fn restart_blink_task(&mut self, cx: &mut Context<Self>) {
        self.blink_generation = self.blink_generation.wrapping_add(1);
        self.blink_task = None;
        if self.caret.next_tick_delay(Instant::now()).is_none() {
            return;
        }
        let generation = self.blink_generation;
        self.blink_task = Some(cx.spawn(async move |input, cx| {
            loop {
                let delay = input
                    .update(cx, |input, _cx| {
                        (input.blink_generation == generation)
                            .then(|| input.caret.next_tick_delay(Instant::now()))
                            .flatten()
                    })
                    .ok()
                    .flatten();
                let Some(delay) = delay else {
                    break;
                };
                Timer::after(delay).await;
                let should_continue = input
                    .update(cx, |input, cx| {
                        if input.blink_generation != generation {
                            return false;
                        }
                        if input.caret.advance_tick(Instant::now()) {
                            cx.notify();
                        }
                        input.caret.next_tick_delay(Instant::now()).is_some()
                    })
                    .unwrap_or(false);
                if !should_continue {
                    break;
                }
            }
        }));
    }
}

pub(super) fn workspace_ime_target_for_plain_host_tools_input(
    input: HostToolsTextInput,
) -> Option<WorkspaceImeTarget> {
    match input {
        HostToolsTextInput::ProcessSearch => Some(WorkspaceImeTarget::HostProcessSearch),
        HostToolsTextInput::ProcessRenice => Some(WorkspaceImeTarget::HostProcessRenice),
        HostToolsTextInput::ServiceSearch => Some(WorkspaceImeTarget::HostServiceSearch),
        HostToolsTextInput::LogSearch => Some(WorkspaceImeTarget::HostLogSearch),
        HostToolsTextInput::TmuxSearch => Some(WorkspaceImeTarget::HostTmuxSearch),
        HostToolsTextInput::TmuxDialog => None,
        // The shared multiplexer search reuses the tmux frame; the mux dialog
        // carries user-authored text and never crosses the plain-text boundary.
        HostToolsTextInput::MuxDialog => None,
        HostToolsTextInput::PortSearch => Some(WorkspaceImeTarget::HostPortSearch),
        HostToolsTextInput::ScheduleSearch => Some(WorkspaceImeTarget::HostScheduleSearch),
        HostToolsTextInput::FilesystemSearch => Some(WorkspaceImeTarget::HostFilesystemSearch),
        HostToolsTextInput::PackageSearch => Some(WorkspaceImeTarget::HostPackageSearch),
        HostToolsTextInput::ContainerSearch => Some(WorkspaceImeTarget::HostContainerSearch),
        HostToolsTextInput::ContainerDialog => Some(WorkspaceImeTarget::HostContainerDialog),
        HostToolsTextInput::ContainerDialogRegistry => {
            Some(WorkspaceImeTarget::HostContainerDialogRegistry)
        }
        HostToolsTextInput::ContainerRunName => Some(WorkspaceImeTarget::HostContainerRunName),
        HostToolsTextInput::ContainerRunPorts => Some(WorkspaceImeTarget::HostContainerRunPorts),
        HostToolsTextInput::ContainerRunVolumes => {
            Some(WorkspaceImeTarget::HostContainerRunVolumes)
        }
        HostToolsTextInput::ContainerRunCommand => {
            Some(WorkspaceImeTarget::HostContainerRunCommand)
        }
        HostToolsTextInput::RedisPassword => None,
        HostToolsTextInput::RedisRename => Some(WorkspaceImeTarget::HostRedisRename),
        HostToolsTextInput::RedisSetValue => Some(WorkspaceImeTarget::HostRedisSetValue),
        HostToolsTextInput::RedisSetValueField => Some(WorkspaceImeTarget::HostRedisSetValueField),
        HostToolsTextInput::RedisCreateKeyName => Some(WorkspaceImeTarget::HostRedisCreateKeyName),
        HostToolsTextInput::RedisCreateKeyValue => {
            Some(WorkspaceImeTarget::HostRedisCreateKeyValue)
        }
        HostToolsTextInput::RedisCreateKeyField => {
            Some(WorkspaceImeTarget::HostRedisCreateKeyField)
        }
        HostToolsTextInput::RedisCreateKeyTtl => Some(WorkspaceImeTarget::HostRedisCreateKeyTtl),
        HostToolsTextInput::RedisTtl => Some(WorkspaceImeTarget::HostRedisTtl),
        HostToolsTextInput::RedisSearch => Some(WorkspaceImeTarget::HostRedisSearch),
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct WorkspaceImeSelection {
    target: WorkspaceImeTarget,
    range: Range<usize>,
    reversed: bool,
}

impl WorkspaceImeSelection {
    /// Returns the moving edge that a text viewport must keep visible.
    fn active_offset(&self) -> usize {
        if self.reversed {
            self.range.start
        } else {
            self.range.end
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct WorkspaceImeDragSelection {
    target: WorkspaceImeTarget,
    anchor: usize,
}

#[derive(Eq, PartialEq)]
pub(super) struct PendingPlatformTextCommit {
    target: WorkspaceImeTarget,
    text: Zeroizing<String>,
    generation: u64,
    consumed: bool,
}

impl fmt::Debug for PendingPlatformTextCommit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PendingPlatformTextCommit")
            .field("target", &self.target)
            .field("text", &"<redacted>")
            .field("generation", &self.generation)
            .field("consumed", &self.consumed)
            .finish()
    }
}

#[derive(Eq, PartialEq)]
pub(super) struct WorkspaceImeMarkedText {
    // IME marked text is rendered in a virtual text buffer but commits into the
    // original value range that was selected when composition started.
    target: WorkspaceImeTarget,
    replacement_range: Range<usize>,
    text: Zeroizing<String>,
}

impl fmt::Debug for WorkspaceImeMarkedText {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WorkspaceImeMarkedText")
            .field("target", &self.target)
            .field("replacement_range", &self.replacement_range)
            .field("text", &"<redacted>")
            .finish()
    }
}

impl WorkspaceImeMarkedText {
    fn virtual_range(&self) -> Range<usize> {
        let marked_len = self.text.encode_utf16().count();
        self.replacement_range.start..self.replacement_range.start + marked_len
    }

    fn replace(&mut self, replacement_range: Range<usize>, text: &str) {
        // Reuse the composition allocation only after clearing its previous
        // contents, so repeated IME updates do not leave stale secret bytes.
        self.text.zeroize();
        self.text.push_str(text);
        self.replacement_range = replacement_range;
    }
}

impl WorkspaceImeTarget {
    pub(super) fn anchor_id(self) -> TextInputAnchorId {
        let id = match self {
            Self::ReadOnlyText(id) => id.wrapping_add(50_000),
            Self::CommandPalette => 4,
            Self::ShortcutsModalSearch => 5,
            Self::ActiveSessionSearch => 22,
            Self::KnowledgeSearch => 23,
            Self::KnowledgeRename => 24,
            Self::TerminalCommandSenderCompact => 2,
            Self::TerminalCwdSearch => 18,
            Self::TerminalGitBranchSearch => 17,
            Self::TerminalGitCommitMessage => 20,
            Self::TerminalProjectSearch => 19,
            Self::TerminalBroadcastGroupName => 21,
            Self::TerminalCastSearch => 3,
            Self::HostProcessSearch => 6,
            Self::HostProcessRenice => 7,
            Self::HostServiceSearch => 9,
            Self::HostLogSearch => 10,
            Self::HostTmuxSearch => 11,
            Self::HostTmuxDialogInput => 12,
            Self::HostMuxDialog => 45,
            Self::HostPortSearch => 13,
            Self::HostScheduleSearch => 14,
            Self::HostFilesystemSearch => 15,
            Self::HostPackageSearch => 16,
            Self::HostContainerSearch => 36,
            Self::HostContainerDialog => 37,
            Self::HostContainerDialogRegistry => 38,
            Self::HostContainerRunName => 41,
            Self::HostContainerRunPorts => 42,
            Self::HostContainerRunVolumes => 43,
            Self::HostContainerRunCommand => 44,
            Self::HostRedisPassword => 28,
            Self::HostRedisRename => 29,
            Self::HostRedisSetValue => 30,
            Self::HostRedisSetValueField => 35,
            Self::HostRedisCreateKeyName => 31,
            Self::HostRedisCreateKeyValue => 32,
            Self::HostRedisCreateKeyField => 33,
            Self::HostRedisCreateKeyTtl => 34,
            Self::HostRedisTtl => 39,
            Self::HostRedisSearch => 40,
            Self::QuickCommand(input) => 500 + input.anchor_key(),
            Self::Settings(input) => 1_000 + input.anchor_key(),
            Self::SessionManager(input) => 1_500 + input.anchor_key(),
            Self::Forwards(page, input) => (1_u64 << 61) | (page.0 << 12) | input.anchor_key(),
            Self::FileManager(input) => 1_800 + input.anchor_key(),
            Self::Graphics(input) => 1_875 + input.anchor_key(),
            Self::TabRename => 1_890,
            Self::AiModelSelectorSearch => 1_895,
            Self::AiInlinePrompt => 1_896,
            Self::AiChatInput => 1_897,
            Self::AiMessageEdit => 1_898,
            Self::AiConversationRename => 1_899,
            Self::PluginControl { key, .. } => key.wrapping_add(10_000),
            Self::Sftp(surface, input) => {
                (1_u64 << 62)
                    | (match surface {
                        crate::workspace::sftp::SftpSurfaceId::Sidebar => 0,
                        crate::workspace::sftp::SftpSurfaceId::Tab(id) => id.0,
                    } << 12)
                    | input.anchor_key()
            }
            Self::NewConnection(field) => 2_000 + field as u64,
            Self::KeyboardInteractive(index) => 3_000 + index as u64,
        };
        TextInputAnchorId(id)
    }
}

pub(super) struct WorkspaceImeElement {
    view: Entity<WorkspaceApp>,
    focus_handle: FocusHandle,
    window_id: gpui::WindowId,
}

impl WorkspaceImeElement {
    pub(super) fn new(
        view: Entity<WorkspaceApp>,
        focus_handle: FocusHandle,
        window_id: gpui::WindowId,
    ) -> Self {
        Self {
            view,
            focus_handle,
            window_id,
        }
    }
}

impl Element for WorkspaceImeElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = px(0.0).into();
        style.size.height = px(0.0).into();
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if self
            .view
            .read(cx)
            .active_ime_target_for_window(self.window_id, cx)
            .is_some()
        {
            window.handle_input(
                &self.focus_handle,
                WorkspaceInputHandler {
                    view: self.view.clone(),
                    fallback_bounds: bounds,
                    window_id: self.window_id,
                },
                cx,
            );
        }
    }
}

pub(super) struct WorkspaceInputHandler {
    view: Entity<WorkspaceApp>,
    fallback_bounds: Bounds<Pixels>,
    window_id: gpui::WindowId,
}

impl WorkspaceInputHandler {
    // Some editors protect server data from clipboard export but still need composition.
    fn is_password(&self, target: WorkspaceImeTarget, cx: &App) -> bool {
        match target {
            WorkspaceImeTarget::KeyboardInteractive(index) => self
                .view
                .read(cx)
                .connections
                .flow
                .read(cx)
                .keyboard_interactive_challenge()
                .and_then(|challenge| challenge.request.prompts.get(index))
                .is_none_or(|prompt| !prompt.echo),
            WorkspaceImeTarget::NewConnection(field) => field.is_secret(),
            WorkspaceImeTarget::Settings(input) => {
                input.is_secret() && input != SettingsInput::CloudSyncBasicUsername
            }
            WorkspaceImeTarget::SessionManager(input) => input.is_secret(),
            WorkspaceImeTarget::HostRedisPassword
            | WorkspaceImeTarget::PluginControl { secret: true, .. } => true,
            _ => false,
        }
    }

    fn active_ime_target(&self, cx: &App) -> Option<WorkspaceImeTarget> {
        self.view
            .read(cx)
            .active_ime_target_for_window(self.window_id, cx)
    }
}

pub(super) fn active_ime_should_defer_input_key(
    active_ime_target: bool,
    ime_composing: bool,
    keystroke: &Keystroke,
) -> bool {
    // Browser-backed inputs receive printable text through the platform text
    // owner. Page-level key handlers must not append the same character first,
    // otherwise GPUI can commit the same key again through `InputHandler`.
    active_ime_target
        && (keystroke_platform_text(keystroke).is_some()
            || (ime_composing && ime_composition_control_key(keystroke)))
}

fn keystroke_platform_text(keystroke: &Keystroke) -> Option<&str> {
    if keystroke.modifiers.platform || keystroke.modifiers.control {
        return None;
    }

    keystroke
        .key_char
        .as_deref()
        .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
}

fn ime_composition_control_key(keystroke: &Keystroke) -> bool {
    !keystroke.modifiers.platform
        && !keystroke.modifiers.control
        && !keystroke.modifiers.alt
        && matches!(keystroke.key.as_str(), "enter" | "space" | " ")
}

pub(super) fn keystroke_uses_text_edit_modifier(keystroke: &Keystroke) -> bool {
    if cfg!(target_os = "macos") {
        // On macOS, Ctrl+letter is a distinct text-editing chord and must not
        // be treated as Command+letter.
        keystroke.modifiers.platform
    } else {
        // Windows and Linux users expect Ctrl+A/C/X/V for ordinary text fields.
        keystroke.modifiers.platform || keystroke.modifiers.control
    }
}

fn input_history_action(keystroke: &Keystroke, target: Option<WorkspaceImeTarget>) -> Option<bool> {
    target.filter(|target| !ime_target_is_read_only(*target))?;
    if !keystroke_uses_text_edit_modifier(keystroke) || keystroke.modifiers.alt {
        return None;
    }
    match keystroke.key.as_str() {
        "z" => Some(keystroke.modifiers.shift),
        "y" if !cfg!(target_os = "macos") && !keystroke.modifiers.shift => Some(true),
        _ => None,
    }
}

impl InputHandler for WorkspaceInputHandler {
    fn text_input_configuration(
        &mut self,
        _: &mut Window,
        cx: &mut App,
    ) -> gpui::TextInputConfiguration {
        gpui::TextInputConfiguration {
            secure: self
                .active_ime_target(cx)
                .is_some_and(|target| self.is_password(target, cx)),
            ..Default::default()
        }
    }

    fn paste(&mut self, item: ClipboardItem, _: &mut Window, cx: &mut App) {
        if let Some(target) = self.active_ime_target(cx) {
            self.view
                .update(cx, |view, cx| view.paste_text_input_item(target, item, cx));
        }
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<UTF16Selection> {
        let target = self.active_ime_target(cx)?;
        self.view.update(cx, |view, cx| {
            view.text_for_ime_target(target, cx).map(|text| {
                let text_len = text.encode_utf16().count();
                let (range, reversed) =
                    if let Some(selection) = view.ime_selection_for_target(target) {
                        (selection.range, selection.reversed)
                    } else {
                        match target {
                            _ if view.selected_ime_target == Some(target) => (0..text_len, false),
                            WorkspaceImeTarget::NewConnection(field)
                                if view
                                    .connection_form_state(cx)
                                    .form
                                    .as_ref()
                                    .is_some_and(|form| form.selected_field == Some(field)) =>
                            {
                                (0..text_len, false)
                            }
                            _ => (text_len..text_len, false),
                        }
                    };
                UTF16Selection { range, reversed }
            })
        })
    }

    fn marked_text_range(&mut self, _window: &mut Window, cx: &mut App) -> Option<Range<usize>> {
        let target = self.active_ime_target(cx)?;
        self.view.update(cx, |view, cx| {
            let marked = view.marked_text_state_for_target(target, cx)?;
            (!marked.text.is_empty()).then(|| marked.virtual_range())
        })
    }

    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<String> {
        let target = self.active_ime_target(cx)?;
        self.view.update(cx, |view, cx| {
            let text = view.ime_text_with_marked_text_for_target(target, cx)?;
            let end = text.encode_utf16().count();
            let clamped = range_utf16.start.min(end)..range_utf16.end.min(end);
            *adjusted_range = Some(clamped.clone());
            Some(utf16_slice(&text, clamped))
        })
    }

    fn replace_text_in_range(
        &mut self,
        replacement_range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut App,
    ) {
        let Some(target) = self.active_ime_target(cx) else {
            return;
        };
        let _ = self.view.update(cx, |view, cx| {
            view.replace_platform_ime_text(target, replacement_range, text, cx);
        });
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _new_selected_range: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut App,
    ) {
        let Some(target) = self.active_ime_target(cx) else {
            return;
        };
        if self.is_password(target, cx) {
            return;
        }
        let _ = self.view.update(cx, |view, cx| {
            if new_text.is_empty() {
                if let Some(marked) = view.ime_marked_text.take() {
                    view.notify_ime_target(marked.target, cx);
                }
                return;
            }
            let replacement_range =
                view.marked_text_replacement_range_for_platform_range(target, range_utf16, cx);
            if let Some(marked) = view
                .ime_marked_text
                .as_mut()
                .filter(|marked| marked.target == target)
            {
                marked.replace(replacement_range.clone(), new_text);
            } else {
                view.ime_marked_text = Some(WorkspaceImeMarkedText {
                    target,
                    replacement_range: replacement_range.clone(),
                    // Composition may contain a password or token. The marked
                    // owner zeroizes it on replacement, cancellation, or release.
                    text: Zeroizing::new(new_text.to_string()),
                });
            }
            view.set_ime_selection_from_anchor(
                target,
                replacement_range.start,
                replacement_range.end,
            );
            view.notify_ime_target(target, cx);
        });
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut App) {
        let _ = self.view.update(cx, |view, cx| {
            if let Some(marked) = view.ime_marked_text.take() {
                view.notify_ime_target(marked.target, cx);
            }
        });
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Bounds<Pixels>> {
        let target = self.active_ime_target(cx)?;
        self.view.update(cx, |view, cx| {
            let bounds = view
                .text_input_anchors
                .bounds(target.anchor_id())
                .unwrap_or(self.fallback_bounds);
            if target == WorkspaceImeTarget::AiMessageEdit {
                let text = view.ime_text_with_marked_text_for_target(target, cx)?;
                let lines = view.ai_editor_visual_lines(target, &text, cx);
                let index = ai_input_line_index_for_offset(&lines, range_utf16.end);
                let range = lines[index].utf16_range();
                let line = utf16_slice(&text, range.clone());
                let byte = byte_index_for_utf16(&line, range_utf16.end.saturating_sub(range.start));
                let x = view.shape_ime_text(target, &line, window).x_for_index(byte);
                let scroll = view
                    .ai
                    .state
                    .read(cx)
                    .chat_ui()
                    .editing_message_scroll
                    .offset()
                    .y;
                return Some(Bounds {
                    origin: point(
                        bounds.left() + x,
                        (bounds.top() + scroll + px((index + 1) as f32 * AI_EDITOR_LINE_HEIGHT))
                            .clamp(bounds.top(), bounds.bottom()),
                    ),
                    size: gpui::size(
                        px(view.tokens.metrics.form_caret_width),
                        px(AI_EDITOR_LINE_HEIGHT),
                    ),
                });
            }
            let viewport = match target {
                WorkspaceImeTarget::QuickCommand(input) => {
                    Some(view.terminal.read(cx).quick_commands.input_viewport(input))
                }
                WorkspaceImeTarget::TerminalCommandSenderCompact => view
                    .terminal_command_sender
                    .read(cx)
                    .active_compact_viewport(),
                _ => view
                    .text_input_anchors
                    .rendered_viewport(target.anchor_id()),
            };
            if let Some(viewport) = viewport {
                let byte_index = match view.ime_rendered_geometry_text(target, cx) {
                    // The rectangle must be measured on the bytes this
                    // viewport painted, and these dialog inputs paint their
                    // plaintext draft.
                    Some(draft) => byte_index_for_utf16(draft.as_str(), range_utf16.end),
                    None => {
                        let visible_text = view.ime_text_with_marked_text_for_target(target, cx)?;
                        let secret = ime_geometry_uses_secret_mask(target);
                        let visual_offset = text_input_visual_range(
                            &visible_text,
                            secret,
                            range_utf16.end..range_utf16.end,
                        )
                        .end;
                        let display = if secret {
                            text_input_secret_mask(&visible_text)
                        } else {
                            visible_text
                        };
                        byte_index_for_utf16(&display, visual_offset)
                    }
                };
                if let Some(caret_bounds) = viewport.caret_bounds_for_byte_index(
                    byte_index,
                    px(view.tokens.metrics.form_caret_width),
                    px(view.tokens.metrics.form_caret_height),
                ) {
                    // Keep the platform candidate window aligned with the scrolled caret.
                    return Some(caret_bounds);
                }
            }
            Some(Bounds {
                origin: bounds.origin + point(px(0.0), bounds.size.height),
                size: bounds.size,
            })
        })
    }

    fn character_index_for_point(
        &mut self,
        point: gpui::Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<usize> {
        let target = self.active_ime_target(cx)?;
        self.view.update(cx, |view, cx| {
            view.ime_index_for_position(target, point, window, cx)
        })
    }

    fn apple_press_and_hold_enabled(&mut self) -> bool {
        false
    }
}

impl WorkspaceApp {
    pub(super) fn connections_ime_frame(
        &self,
        input: oxideterm_gpui_connections::views::ConnectionsInput,
        cx: &App,
    ) -> oxideterm_gpui_connections::views::ConnectionImeFrame {
        use oxideterm_gpui_connections::views::ConnectionsInput;

        let target = match input {
            ConnectionsInput::Form(field) => WorkspaceImeTarget::NewConnection(field),
            ConnectionsInput::KeyboardInteractive(index) => {
                WorkspaceImeTarget::KeyboardInteractive(index)
            }
        };
        self.connection_ime_frame_for_target(target, cx)
    }

    pub(super) fn connection_ime_frame_for_target(
        &self,
        target: WorkspaceImeTarget,
        cx: &App,
    ) -> oxideterm_gpui_connections::views::ConnectionImeFrame {
        use oxideterm_gpui_connections::views::ConnectionImeFrame;
        let anchor_id = target.anchor_id();
        let anchors = self.text_input_anchors.clone();
        ConnectionImeFrame {
            anchor_id,
            viewport: anchors.viewport(anchor_id),
            caret_visible: self.input_caret.visible(),
            selected_range: self.ime_selected_range_for_target(target, cx),
            active_offset: self
                .ime_selection_for_target(target)
                .map(|selection| selection.active_offset()),
            marked_text: self
                .marked_text_for_target(target, cx)
                .map(|text| zeroize::Zeroizing::new(text.to_owned())),
            marked_range: self.ime_marked_virtual_range_for_target(target, cx),
            notes_with_composition: matches!(
                target,
                WorkspaceImeTarget::NewConnection(NewConnectionField::Notes)
            )
            .then(|| self.ime_text_with_marked_text_for_target(target, cx))
            .flatten(),
            update_anchor: Rc::new(move |anchor| anchors.update(anchor)),
        }
    }

    pub(in crate::workspace) fn forwards_ime_frame(
        &self,
        page: super::TabId,
        input: ForwardInput,
        cx: &App,
    ) -> Option<oxideterm_gpui_forwards::ForwardsImeFrame> {
        let target = WorkspaceImeTarget::Forwards(page, input);
        let anchor = target.anchor_id();
        let anchors = self.text_input_anchors.clone();
        Some(oxideterm_gpui_forwards::ForwardsImeFrame {
            anchor,
            viewport: anchors.viewport(anchor),
            active_offset: self
                .ime_selection_for_target(target)
                .map(|selection| selection.active_offset()),
            selection: self.ime_selected_range_for_target(target, cx),
            composition: self.marked_text_for_target(target, cx).map(str::to_owned),
            caret_visible: self.input_caret.visible(),
            place_anchor: Rc::new(move |anchor| anchors.update(anchor)),
        })
    }

    pub(super) fn settings_ime_frame<'a>(
        &'a self,
        input: SettingsInput,
        value: &'a str,
        focused: bool,
        cx: &App,
    ) -> oxideterm_gpui_settings_view::components::SettingsImeFrame<'a> {
        let target = WorkspaceImeTarget::Settings(input);
        let anchor_id = target.anchor_id();
        let anchors = self.text_input_anchors.clone();
        oxideterm_gpui_settings_view::components::SettingsImeFrame {
            input,
            value,
            focused,
            caret_visible: self.input_caret.visible(),
            selected_range: self.ime_selected_range_for_target(target, cx),
            active_offset: self
                .ime_selection_for_target(target)
                .map(|selection| selection.active_offset()),
            marked_text: self.marked_text_for_target(target, cx),
            anchor_id,
            viewport: anchors.viewport(anchor_id),
            update_anchor: Rc::new(move |anchor| anchors.update(anchor)),
        }
    }

    pub(in crate::workspace) fn workspace_text_input(
        &self,
        target: WorkspaceImeTarget,
        view: TextInputView<'_>,
    ) -> gpui::Div {
        self.workspace_text_input_with_align(target, view, TextInputContentAlign::Start)
    }

    pub(in crate::workspace) fn workspace_text_input_with_align(
        &self,
        target: WorkspaceImeTarget,
        view: TextInputView<'_>,
        align: TextInputContentAlign,
    ) -> gpui::Div {
        let active = self
            .ime_selection_for_target(target)
            .map(|selection| selection.active_offset());
        text_input_with_viewport_and_content_align(
            &self.tokens,
            view,
            align,
            &self.text_input_anchors.viewport(target.anchor_id()),
            active,
        )
    }

    pub(super) fn defer_active_ime_key(
        &mut self,
        keystroke: &Keystroke,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(target) =
            self.active_ime_target_for_window(window.window_handle().window_id(), cx)
        else {
            return false;
        };
        if self.marked_text_state_for_target(target, cx).is_some()
            && ime_composition_control_key(keystroke)
        {
            return true;
        }
        let Some(text) = keystroke_platform_text(keystroke) else {
            return false;
        };

        let generation = self.next_platform_text_commit_generation;
        self.next_platform_text_commit_generation =
            self.next_platform_text_commit_generation.wrapping_add(1);
        self.pending_platform_text_commit = Some(PendingPlatformTextCommit {
            target,
            // The duplicate marker survives one event turn and therefore owns
            // a zeroizing copy regardless of the active input classification.
            text: Zeroizing::new(text.to_string()),
            generation,
            consumed: false,
        });

        // GPUI/macOS can deliver the same printable key through both keydown and
        // InputHandler in one event turn. Keep the marker scoped to this turn so
        // repeated literal input such as "aa" still inserts both characters.
        cx.defer_in(window, move |this, _window, _cx| {
            if this
                .pending_platform_text_commit
                .as_ref()
                .is_some_and(|pending| pending.generation == generation)
            {
                this.pending_platform_text_commit = None;
            }
        });

        true
    }

    pub(super) fn update_text_input_anchor(
        &mut self,
        anchor: TextInputAnchor,
        cx: &mut Context<Self>,
    ) {
        let edit_width_changed = anchor.id == WorkspaceImeTarget::AiMessageEdit.anchor_id()
            && self
                .text_input_anchors
                .bounds(anchor.id)
                .map(|bounds| bounds.size.width)
                != Some(anchor.bounds.size.width);
        self.text_input_anchors.update(anchor);
        if edit_width_changed {
            cx.notify();
        }
    }

    /// Applies the shared pointer, focus, selection, and anchor behavior for a
    /// Workspace-owned single-line input without taking ownership of its text.
    pub(super) fn text_input_with_workspace_ime<E>(
        &self,
        target: WorkspaceImeTarget,
        input: E,
        prepare_focus: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> TextInputAnchorProbe
    where
        E: IntoElement + InteractiveElement + Styled,
    {
        let anchors = self.text_input_anchors.clone();
        text_input_anchor_probe(
            target.anchor_id(),
            input
                .cursor(CursorStyle::IBeam)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                        // Domain state must identify the active input before the
                        // shared IME resolves its text and selection geometry.
                        prepare_focus(this, cx);
                        this.ime_marked_text = None;
                        window.focus(&this.focus_handle, cx);
                        this.begin_ime_selection_from_mouse_down(target, event, window, cx);
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_move(
                    cx.listener(|this, event: &gpui::MouseMoveEvent, window, cx| {
                        this.update_ime_selection_drag_from_mouse_move(event, window, cx);
                    }),
                ),
            move |anchor, _window, _cx| {
                // Geometry is frame-local layout state and does not require a
                // WorkspaceApp update or an additional render notification.
                anchors.update(anchor);
            },
        )
    }

    pub(super) fn sftp_input_ime(
        &self,
        surface: super::sftp::SftpSurfaceId,
        input: SftpInput,
        cx: &App,
    ) -> oxideterm_gpui_sftp::SftpDialogIme {
        let target = WorkspaceImeTarget::Sftp(surface, input);
        let anchor_id = target.anchor_id();
        let anchors = self.text_input_anchors.clone();
        oxideterm_gpui_sftp::SftpDialogIme {
            field: None,
            anchor_id,
            viewport: anchors.viewport(anchor_id),
            caret_visible: self.input_caret.visible(),
            selected_range: self.ime_selected_range_for_target(target, cx),
            active_offset: self
                .ime_selection_for_target(target)
                .map(|selection| selection.active_offset()),
            marked_text: self.marked_text_for_target(target, cx).map(str::to_owned),
            update_anchor: Rc::new(move |anchor| anchors.update(anchor)),
        }
    }

    pub(super) fn host_tools_plain_text_ime_frame(
        &self,
        input: HostToolsTextInput,
        cx: &App,
    ) -> Option<HostToolsPlainTextImeFrame> {
        // Dialog commands may contain secrets and stay on the zeroizing input path.
        let target = workspace_ime_target_for_plain_host_tools_input(input)?;
        let anchor_id = target.anchor_id();
        let anchors = self.text_input_anchors.clone();
        Some(HostToolsPlainTextImeFrame {
            input,
            anchor_id,
            viewport: anchors.viewport(anchor_id),
            caret_visible: self.input_caret.visible(),
            selected_range: self.ime_selected_range_for_target(target, cx),
            active_offset: self
                .ime_selection_for_target(target)
                .map(|selection| selection.active_offset()),
            marked_text: self.marked_text_for_target(target, cx).map(str::to_owned),
            update_anchor: Rc::new(move |anchor| anchors.update(anchor)),
        })
    }

    pub(super) fn show_active_input_caret(&mut self, cx: &mut Context<Self>) {
        self.workspace_input
            .update(cx, |input, cx| input.show_caret(cx));
    }

    pub(super) fn notify_ime_target(&self, target: WorkspaceImeTarget, cx: &mut Context<Self>) {
        match target {
            WorkspaceImeTarget::HostProcessSearch
            | WorkspaceImeTarget::HostProcessRenice
            | WorkspaceImeTarget::HostServiceSearch
            | WorkspaceImeTarget::HostLogSearch
            | WorkspaceImeTarget::HostTmuxSearch
            | WorkspaceImeTarget::HostPortSearch
            | WorkspaceImeTarget::HostScheduleSearch
            | WorkspaceImeTarget::HostFilesystemSearch
            | WorkspaceImeTarget::HostPackageSearch
            | WorkspaceImeTarget::HostContainerSearch
            | WorkspaceImeTarget::HostRedisSearch
            | WorkspaceImeTarget::HostRedisPassword => {
                App::notify(cx, self.host_tools_panel.entity_id());
                return;
            }
            WorkspaceImeTarget::HostContainerDialog
            | WorkspaceImeTarget::HostContainerDialogRegistry
            | WorkspaceImeTarget::HostContainerRunName
            | WorkspaceImeTarget::HostContainerRunPorts
            | WorkspaceImeTarget::HostContainerRunVolumes
            | WorkspaceImeTarget::HostContainerRunCommand
            | WorkspaceImeTarget::HostTmuxDialogInput
            | WorkspaceImeTarget::HostMuxDialog
            | WorkspaceImeTarget::HostRedisRename
            | WorkspaceImeTarget::HostRedisTtl
            | WorkspaceImeTarget::HostRedisSetValue
            | WorkspaceImeTarget::HostRedisSetValueField
            | WorkspaceImeTarget::HostRedisCreateKeyName
            | WorkspaceImeTarget::HostRedisCreateKeyValue
            | WorkspaceImeTarget::HostRedisCreateKeyField
            | WorkspaceImeTarget::HostRedisCreateKeyTtl => {
                App::notify(cx, self.host_tool_dialogs.entity_id());
                return;
            }
            WorkspaceImeTarget::CommandPalette => {
                App::notify(cx, self.palette_surface.entity_id());
                return;
            }
            WorkspaceImeTarget::AiModelSelectorSearch => {
                App::notify(cx, self.ai.model_picker.menu.entity_id());
                return;
            }
            WorkspaceImeTarget::AiInlinePrompt => {
                App::notify(cx, self.ai.inline_panel.entity_id());
                return;
            }
            _ => {}
        }
        if let WorkspaceImeTarget::ReadOnlyText(group) = target
            && self.notify_knowledge_preview_selection(group, cx)
        {
            return;
        }
        if let WorkspaceImeTarget::Forwards(tab, _) = target {
            if let Some(state) = self.forwarding.read(cx).page_state(tab) {
                App::notify(cx, state.entity_id());
            }
            return;
        }
        if matches!(
            target,
            WorkspaceImeTarget::KnowledgeSearch | WorkspaceImeTarget::KnowledgeRename
        ) {
            App::notify(cx, self.knowledge_workspace.view.entity_id());
            return;
        }
        if let WorkspaceImeTarget::SessionManager(input) = target {
            self.connections.notify_manager_input(input, cx);
            return;
        }
        if matches!(target, WorkspaceImeTarget::NewConnection(_)) {
            self.connections.notify_form_input(cx);
            return;
        }
        if matches!(target, WorkspaceImeTarget::KeyboardInteractive(_)) {
            self.connections.notify_input(cx);
            return;
        }
        if let WorkspaceImeTarget::Sftp(surface, input) = target {
            if self.has_sftp_surface(surface) {
                let _scope = self.enter_sftp_surface(surface);
                let ime = self.sftp_input_ime(surface, input, cx);
                self.sftp_view()
                    .update(cx, |state, cx| state.refresh_ime(input, ime, cx));
            }
            return;
        }
        if let WorkspaceImeTarget::Settings(input) = target
            && self.settings_views.notify_input(input, cx)
        {
            return;
        }
        cx.notify();
    }

    pub(super) fn active_ime_target(&self, cx: &App) -> Option<WorkspaceImeTarget> {
        if !self.app_lock.locked
            && self
                .window_registry
                .handle_for_role(super::window_registry::WindowRole::Main)
                .is_some_and(|main| {
                    cx.active_window()
                        .is_none_or(|active| active.window_id() == main.window_id())
                })
            && let Some(owner) = self.active_window_modal_owner(cx)
        {
            return self.modal_ime_target(owner, cx);
        }
        if self.app_lock.locked {
            return Some(WorkspaceImeTarget::Settings(
                SettingsInput::AppLockCurrentPassword,
            ));
        }
        if self.app_lock.dialog.is_some()
            && let Some(input) = self.focused_settings_input
            && matches!(
                input,
                SettingsInput::AppLockCurrentPassword
                    | SettingsInput::AppLockNewPassword
                    | SettingsInput::AppLockConfirmPassword
            )
        {
            return Some(WorkspaceImeTarget::Settings(input));
        }
        if self
            .knowledge_input_owner(WorkspaceImeTarget::KnowledgeRename, cx)
            .is_some()
        {
            return Some(WorkspaceImeTarget::KnowledgeRename);
        }
        if self.tab_rename_dialog.is_some() {
            // The blocking rename dialog owns text input ahead of background surfaces.
            return Some(WorkspaceImeTarget::TabRename);
        }
        if let Some(focused_prompt) = self
            .connections
            .flow
            .read(cx)
            .focused_keyboard_interactive_prompt()
        {
            return Some(WorkspaceImeTarget::KeyboardInteractive(focused_prompt));
        }

        if let Some(form) = self.connection_form_state(cx).form.as_ref()
            && form.field_focused
        {
            // Saved passwords expose an empty draft until edited. Keep that draft on the
            // shared input path from the first character so text and caret advance together.
            return Some(WorkspaceImeTarget::NewConnection(form.focused_field));
        }

        if let Some(input) = self.focused_oxide_dialog_input(cx) {
            // Oxide import/export dialogs are workspace-level overlays, so
            // their focused field takes priority over the underlying surface.
            return Some(WorkspaceImeTarget::SessionManager(input));
        }

        let settings_tab_visible = self
            .keyboard_content_tab(cx)
            .is_some_and(|tab| tab.kind == oxideterm_workspace::TabKind::Settings);
        let onboarding_tab_visible = self
            .keyboard_content_tab(cx)
            .is_some_and(|tab| tab.kind == oxideterm_workspace::TabKind::Onboarding);
        let onboarding_input_visible = self.onboarding.open
            && (!self.onboarding.disclaimer_accepted || onboarding_tab_visible);
        // Knowledge dialogs may be owned by a detached Knowledge or Settings window. The focused
        // window's WorkspaceImeElement decides which native window receives the shared draft.
        let knowledge_dialog_visible = self
            .knowledge_page(cx)
            .read(cx)
            .knowledge_create_dialog_open()
            || self
                .knowledge_page(cx)
                .read(cx)
                .knowledge_document_dialog_open();
        if (settings_tab_visible || onboarding_input_visible)
            && let Some(input) = self
                .settings_workspace
                .read(cx)
                .settings_entity_focused_input()
        {
            return Some(WorkspaceImeTarget::Settings(input));
        }
        if settings_tab_visible || knowledge_dialog_visible {
            if let Some(input) = self.knowledge_page(cx).read(cx).focused_settings_input() {
                return Some(WorkspaceImeTarget::Settings(input));
            }
        }

        if (self.selected_ime_target == Some(WorkspaceImeTarget::KnowledgeSearch)
            || self
                .selected_ime_range
                .as_ref()
                .is_some_and(|selection| selection.target == WorkspaceImeTarget::KnowledgeSearch))
            && self
                .knowledge_input_owner(WorkspaceImeTarget::KnowledgeSearch, cx)
                .is_some_and(|owner| {
                    let main = self
                        .window_registry
                        .handle_for_role(super::window_registry::WindowRole::Main);
                    !main.is_some_and(|handle| handle.window_id() == owner)
                        || self
                            .keyboard_content_tab(cx)
                            .is_some_and(|tab| tab.kind == oxideterm_workspace::TabKind::Knowledge)
                })
        {
            return Some(WorkspaceImeTarget::KnowledgeSearch);
        }

        if self.session_search_open
            && !self.rails.left.collapsed()
            && !self.session_sort_menu_open
            && self.chrome_menu.is_none()
            && self.context_tools_menu.is_none()
            && self.effective_sidebar_panel_section() == super::SidebarSection::Sessions
            && (self.selected_ime_target == Some(WorkspaceImeTarget::ActiveSessionSearch)
                || self.selected_ime_range.as_ref().is_some_and(|selection| {
                    selection.target == WorkspaceImeTarget::ActiveSessionSearch
                }))
        {
            return Some(WorkspaceImeTarget::ActiveSessionSearch);
        }

        let legacy_settings_input_visible = settings_tab_visible
            || onboarding_input_visible
            || knowledge_dialog_visible
            || self.keyboard_content_tab(cx).is_some_and(|tab| {
                matches!(
                    tab.kind,
                    oxideterm_workspace::TabKind::CloudSync
                        | oxideterm_workspace::TabKind::PluginManager
                )
            });
        if legacy_settings_input_visible && let Some(input) = self.focused_settings_input {
            return Some(WorkspaceImeTarget::Settings(input));
        }

        if self.command_palette.read(cx).is_open() {
            return Some(WorkspaceImeTarget::CommandPalette);
        }

        if self.shortcuts_modal.open {
            return Some(WorkspaceImeTarget::ShortcutsModalSearch);
        }

        let quick_command_manager_input = {
            let quick_commands = &self.terminal.read(cx).quick_commands;
            quick_commands
                .manager_open()
                .then(|| quick_commands.focused_input())
                .flatten()
        };
        if let Some(input) = quick_command_manager_input {
            // The workspace manager owns IME independently from the compact
            // terminal launcher, which deliberately keeps `open` false.
            // Command text uses an entity editor with its own platform input handler.
            return (input != QuickCommandInput::CommandText)
                .then_some(WorkspaceImeTarget::QuickCommand(input));
        }

        if self.host_tools_visibility(cx).main_window_is_visible()
            && let Some(input) = self.host_tools.read(cx).ui.focused_input
        {
            return Some(modal::host_target(input));
        }

        let terminal_tab_visible = self.keyboard_content_tab(cx).is_some_and(is_terminal_tab);
        if terminal_tab_visible {
            let panel_focused = self.terminal_tools.read(cx).command_panel_input_focused;
            if panel_focused
                && self
                    .terminal
                    .read(cx)
                    .broadcast
                    .broadcast_group_editor()
                    .is_some()
            {
                return Some(WorkspaceImeTarget::TerminalBroadcastGroupName);
            }
            let quick_command_input = {
                let quick_commands = &self.terminal.read(cx).quick_commands;
                quick_commands
                    .is_open()
                    .then(|| quick_commands.focused_input())
                    .flatten()
            };
            if let Some(input) = quick_command_input {
                return Some(WorkspaceImeTarget::QuickCommand(input));
            }

            if panel_focused && self.terminal_tools.read(cx).cwd_picker_open() {
                return Some(WorkspaceImeTarget::TerminalCwdSearch);
            }

            if panel_focused && self.terminal_tools.read(cx).git_panel_open() {
                return match self.terminal_tools.read(cx).git_panel_active_section() {
                    TerminalGitPanelSection::Branches => {
                        Some(WorkspaceImeTarget::TerminalGitBranchSearch)
                    }
                    TerminalGitPanelSection::Changes => {
                        Some(WorkspaceImeTarget::TerminalGitCommitMessage)
                    }
                    _ => None,
                };
            }

            if panel_focused && self.terminal_tools.read(cx).project_panel_open() {
                return Some(WorkspaceImeTarget::TerminalProjectSearch);
            }
        }

        if let Some(input) = self.active_session_manager_input(cx) {
            return Some(WorkspaceImeTarget::SessionManager(input));
        }

        if let Some(page) = self.forwarding.read(cx).page_id()
            && self.tab_host.read(cx).surface_is_visible(page)
            && let Some(input) = self
                .forwarding
                .read(cx)
                .page_for(page, cx)
                .and_then(|state| state.focused_input())
        {
            return Some(WorkspaceImeTarget::Forwards(page, input));
        }

        if self
            .keyboard_content_tab(cx)
            .is_some_and(|tab| tab.kind == oxideterm_workspace::TabKind::FileManager)
            && let Some(input) = self.file_manager.read(cx).focused_input()
        {
            return Some(WorkspaceImeTarget::FileManager(input));
        }

        if self
            .keyboard_content_tab(cx)
            .is_some_and(|tab| tab.kind == oxideterm_workspace::TabKind::Graphics)
            && let Some(input) = self.graphics.read(cx).focused_input()
        {
            return Some(WorkspaceImeTarget::Graphics(input));
        }

        if self.visible_sftp_remote_id(cx).is_some()
            && let Some(input) = self.sftp_view().read(cx).focused_input()
        {
            // The input owner may be a full SFTP tab or the embedded terminal
            // sidebar; visibility, not the active tab kind, defines ownership.
            return Some(WorkspaceImeTarget::Sftp(self.sftp_surface_id(), input));
        }

        let terminal_inline_panel = self.ai.state.read(cx).terminal_inline_panel();
        if (self.ai_sidebar_visible() || terminal_inline_panel.open)
            && self.ai.state.read(cx).model_selector_open()
            && self.ai.state.read(cx).model_selector_search_focused()
        {
            return Some(WorkspaceImeTarget::AiModelSelectorSearch);
        }

        if terminal_inline_panel.open && terminal_inline_panel.prompt_focused {
            return Some(WorkspaceImeTarget::AiInlinePrompt);
        }

        if self.ai_sidebar_visible()
            && self
                .ai
                .state
                .read(cx)
                .chat_ui()
                .renaming_conversation_id
                .is_some()
            && self
                .ai
                .state
                .read(cx)
                .chat_ui()
                .renaming_conversation_focused
        {
            return Some(WorkspaceImeTarget::AiConversationRename);
        }

        if self.ai_sidebar_visible() && self.ai.state.read(cx).chat_ui().input_focused {
            return Some(WorkspaceImeTarget::AiChatInput);
        }

        if self.ai_sidebar_visible()
            && self
                .ai
                .state
                .read(cx)
                .chat_ui()
                .editing_message_id
                .is_some()
            && self.ai.state.read(cx).chat_ui().editing_message_focused
        {
            return Some(WorkspaceImeTarget::AiMessageEdit);
        }

        if let Some(key) = self.plugin_ui_state(cx).focused_input
            && self.native_plugin_ui_control_is_visible(key, cx)
        {
            let secret = self
                .plugin_ui_state(cx)
                .context(key)
                .is_some_and(|context| context.control_kind == "password");
            return Some(WorkspaceImeTarget::PluginControl { key, secret });
        }

        if terminal_tab_visible && self.terminal.read(cx).cast_search_focused() {
            return Some(WorkspaceImeTarget::TerminalCastSearch);
        }

        // Entering the sender blurs the other fields. Any field focused since then
        // owns input immediately, even before the next frame updates the caret.
        if terminal_tab_visible && self.terminal_command_sender.read(cx).compact_focused() {
            return Some(WorkspaceImeTarget::TerminalCommandSenderCompact);
        }

        if let Some(selection) = self.selected_ime_range.as_ref()
            && matches!(selection.target, WorkspaceImeTarget::ReadOnlyText(_))
        {
            return Some(selection.target);
        }

        if let Some(target @ WorkspaceImeTarget::ReadOnlyText(_)) = self.selected_ime_target {
            return Some(target);
        }

        // Terminal search editors own their platform input handler and composition.
        None
    }

    pub(super) fn active_ime_target_for_window(
        &self,
        window_id: gpui::WindowId,
        cx: &App,
    ) -> Option<WorkspaceImeTarget> {
        let target = self.active_ime_target(cx)?;
        if let WorkspaceImeTarget::Forwards(page, _) = target {
            let owner = self
                .tab_host
                .read(cx)
                .detached_window_handle(page)
                .or_else(|| {
                    self.window_registry
                        .handle_for_role(super::window_registry::WindowRole::Main)
                });
            if owner.is_none_or(|handle| handle.window_id() != window_id) {
                return None;
            }
        }
        if let WorkspaceImeTarget::Sftp(surface, _) = target {
            if self.sftp_surface_window(surface, cx) != Some(window_id) {
                return None;
            }
        }
        if target == WorkspaceImeTarget::AiInlinePrompt
            && self.terminal_ai_inline_window(cx) != Some(window_id)
        {
            return None;
        }
        if matches!(
            target,
            WorkspaceImeTarget::KnowledgeSearch | WorkspaceImeTarget::KnowledgeRename
        ) {
            if self.knowledge_input_owner(target, cx) != Some(window_id) {
                return None;
            }
            let main_window = self
                .window_registry
                .handle_for_role(super::window_registry::WindowRole::Main);
            if main_window.is_some_and(|handle| handle.window_id() == window_id)
                && !self
                    .keyboard_content_tab(cx)
                    .is_some_and(|tab| tab.kind == oxideterm_workspace::TabKind::Knowledge)
            {
                return None;
            }
        }
        if matches!(
            target,
            WorkspaceImeTarget::Settings(SettingsInput::KnowledgeDocumentTitle)
        ) && !self
            .knowledge_page(cx)
            .read(cx)
            .knowledge_document_dialog_owned_by(window_id)
        {
            return None;
        }
        Some(target)
    }

    pub(super) fn marked_text_for_target(
        &self,
        target: WorkspaceImeTarget,
        cx: &App,
    ) -> Option<&str> {
        self.marked_text_state_for_target(target, cx)
            .map(|marked| marked.text.as_str())
    }

    fn marked_text_state_for_target(
        &self,
        target: WorkspaceImeTarget,
        cx: &App,
    ) -> Option<&WorkspaceImeMarkedText> {
        self.ime_marked_text.as_ref().filter(|marked| {
            marked.target == target
                && self.active_ime_target(cx) == Some(target)
                && !marked.text.is_empty()
        })
    }

    pub(super) fn ime_selected_range_for_target(
        &self,
        target: WorkspaceImeTarget,
        cx: &App,
    ) -> Option<Range<usize>> {
        self.ime_selection_range_for_target(target, cx)
    }

    pub(in crate::workspace) fn ime_active_offset_for_target(
        &self,
        target: WorkspaceImeTarget,
        cx: &App,
    ) -> Option<usize> {
        self.ime_selection_for_target(target)
            .map(|selection| selection.active_offset())
            .or_else(|| {
                self.ime_selection_range_for_target(target, cx)
                    .map(|range| range.end)
            })
    }

    pub(super) fn ime_selection_range_for_target(
        &self,
        target: WorkspaceImeTarget,
        cx: &App,
    ) -> Option<Range<usize>> {
        self.ime_selection_for_target(target)
            .map(|selection| selection.range)
            .or_else(|| {
                if self.selected_ime_target == Some(target) {
                    self.text_for_ime_target(target, cx)
                        .map(|text| 0..text.encode_utf16().count())
                } else if self.active_ime_target(cx) == Some(target) {
                    self.text_for_ime_target(target, cx).map(|text| {
                        let end = text.encode_utf16().count();
                        end..end
                    })
                } else {
                    None
                }
            })
    }

    pub(super) fn ime_active_selection_offset(&self, target: WorkspaceImeTarget) -> Option<usize> {
        self.ime_selection_for_target(target)
            .map(|selection| selection.active_offset())
    }

    fn ime_selection_for_target(
        &self,
        target: WorkspaceImeTarget,
    ) -> Option<WorkspaceImeSelection> {
        self.selected_ime_range
            .as_ref()
            .filter(|selection| selection.target == target)
            .cloned()
    }

    pub(super) fn clear_ime_selection(&mut self) -> bool {
        let changed = self.selected_ime_target.is_some()
            || self.selected_ime_range.is_some()
            || self.ime_drag_selection.is_some();
        self.selected_ime_target = None;
        self.selected_ime_range = None;
        self.ime_drag_selection = None;
        changed
    }

    pub(super) fn clear_read_only_ime_selection(&mut self, cx: &mut Context<Self>) {
        let has_read_only_selection = self
            .selected_ime_range
            .as_ref()
            .is_some_and(|selection| ime_target_is_read_only(selection.target))
            || self
                .selected_ime_target
                .is_some_and(ime_target_is_read_only)
            || self
                .ime_drag_selection
                .is_some_and(|drag| ime_target_is_read_only(drag.target));
        if has_read_only_selection {
            self.clear_ime_selection();
            cx.notify();
        }
    }

    pub(super) fn read_only_selection_drag_active(&self) -> bool {
        self.ime_drag_selection
            .is_some_and(|drag| ime_target_is_read_only(drag.target))
    }

    pub(super) fn begin_ime_selection(
        &mut self,
        target: WorkspaceImeTarget,
        position: Point<Pixels>,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(index) = self.ime_index_for_selection_start(target, position, window, cx) else {
            if self.clear_ime_selection() {
                cx.notify();
            }
            return false;
        };

        let anchor = if extend {
            self.selected_ime_range
                .as_ref()
                .filter(|selection| selection.target == target)
                .map(|selection| {
                    if selection.reversed {
                        selection.range.end
                    } else {
                        selection.range.start
                    }
                })
                .unwrap_or(index)
        } else {
            index
        };
        self.ime_drag_selection = Some(WorkspaceImeDragSelection { target, anchor });
        self.set_ime_selection_from_anchor(target, anchor, index);
        self.ime_marked_text = None;
        self.notify_ime_target(target, cx);
        true
    }

    pub(super) fn begin_ime_selection_from_mouse_down(
        &mut self,
        target: WorkspaceImeTarget,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // This helper owns the repaint notification for all mouse-down
        // selection paths, so callers must not issue a second cx.notify().
        if target != WorkspaceImeTarget::TerminalCommandSenderCompact {
            self.blur_compact_terminal_command_sender(cx);
        }
        if event.click_count <= 1 || event.modifiers.shift {
            return self.begin_ime_selection(
                target,
                event.position,
                event.modifiers.shift,
                window,
                cx,
            );
        }

        let Some(index) = self.ime_index_for_selection_start(target, event.position, window, cx)
        else {
            if self.clear_ime_selection() {
                cx.notify();
            }
            return false;
        };
        let Some(text) = self.text_for_ime_target(target, cx) else {
            if self.clear_ime_selection() {
                cx.notify();
            }
            return false;
        };
        let rendered_text = self.ime_rendered_geometry_text(target, cx);
        let boundary_text = rendered_text
            .as_deref()
            .map_or(text.as_str(), String::as_str);
        let text_len = boundary_text.encode_utf16().count();
        let range = if event.click_count >= 3 {
            if ime_target_accepts_newline(target) {
                line_range_for_utf16_offset(boundary_text, index)
            } else {
                0..text_len
            }
        } else {
            word_range_for_utf16_offset(boundary_text, index)
        };
        self.selected_ime_target = None;
        self.selected_ime_range = Some(WorkspaceImeSelection {
            target,
            range,
            reversed: false,
        });
        self.ime_drag_selection = None;
        self.ime_marked_text = None;
        self.notify_ime_target(target, cx);
        true
    }

    pub(super) fn update_ime_selection_drag(
        &mut self,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.ime_drag_selection else {
            return;
        };
        let Some(index) = self.ime_index_for_position(drag.target, position, window, cx) else {
            return;
        };
        if self.set_ime_selection_from_anchor(drag.target, drag.anchor, index) {
            self.notify_ime_target(drag.target, cx);
        }
    }

    pub(super) fn update_read_only_selection_drag_at_position(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.ime_drag_selection else {
            return;
        };
        let WorkspaceImeTarget::ReadOnlyText(id) = drag.target else {
            return;
        };
        let Some(text) = self.text_for_ime_target(drag.target, cx) else {
            return;
        };
        let text_len = text.encode_utf16().count();
        let index = if let Some(layout) = self.selectable_text_layouts.get(&id) {
            let byte_index = match layout.index_for_position(position) {
                Ok(index) | Err(index) => index.min(text.len()),
            };
            utf16_offset_for_byte_index(&text, byte_index)
        } else {
            self.selectable_text_group_closest_index_for_position(id, position)
                .unwrap_or(text_len)
                .min(text_len)
        };
        if self.set_ime_selection_from_anchor(drag.target, drag.anchor, index) {
            cx.notify();
        }
    }

    pub(super) fn update_ime_selection_drag_from_mouse_move(
        &mut self,
        event: &gpui::MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ime_drag_selection.is_none() {
            return;
        }
        if !event.dragging() {
            // Selectable text can sit inside an occluding virtual list, so its
            // own move handler must recover a release that never reached the
            // workspace root instead of retaining global input ownership.
            self.finish_ime_selection_drag(cx);
            self.stop_selectable_text_autoscroll();
            return;
        }
        self.update_ime_selection_drag(event.position, window, cx);
        cx.stop_propagation();
    }

    pub(super) fn finish_ime_selection_drag(&mut self, cx: &mut Context<Self>) {
        let drag = self.ime_drag_selection.take();
        if let Some(drag) = drag
            && ime_target_is_read_only(drag.target)
            && self.selected_ime_range.as_ref().is_some_and(|selection| {
                selection.target == drag.target && selection.range.start == selection.range.end
            })
        {
            // Browser text clicks do not leave a page-level caret. Native read-only
            // selection begins on mouse-down, so clear collapsed ranges on mouse-up
            // to keep Cmd-C falling through to terminal/app copy just like Tauri.
            self.selected_ime_range = None;
            self.selected_ime_target = None;
            cx.notify();
        }
    }

    pub(super) fn set_ime_selection_from_anchor(
        &mut self,
        target: WorkspaceImeTarget,
        anchor: usize,
        index: usize,
    ) -> bool {
        let next = selection_from_anchor(target, anchor, index);
        let changed =
            self.selected_ime_target.is_some() || self.selected_ime_range.as_ref() != Some(&next);
        // MouseMove selection events can fire many times within the same text
        // index. Return whether the browser-visible selection range actually
        // changed so drag paths do not repaint on no-op movement.
        self.selected_ime_target = None;
        self.selected_ime_range = Some(next);
        changed
    }

    fn ime_index_for_position(
        &self,
        target: WorkspaceImeTarget,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &App,
    ) -> Option<usize> {
        let text = self.text_for_ime_target(target, cx)?;
        let text_len = text.encode_utf16().count();
        if text_len == 0 {
            return Some(0);
        }

        if let WorkspaceImeTarget::ReadOnlyText(id) = target
            && let Some(layout) = self.selectable_text_layouts.get(&id)
        {
            let byte_index = match layout.index_for_position(position) {
                Ok(index) | Err(index) => index.min(text.len()),
            };
            return Some(utf16_offset_for_byte_index(&text, byte_index));
        }

        if let WorkspaceImeTarget::ReadOnlyText(id) = target
            && let Some(index) = self.selectable_text_group_closest_index_for_position(id, position)
        {
            return Some(index.min(text_len));
        }

        let viewport = match target {
            WorkspaceImeTarget::QuickCommand(input) => {
                Some(self.terminal.read(cx).quick_commands.input_viewport(input))
            }
            WorkspaceImeTarget::TerminalCommandSenderCompact => self
                .terminal_command_sender
                .read(cx)
                .active_compact_viewport(),
            _ => self
                .text_input_anchors
                .rendered_viewport(target.anchor_id()),
        };
        if let Some(viewport) = viewport {
            if let Some(byte_index) = viewport.byte_index_for_position(position) {
                // The viewport answered in the bytes it painted, so a
                // plaintext-rendered dialog input maps the click through its
                // draft; an owner that paints the mask measures its
                // projection instead.
                if let Some(draft) = self.ime_rendered_geometry_text(target, cx) {
                    return Some(utf16_offset_for_byte_index(
                        draft.as_str(),
                        byte_index.min(draft.len()),
                    ));
                }
                let visible_text = self
                    .ime_text_with_marked_text_for_target(target, cx)
                    .unwrap_or_else(|| text.clone());
                if ime_geometry_uses_secret_mask(target) {
                    let display = text_input_secret_mask(&visible_text);
                    let count = display
                        [..floor_char_boundary(&display, byte_index.min(display.len()))]
                        .chars()
                        .count();
                    return Some(utf16_offset_for_char_index(&visible_text, count));
                }
                return Some(utf16_offset_for_byte_index(
                    &visible_text,
                    byte_index.min(visible_text.len()),
                ));
            }
        }

        let bounds = self.text_input_anchors.bounds(target.anchor_id())?;
        let padding =
            Self::ime_target_horizontal_padding(target, self.tokens.metrics.ui_control_padding_x);
        let left = bounds.left() + padding;
        let right = bounds.right() - padding;
        let width = right - left;
        if width <= px(1.0) || position.x <= left {
            if ime_target_accepts_newline(target) {
                return Some(self.multiline_ime_index_for_position(
                    target,
                    &text,
                    bounds,
                    position,
                    px(0.0),
                    window,
                    cx,
                ));
            }
            return Some(0);
        }
        if position.x >= right {
            if ime_target_accepts_newline(target) {
                return Some(self.multiline_ime_index_for_position(
                    target, &text, bounds, position, width, window, cx,
                ));
            }
            return Some(text_len);
        }

        let relative_x = if Self::ime_target_content_align(target) == TextInputContentAlign::Center
        {
            let text_width = self.shape_ime_text(target, &text, window).width;
            Self::ime_target_relative_x_for_hit_test(target, position.x, left, width, text_width)
        } else {
            position.x - left
        }
        .clamp(px(0.0), width);
        if ime_target_accepts_newline(target) {
            return Some(self.multiline_ime_index_for_position(
                target, &text, bounds, position, relative_x, window, cx,
            ));
        }
        if let Some(draft) = self.ime_rendered_geometry_text(target, cx) {
            let shaped = self.shape_ime_text(target, draft.as_str(), window);
            let byte_index = shaped.closest_index_for_x(relative_x.clamp(px(0.0), shaped.width));
            return Some(utf16_offset_for_byte_index(draft.as_str(), byte_index));
        }
        Some(self.ime_index_for_relative_x(target, &text, relative_x, window))
    }

    fn ime_index_for_selection_start(
        &self,
        target: WorkspaceImeTarget,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &App,
    ) -> Option<usize> {
        let WorkspaceImeTarget::ReadOnlyText(id) = target else {
            // Editable controls intentionally map padding and trailing space to
            // the nearest caret position across their complete input surface.
            return self.ime_index_for_position(target, position, window, cx);
        };
        let text = self.text_for_ime_target(target, cx)?;
        if text.is_empty() {
            return None;
        }

        if let Some(layout) = self.selectable_text_layouts.get(&id) {
            let byte_index = layout.index_for_position(position).ok()?.min(text.len());
            return Some(utf16_offset_for_byte_index(&text, byte_index));
        }

        self.selectable_text_group_exact_index_for_position(id, position)
            .map(|index| index.min(text.encode_utf16().count()))
    }

    fn multiline_ime_index_for_position(
        &self,
        target: WorkspaceImeTarget,
        text: &str,
        bounds: Bounds<Pixels>,
        position: Point<Pixels>,
        relative_x: Pixels,
        window: &mut Window,
        cx: &App,
    ) -> usize {
        let lines = if matches!(
            target,
            WorkspaceImeTarget::AiChatInput | WorkspaceImeTarget::AiMessageEdit
        ) {
            self.ai_editor_visual_lines(target, text, cx)
                .iter()
                .map(|line| line.utf16_range())
                .collect()
        } else {
            multiline_ime_line_ranges(target, text, bounds, None)
        };
        if lines.is_empty() {
            return 0;
        }
        let line_height = self.ime_target_line_height(target, bounds, lines.len());
        let scroll_y = if target == WorkspaceImeTarget::AiMessageEdit {
            self.ai
                .state
                .read(cx)
                .chat_ui()
                .editing_message_scroll
                .offset()
                .y
        } else {
            px(0.0)
        };
        let relative_y =
            (position.y - bounds.top() - scroll_y - Self::ime_target_vertical_padding(target))
                .max(px(0.0));
        let line_index =
            ((relative_y / line_height).floor() as usize).min(lines.len().saturating_sub(1));
        let line_range = lines[line_index].clone();
        let line_text = utf16_slice(text, line_range.clone());
        line_range.start + self.ime_index_for_relative_x(target, &line_text, relative_x, window)
    }

    fn ime_target_line_height(
        &self,
        target: WorkspaceImeTarget,
        bounds: Bounds<Pixels>,
        line_count: usize,
    ) -> Pixels {
        match target {
            WorkspaceImeTarget::AiChatInput | WorkspaceImeTarget::AiMessageEdit => {
                px(AI_EDITOR_LINE_HEIGHT)
            }
            WorkspaceImeTarget::Settings(input) if input.accepts_newline() => {
                // Tauri textareas hit-test by their visual line box. Settings
                // multiline fields are hand-rendered in GPUI, so keep the IME
                // y-to-line mapping tied to the shared textarea renderer.
                px(input.textarea_line_height())
            }
            WorkspaceImeTarget::NewConnection(NewConnectionField::Notes) => {
                px(CONNECTION_NOTES_LINE_HEIGHT)
            }
            WorkspaceImeTarget::HostRedisSetValue => px(HOST_REDIS_VALUE_EDITOR_LINE_HEIGHT),
            WorkspaceImeTarget::QuickCommand(QuickCommandInput::CommandText) => {
                px(QUICK_COMMAND_TEXTAREA_LINE_HEIGHT)
            }
            _ if ime_target_is_read_only(target) && line_count > 0 => {
                let inferred = f32::from(bounds.size.height) / line_count as f32;
                px(inferred.clamp(16.0, 40.0))
            }
            _ => px(self.tokens.metrics.ui_control_height),
        }
    }

    fn ime_target_horizontal_padding(target: WorkspaceImeTarget, control_padding_x: f32) -> Pixels {
        match target {
            WorkspaceImeTarget::AiChatInput
            | WorkspaceImeTarget::AiConversationRename
            | WorkspaceImeTarget::KnowledgeSearch
            | WorkspaceImeTarget::AiMessageEdit
            | WorkspaceImeTarget::Sftp(_, _)
            | WorkspaceImeTarget::ReadOnlyText(_) => {
                // These targets report an anchor around the painted text itself.
                // Applying the shared form-control padding again makes hit testing
                // drift right of the visible caret.
                px(0.0)
            }
            _ => px(control_padding_x),
        }
    }

    fn ime_target_vertical_padding(target: WorkspaceImeTarget) -> Pixels {
        match target {
            WorkspaceImeTarget::Settings(input) if input.accepts_newline() => {
                // Settings textareas render their own `py-2` equivalent. Browser
                // hit-testing starts from the content box, so subtract that top
                // inset before mapping y to a UTF-16 line.
                px(8.0)
            }
            WorkspaceImeTarget::NewConnection(NewConnectionField::Notes) => {
                px(CONNECTION_NOTES_VERTICAL_PADDING)
            }
            WorkspaceImeTarget::HostRedisSetValue => px(HOST_REDIS_VALUE_EDITOR_VERTICAL_PADDING),
            WorkspaceImeTarget::QuickCommand(QuickCommandInput::CommandText) => {
                px(QUICK_COMMAND_TEXTAREA_VERTICAL_PADDING)
            }
            _ => px(0.0),
        }
    }

    fn ime_target_content_align(target: WorkspaceImeTarget) -> TextInputContentAlign {
        match target {
            WorkspaceImeTarget::Settings(
                SettingsInput::TerminalFontSize
                | SettingsInput::TerminalFontWeight
                | SettingsInput::TerminalCharacterSpacing
                | SettingsInput::TerminalLineHeight
                | SettingsInput::TerminalPaddingHorizontal
                | SettingsInput::TerminalPaddingVertical
                | SettingsInput::TerminalCursorTrailOpacity
                | SettingsInput::TerminalCursorTrailFastDecayMs
                | SettingsInput::TerminalCursorTrailSlowDecayMs
                | SettingsInput::TerminalCursorTrailStartThreshold
                | SettingsInput::IdeFontWeight
                | SettingsInput::IdeFontSize
                | SettingsInput::IdeLineHeight,
            ) => TextInputContentAlign::Center,
            _ => TextInputContentAlign::Start,
        }
    }

    fn ime_target_relative_x_for_hit_test(
        target: WorkspaceImeTarget,
        position_x: Pixels,
        content_left: Pixels,
        content_width: Pixels,
        text_width: Pixels,
    ) -> Pixels {
        if Self::ime_target_content_align(target) != TextInputContentAlign::Center {
            return position_x - content_left;
        }
        // Browser centered inputs hit-test against the painted text box, not
        // the left edge of the padded control. Mirror that geometry so caret
        // placement follows the visible value.
        let centered_text_left = content_left + (content_width - text_width).max(px(0.0)) * 0.5;
        position_x - centered_text_left
    }

    /// Returns a short-lived zeroizing copy of the plaintext value for a secret
    /// target only when the user has explicitly revealed it in the UI.
    fn revealed_secret_text_for_ime_target(
        &self,
        target: WorkspaceImeTarget,
        cx: &App,
    ) -> Option<Zeroizing<String>> {
        match target {
            WorkspaceImeTarget::NewConnection(field) => {
                let flow = self.connections.flow.read(cx);
                if !flow.form_secret_field_visible(field) {
                    return None;
                }
                flow.form_input_value(field)
                    .map(|value| Zeroizing::new(value.to_owned()))
            }
            WorkspaceImeTarget::Settings(SettingsInput::AiMcpAuthToken) => {
                let settings = self.settings_workspace.read(cx);
                if !settings
                    .ai_mcp
                    .draft()
                    .is_some_and(|draft| draft.show_auth_token)
                {
                    return None;
                }
                settings
                    .settings_entity_input_value(SettingsInput::AiMcpAuthToken)
                    .map(|value| Zeroizing::new(value.to_owned()))
            }
            _ => None,
        }
    }

    /// Returns the text eligible for clipboard copy/cut on the given target.
    /// Masked secret inputs return `None` so neither plaintext nor mask bullets
    /// are written to the system clipboard.
    fn clipboard_text_for_ime_target(
        &self,
        target: WorkspaceImeTarget,
        cx: &App,
    ) -> Option<Zeroizing<String>> {
        if !ime_target_is_secret(target) {
            return self.text_for_ime_target(target, cx).map(Zeroizing::new);
        }
        if let Some(input) = host_tools_dialog_input(target) {
            return self
                .host_tools
                .read(cx)
                .ui
                .input_value(input)
                .map(|value| Zeroizing::new(value.to_owned()));
        }
        self.revealed_secret_text_for_ime_target(target, cx)
    }

    /// The bytes the target's input painted into its viewport, in the same
    /// UTF-16 coordinates the platform uses. Plaintext-rendered dialog drafts
    /// and explicitly revealed secret fields borrow their plaintext only to
    /// measure local caret, selection, and candidate geometry: nothing here is
    /// handed to the platform IME frame, which keeps receiving the mask.
    fn ime_rendered_geometry_text(
        &self,
        target: WorkspaceImeTarget,
        cx: &App,
    ) -> Option<Zeroizing<String>> {
        let mut text = if let Some(input) = host_tools_dialog_input(target) {
            let value = {
                let host_tools = self.host_tools.read(cx);
                host_tools.ui.input_value(input)?.to_owned()
            };
            Zeroizing::new(value)
        } else {
            self.revealed_secret_text_for_ime_target(target, cx)?
        };
        if let Some(marked) = self.marked_text_state_for_target(target, cx) {
            replace_utf16(
                &mut text,
                Some(marked.replacement_range.clone()),
                marked.text.as_str(),
            );
        }
        Some(text)
    }

    /// Builds the virtual text buffer seen by the platform while an IME
    /// composition temporarily replaces the target's selected range.
    pub(super) fn ime_text_with_marked_text_for_target(
        &self,
        target: WorkspaceImeTarget,
        cx: &App,
    ) -> Option<String> {
        let mut text = self.text_for_ime_target(target, cx)?;
        if let Some(marked) = self.marked_text_state_for_target(target, cx) {
            let marked_projection = ime_text_snapshot(target, &marked.text);
            replace_utf16(
                &mut text,
                Some(marked.replacement_range.clone()),
                &marked_projection,
            );
        }
        Some(text)
    }

    /// Returns the composition range inside the virtual text buffer.
    pub(super) fn ime_marked_virtual_range_for_target(
        &self,
        target: WorkspaceImeTarget,
        cx: &App,
    ) -> Option<Range<usize>> {
        self.marked_text_state_for_target(target, cx)
            .map(WorkspaceImeMarkedText::virtual_range)
    }

    fn marked_text_replacement_range_for_platform_range(
        &self,
        target: WorkspaceImeTarget,
        platform_range: Option<Range<usize>>,
        cx: &App,
    ) -> Range<usize> {
        let fallback = || {
            self.ime_selection_range_for_target(target, cx)
                .or_else(|| {
                    self.text_for_ime_target(target, cx).map(|text| {
                        let end = text.encode_utf16().count();
                        end..end
                    })
                })
                .unwrap_or(0..0)
        };
        let Some(platform_range) = platform_range else {
            return fallback();
        };
        if let Some(marked) = self.marked_text_state_for_target(target, cx)
            && platform_range == marked.virtual_range()
        {
            // Platform IME callbacks may address the marked substring in the
            // virtual composed text. Map that back to the original value range.
            return marked.replacement_range.clone();
        }
        platform_range
    }

    fn ime_index_for_relative_x(
        &self,
        target: WorkspaceImeTarget,
        text: &str,
        relative_x: Pixels,
        window: &mut Window,
    ) -> usize {
        let text_len = text.encode_utf16().count();
        if text_len == 0 {
            return 0;
        }

        if ime_target_is_secret(target) {
            return self.secret_ime_index_for_relative_x(target, text, relative_x, window);
        }

        let shaped = self.shape_ime_text(target, text, window);
        let byte_index = shaped.closest_index_for_x(relative_x.clamp(px(0.0), shaped.width));
        utf16_offset_for_byte_index(text, byte_index)
    }

    fn secret_ime_index_for_relative_x(
        &self,
        target: WorkspaceImeTarget,
        text: &str,
        relative_x: Pixels,
        window: &mut Window,
    ) -> usize {
        let display = text_input_secret_mask(text);
        if display.is_empty() {
            return 0;
        }
        let shaped = self.shape_ime_text(target, &display, window);
        let display_byte_index =
            shaped.closest_index_for_x(relative_x.clamp(px(0.0), shaped.width));
        let display_byte_index =
            floor_char_boundary(&display, display_byte_index.min(display.len()));
        let display_chars = display[..display_byte_index].chars().count();
        utf16_offset_for_char_index(text, display_chars)
    }

    fn shape_ime_text(
        &self,
        target: WorkspaceImeTarget,
        text: &str,
        window: &mut Window,
    ) -> gpui::ShapedLine {
        let font = font(self.ime_target_font_family(target));
        let shared = SharedString::from(text.to_string());
        let run = TextRun {
            len: shared.len(),
            font,
            color: rgb(self.tokens.ui.text).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
            letter_spacing: None,
        };
        let text_size = if matches!(
            target,
            WorkspaceImeTarget::AiChatInput | WorkspaceImeTarget::AiMessageEdit
        ) {
            AI_EDITOR_TEXT_SIZE
        } else if target == WorkspaceImeTarget::ActiveSessionSearch {
            self.tokens.metrics.sidebar_title_font_size
        } else {
            self.tokens.metrics.ui_text_sm
        };
        window
            .text_system()
            .shape_line(shared, px(text_size), &[run], None)
    }

    fn ime_target_font_family(&self, target: WorkspaceImeTarget) -> SharedString {
        match target {
            WorkspaceImeTarget::Settings(
                SettingsInput::TerminalCommandBarFocusHandoff
                | SettingsInput::TerminalCommandSpecsJson
                | SettingsInput::AiMcpArgs
                | SettingsInput::ManagedKeyPastePrivateKey,
            ) => {
                // These controls are painted with the terminal/settings mono
                // family. Hit-testing with the UI font shifts caret placement
                // across long JSON and command lines.
                super::settings_mono_font_family(self.settings_store.settings())
            }
            WorkspaceImeTarget::QuickCommand(input)
                if super::quick_commands::quick_command_input_uses_monospace(input) =>
            {
                super::settings_mono_font_family(self.settings_store.settings())
            }
            WorkspaceImeTarget::TerminalCommandSenderCompact => {
                super::settings_mono_font_family(self.settings_store.settings())
            }
            _ => tauri_ui_font_family(&self.settings_store.settings().appearance.ui_font_family),
        }
    }

    fn text_for_ime_target(&self, target: WorkspaceImeTarget, cx: &App) -> Option<String> {
        match target {
            WorkspaceImeTarget::ReadOnlyText(id) => self
                .selectable_text_values
                .get(&id)
                .cloned()
                .or_else(|| self.selectable_text_group_text(id)),
            WorkspaceImeTarget::HostContainerRunName => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::ContainerRunName)
                .map(str::to_string),
            WorkspaceImeTarget::HostContainerRunPorts => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::ContainerRunPorts)
                .map(str::to_string),
            WorkspaceImeTarget::HostContainerRunVolumes => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::ContainerRunVolumes)
                .map(str::to_string),
            WorkspaceImeTarget::HostContainerRunCommand => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::ContainerRunCommand)
                .map(str::to_string),
            WorkspaceImeTarget::CommandPalette => {
                Some(self.command_palette.read(cx).query().to_string())
            }
            WorkspaceImeTarget::ShortcutsModalSearch => Some(self.shortcuts_modal.query.clone()),
            WorkspaceImeTarget::ActiveSessionSearch => Some(self.session_search_query.clone()),
            WorkspaceImeTarget::KnowledgeSearch | WorkspaceImeTarget::KnowledgeRename => {
                self.knowledge_input_text(target, cx)
            }
            WorkspaceImeTarget::TerminalCommandSenderCompact => self
                .terminal_command_sender
                .read(cx)
                .active_compact_draft()
                .map(str::to_string),
            WorkspaceImeTarget::TerminalCwdSearch => {
                let terminal = self.terminal_tools.read(cx);
                terminal
                    .cwd_picker_open()
                    .then(|| terminal.cwd_query().to_string())
            }
            WorkspaceImeTarget::TerminalGitBranchSearch => {
                let terminal = self.terminal_tools.read(cx);
                terminal
                    .git_panel_open()
                    .then(|| terminal.git_panel_query().to_string())
            }
            WorkspaceImeTarget::TerminalGitCommitMessage => {
                let terminal = self.terminal_tools.read(cx);
                terminal
                    .git_panel_open()
                    .then(|| terminal.git_commit_message().to_string())
            }
            WorkspaceImeTarget::TerminalProjectSearch => {
                let terminal = self.terminal_tools.read(cx);
                terminal
                    .project_panel_open()
                    .then(|| terminal.project_query().to_string())
            }
            WorkspaceImeTarget::TerminalBroadcastGroupName => self
                .terminal
                .read(cx)
                .broadcast
                .broadcast_group_editor()
                .map(|(_, value)| value.to_string()),
            WorkspaceImeTarget::TerminalCastSearch => self
                .terminal
                .read(cx)
                .cast_search_query()
                .map(str::to_string),
            WorkspaceImeTarget::HostProcessSearch => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::ProcessSearch)
                .map(str::to_string),
            WorkspaceImeTarget::HostProcessRenice => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::ProcessRenice)
                .map(str::to_string),
            WorkspaceImeTarget::HostServiceSearch => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::ServiceSearch)
                .map(str::to_string),
            WorkspaceImeTarget::HostLogSearch => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::LogSearch)
                .map(str::to_string),
            WorkspaceImeTarget::HostTmuxSearch => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::TmuxSearch)
                .map(str::to_string),
            WorkspaceImeTarget::HostTmuxDialogInput => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::TmuxDialog)
                .map(|value| ime_text_snapshot(target, value)),
            WorkspaceImeTarget::HostMuxDialog => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::MuxDialog)
                .map(|value| ime_text_snapshot(target, value)),
            WorkspaceImeTarget::HostPortSearch => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::PortSearch)
                .map(str::to_string),
            WorkspaceImeTarget::HostScheduleSearch => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::ScheduleSearch)
                .map(str::to_string),
            WorkspaceImeTarget::HostFilesystemSearch => self
                .host_tools
                .read(cx)
                .filesystem_search_value()
                .map(str::to_string),
            WorkspaceImeTarget::HostPackageSearch => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::PackageSearch)
                .map(str::to_string),
            WorkspaceImeTarget::HostContainerSearch => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::ContainerSearch)
                .map(str::to_string),
            WorkspaceImeTarget::HostContainerDialog => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::ContainerDialog)
                .map(str::to_string),
            WorkspaceImeTarget::HostContainerDialogRegistry => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::ContainerDialogRegistry)
                .map(str::to_string),
            WorkspaceImeTarget::HostRedisPassword => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::RedisPassword)
                .map(|value| ime_text_snapshot(target, value)),
            WorkspaceImeTarget::HostRedisRename => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::RedisRename)
                .map(|value| ime_text_snapshot(target, value)),
            WorkspaceImeTarget::HostRedisSetValue => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::RedisSetValue)
                .map(|value| ime_text_snapshot(target, value)),
            WorkspaceImeTarget::HostRedisSetValueField => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::RedisSetValueField)
                .map(|value| ime_text_snapshot(target, value)),
            WorkspaceImeTarget::HostRedisCreateKeyName => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::RedisCreateKeyName)
                .map(|value| ime_text_snapshot(target, value)),
            WorkspaceImeTarget::HostRedisCreateKeyValue => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::RedisCreateKeyValue)
                .map(|value| ime_text_snapshot(target, value)),
            WorkspaceImeTarget::HostRedisCreateKeyField => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::RedisCreateKeyField)
                .map(|value| ime_text_snapshot(target, value)),
            WorkspaceImeTarget::HostRedisCreateKeyTtl => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::RedisCreateKeyTtl)
                .map(|value| ime_text_snapshot(target, value)),
            WorkspaceImeTarget::HostRedisTtl => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::RedisTtl)
                .map(|value| ime_text_snapshot(target, value)),
            WorkspaceImeTarget::HostRedisSearch => self
                .host_tools
                .read(cx)
                .ui
                .input_value(HostToolsTextInput::RedisSearch)
                .map(|value| ime_text_snapshot(target, value)),
            WorkspaceImeTarget::QuickCommand(input) => self.quick_command_input_value(input, cx),
            WorkspaceImeTarget::Settings(input) => {
                if self
                    .settings_workspace
                    .read(cx)
                    .settings_entity_focused_input()
                    == Some(input)
                {
                    self.settings_workspace
                        .read(cx)
                        .settings_entity_input_value(input)
                        .map(|value| ime_text_snapshot(target, value))
                } else if self.knowledge_page(cx).read(cx).focused_settings_input() == Some(input) {
                    // Platform IME receives only a length-preserving projection
                    // for secrets; the Entity remains the sole plaintext owner.
                    self.knowledge_page(cx)
                        .read(cx)
                        .settings_input_value(input)
                        .map(|value| ime_text_snapshot(target, value))
                } else if self.focused_settings_input == Some(input) {
                    Some(ime_text_snapshot(target, &self.settings_input_draft))
                } else {
                    None
                }
            }
            WorkspaceImeTarget::SessionManager(input) => {
                session_manager_ime_text(self.connections.session_manager.read(cx), input)
            }
            WorkspaceImeTarget::Forwards(page, input) => self
                .forwarding
                .read(cx)
                .page_for(page, cx)
                .filter(|state| state.focused_input() == Some(input))
                .map(|state| state.input_value(input).to_owned()),
            WorkspaceImeTarget::FileManager(input) => {
                let file_manager = self.file_manager.read(cx);
                if file_manager.focused_input() == Some(input) {
                    Some(file_manager.input_value(input).to_string())
                } else {
                    None
                }
            }
            WorkspaceImeTarget::Graphics(input) => {
                let graphics = self.graphics.read(cx);
                if graphics.focused_input() == Some(input) {
                    Some(graphics.input_value(input).to_string())
                } else {
                    None
                }
            }
            WorkspaceImeTarget::TabRename => self
                .tab_rename_dialog
                .as_ref()
                .map(|dialog| dialog.draft.clone()),
            WorkspaceImeTarget::AiModelSelectorSearch => self
                .ai
                .state
                .read(cx)
                .model_selector_search_focused()
                .then(|| {
                    self.ai
                        .state
                        .read(cx)
                        .model_selector_search_query()
                        .to_owned()
                }),
            WorkspaceImeTarget::AiInlinePrompt => {
                let panel = self.ai.state.read(cx).terminal_inline_panel();
                panel.prompt_focused.then(|| panel.prompt.clone())
            }
            WorkspaceImeTarget::AiChatInput => self
                .ai
                .state
                .read(cx)
                .chat_ui()
                .input_focused
                .then(|| self.ai.state.read(cx).chat_ui().draft.clone()),
            WorkspaceImeTarget::AiConversationRename => self
                .ai
                .state
                .read(cx)
                .chat_ui()
                .renaming_conversation_focused
                .then(|| {
                    self.ai
                        .state
                        .read(cx)
                        .chat_ui()
                        .renaming_conversation_draft
                        .clone()
                }),
            WorkspaceImeTarget::AiMessageEdit => self
                .ai
                .state
                .read(cx)
                .chat_ui()
                .editing_message_focused
                .then(|| {
                    self.ai
                        .state
                        .read(cx)
                        .chat_ui()
                        .editing_message_draft
                        .clone()
                }),
            WorkspaceImeTarget::PluginControl { key, .. } => self
                .native_plugin_ui_control_is_visible(key, cx)
                .then(|| {
                    self.plugin_ui_state(cx)
                        .text(key)
                        .map(|value| ime_text_snapshot(target, value))
                })
                .flatten(),
            WorkspaceImeTarget::Sftp(surface, input) => {
                if !self.has_sftp_surface(surface) {
                    return None;
                }
                let _scope = self.enter_sftp_surface(surface);
                if self.sftp_view().read(cx).focused_input() == Some(input) {
                    Some(self.sftp_view().read(cx).input_value(input).to_string())
                } else {
                    None
                }
            }
            WorkspaceImeTarget::NewConnection(field) => self
                .connections
                .flow
                .read(cx)
                .form_input_value(field)
                .map(|value| ime_text_snapshot(target, value)),
            WorkspaceImeTarget::KeyboardInteractive(index) => self
                .connections
                .flow
                .read(cx)
                .keyboard_interactive_response(index)
                .map(|value| ime_text_snapshot(target, value)),
        }
    }

    fn replace_platform_ime_text(
        &mut self,
        target: WorkspaceImeTarget,
        replacement_range: Option<Range<usize>>,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        if platform_text_commit_is_duplicate(&mut self.pending_platform_text_commit, target, text)
            || (text.is_empty()
                && replacement_range.as_ref().is_none_or(|range| {
                    self.marked_text_state_for_target(target, cx)
                        .is_some_and(|marked| *range == marked.virtual_range())
                }))
        {
            if self.ime_marked_text.take().is_some()
                && matches!(target, WorkspaceImeTarget::Sftp(..))
            {
                self.notify_ime_target(target, cx);
            }
            return;
        }
        let replacement_range = effective_platform_text_replacement_range(
            replacement_range,
            || self.ime_selection_range_for_target(target, cx),
            self.marked_text_state_for_target(target, cx),
        );
        let caret = replacement_range
            .as_ref()
            .map(|range| range.start + text.encode_utf16().count());
        self.ime_marked_text = None;
        self.replace_ime_target_text(target, replacement_range, text, caret, cx);
        if let Some(caret) = caret {
            self.set_ime_selection_from_anchor(target, caret, caret);
        } else {
            self.clear_ime_selection();
        }
        if matches!(target, WorkspaceImeTarget::Sftp(..)) {
            self.notify_ime_target(target, cx);
        }
    }

    pub(super) fn handle_active_text_input_edit_shortcut(
        &mut self,
        keystroke: &Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(redo) = input_history_action(keystroke, self.active_ime_target(cx)) {
            self.restore_active_text_input(redo, cx);
            return true;
        }
        if !keystroke_uses_text_edit_modifier(keystroke) {
            return false;
        }
        match keystroke.key.as_str() {
            "a" => self.select_all_active_text_input(cx),
            "c" => self.copy_active_text_input(cx),
            "x" | "v"
                if self
                    .active_ime_target(cx)
                    .is_some_and(ime_target_is_read_only) =>
            {
                true
            }
            "x" => self.cut_active_text_input(cx),
            "v" => self.paste_active_text_input(cx),
            _ => false,
        }
    }

    fn restore_active_text_input(&mut self, redo: bool, cx: &mut Context<Self>) {
        let Some(target) = self.active_ime_target(cx) else {
            return;
        };
        if let Some(marked) = self
            .ime_marked_text
            .take()
            .filter(|marked| marked.target == target)
        {
            self.set_ime_selection_from_anchor(
                target,
                marked.replacement_range.start,
                marked.replacement_range.end,
            );
            self.show_active_input_caret(cx);
            self.notify_ime_target(target, cx);
            return;
        }
        // Password owners expose only geometry proxies, never undoable secret snapshots.
        if ime_target_is_secret(target) {
            return;
        }
        self.sync_input_history_owner(target, cx);
        let Some(current) = self.text_for_ime_target(target, cx).map(Zeroizing::new) else {
            return;
        };
        let restored = self
            .workspace_input
            .update(cx, |input, _| input.history.restore(target, &current, redo));
        let Some(restored) = restored else {
            return;
        };
        self.replace_ime_target_text_inner(
            target,
            Some(0..current.encode_utf16().count()),
            &restored.text,
            cx,
        );
        self.selected_ime_target = None;
        self.selected_ime_range = Some(restored.selection);
        self.show_active_input_caret(cx);
        self.notify_ime_target(target, cx);
    }

    pub(super) fn handle_active_text_input_delete_selection(
        &mut self,
        keystroke: &Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        if !matches!(
            keystroke.key.as_str(),
            "backspace" | "delete" | "h" | "d" | "k" | "u"
        ) {
            return false;
        }
        let Some(target) = self.active_ime_target(cx) else {
            return false;
        };
        let Some(text) = self.text_for_ime_target(target, cx) else {
            return false;
        };
        let range = if let Some(range) = self
            .ime_selected_range_for_target(target, cx)
            .filter(|range| range.start < range.end)
        {
            range
        } else if let Some(caret) = self.ime_selection_range_for_target(target, cx) {
            let caret = caret.start.min(text.encode_utf16().count());
            let Some(range) =
                self.text_input_delete_range_for_caret(target, &text, caret, keystroke)
            else {
                return false;
            };
            range
        } else {
            return false;
        };
        if range.start == range.end {
            // Browser inputs still consume boundary Backspace/Delete, but they do
            // not repaint because neither text nor selection changes.
            return true;
        }
        let caret = range.start;
        self.replace_ime_target_text(target, Some(range), "", Some(caret), cx);
        self.clear_ime_selection();
        self.set_ime_selection_from_anchor(target, caret, caret);
        if matches!(target, WorkspaceImeTarget::Sftp(..)) {
            self.notify_ime_target(target, cx);
        }
        true
    }

    pub(super) fn handle_active_text_input_navigation(
        &mut self,
        keystroke: &Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(target) = self.active_ime_target(cx) else {
            return false;
        };
        let path_completion_visible = match target {
            WorkspaceImeTarget::FileManager(FileManagerInput::Path) => {
                self.file_manager.read(cx).path_completion.is_visible()
            }
            WorkspaceImeTarget::Sftp(surface, SftpInput::LocalPath) => {
                let _scope = self.enter_sftp_surface(surface);
                self.sftp_view().read(cx).local_path_completion.is_visible()
            }
            WorkspaceImeTarget::Sftp(surface, SftpInput::RemotePath) => {
                let _scope = self.enter_sftp_surface(surface);
                self.sftp_view()
                    .read(cx)
                    .remote_path_completion
                    .is_visible()
            }
            _ => false,
        };
        if path_completion_owns_vertical_navigation(
            target,
            keystroke.key.as_str(),
            path_completion_visible,
            keystroke.modifiers.platform || keystroke.modifiers.control || keystroke.modifiers.alt,
        ) {
            // The owning surface accepts the key after the shared text-input handler declines it.
            return false;
        }
        if target == WorkspaceImeTarget::CommandPalette
            && matches!(
                keystroke.key.as_str(),
                "home" | "end" | "up" | "arrowup" | "down" | "arrowdown" | "pageup" | "pagedown"
            )
        {
            return false;
        }
        if target == WorkspaceImeTarget::AiChatInput
            && !keystroke.modifiers.shift
            && !keystroke.modifiers.platform
            && !keystroke.modifiers.alt
            && !keystroke.modifiers.control
            && matches!(
                keystroke.key.as_str(),
                "up" | "arrowup" | "down" | "arrowdown"
            )
            && !self.ai_chat_autocomplete_items(cx).is_empty()
        {
            return false;
        }
        let Some(text) = self.text_for_ime_target(target, cx) else {
            return false;
        };
        let text_len = text.encode_utf16().count();
        let Some(selection) = self.ime_selection_for_navigation(target, text_len, cx) else {
            return false;
        };
        let Some(next) =
            self.text_input_navigation_destination(target, &text, &selection, keystroke, cx)
        else {
            return false;
        };

        let (anchor, index) = if keystroke.modifiers.shift {
            (selection_anchor(&selection), next)
        } else {
            (next, next)
        };
        let desired_selection = selection_from_anchor(target, anchor, index);
        if desired_selection == selection
            && self.selected_ime_target.is_none()
            && self.marked_text_state_for_target(target, cx).is_none()
            && self.ime_drag_selection.is_none()
        {
            // Boundary navigation is a consumed browser input event, but an
            // unchanged caret/selection must not repaint the whole workspace.
            return true;
        }
        self.set_ime_selection_from_anchor(target, anchor, index);
        self.ime_marked_text = None;
        self.ime_drag_selection = None;
        self.show_active_input_caret(cx);
        self.notify_ime_target(target, cx);
        true
    }

    pub(super) fn handle_active_text_input_newline(
        &mut self,
        keystroke: &Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        if keystroke.key.as_str() != "enter"
            || keystroke.modifiers.platform
            || keystroke.modifiers.alt
            || keystroke.modifiers.control
        {
            return false;
        }
        let Some(target) = self.active_ime_target(cx) else {
            return false;
        };
        if ime_target_is_read_only(target) {
            return false;
        }
        if !ime_target_accepts_newline(target) {
            return false;
        }
        if target == WorkspaceImeTarget::AiChatInput {
            use super::sidebar::{AiChatPromptKeyAction, ai_chat_prompt_key_action};
            if ai_chat_prompt_key_action(
                keystroke,
                &self.settings_store.settings().keybindings.overrides,
                self.marked_text_for_target(target, cx).is_some(),
                !self.ai_chat_autocomplete_items(cx).is_empty(),
            ) != Some(AiChatPromptKeyAction::Newline)
            {
                return false;
            }
        } else if target == WorkspaceImeTarget::AiMessageEdit && !keystroke.modifiers.shift {
            return false;
        }
        let Some(replacement_range) = self.ime_selection_range_for_target(target, cx) else {
            return false;
        };
        let caret = replacement_range.start + 1;
        self.replace_ime_target_text(target, Some(replacement_range), "\n", Some(caret), cx);
        self.clear_ime_selection();
        self.set_ime_selection_from_anchor(target, caret, caret);
        self.ime_marked_text = None;
        self.show_active_input_caret(cx);
        cx.notify();
        true
    }

    pub(super) fn handle_active_text_input_transpose(
        &mut self,
        keystroke: &Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        if keystroke.key.as_str() != "t"
            || !keystroke.modifiers.control
            || keystroke.modifiers.platform
            || keystroke.modifiers.alt
        {
            return false;
        }
        let Some(target) = self.active_ime_target(cx) else {
            return false;
        };
        if ime_target_is_read_only(target) {
            return false;
        }
        if ime_target_is_secret(target) {
            // Secret IME text is a geometry-only mask. Transposing that mask
            // would overwrite the real owner with proxy characters.
            return true;
        }
        let Some(text) = self.text_for_ime_target(target, cx) else {
            return false;
        };
        let Some(selection) = self.ime_selection_range_for_target(target, cx) else {
            return false;
        };
        if selection.start < selection.end {
            return true;
        }
        let Some((next_text, next_caret)) = transpose_text_at_utf16_offset(&text, selection.start)
        else {
            return true;
        };
        let text_len = text.encode_utf16().count();
        self.replace_ime_target_text(target, Some(0..text_len), &next_text, Some(next_caret), cx);
        self.clear_ime_selection();
        self.set_ime_selection_from_anchor(target, next_caret, next_caret);
        self.ime_marked_text = None;
        self.show_active_input_caret(cx);
        self.notify_ime_target(target, cx);
        true
    }

    pub(super) fn copy_active_text_input(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(target) = self.active_ime_target(cx) else {
            return false;
        };
        if self.text_for_ime_target(target, cx).is_none() {
            return false;
        }
        let selection = self.ime_selected_range_for_target(target, cx);
        match copy_shortcut_owner_for_target(target, selection.as_ref()) {
            CopyShortcutOwner::SelectedRange(range) => {
                // Masked secret inputs decline clipboard export without leaking
                // plaintext or writing mask bullets.
                if let Some(text) = self.clipboard_text_for_ime_target(target, cx) {
                    let selected = Zeroizing::new(utf16_slice(text.as_str(), range));
                    cx.write_to_clipboard(ClipboardItem::new_string(selected.as_str().to_owned()));
                }
                true
            }
            CopyShortcutOwner::FocusedEditableInput => true,
            CopyShortcutOwner::NextOwner => false,
        }
    }

    pub(super) fn cut_active_text_input(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(target) = self.active_ime_target(cx) else {
            return false;
        };
        if self.text_for_ime_target(target, cx).is_none() {
            return false;
        }
        let Some(range) = self
            .ime_selected_range_for_target(target, cx)
            .filter(|range| range.start < range.end)
        else {
            return true;
        };
        // Masked secret inputs decline clipboard export and preserve the draft
        // rather than deleting text that could not be copied.
        let Some(text) = self.clipboard_text_for_ime_target(target, cx) else {
            return true;
        };
        let caret = range.start;
        let selected = Zeroizing::new(utf16_slice(text.as_str(), range.clone()));
        cx.write_to_clipboard(ClipboardItem::new_string(selected.as_str().to_owned()));
        self.replace_ime_target_text(target, Some(range), "", Some(caret), cx);
        self.clear_ime_selection();
        self.set_ime_selection_from_anchor(target, caret, caret);
        if matches!(target, WorkspaceImeTarget::Sftp(..)) {
            self.notify_ime_target(target, cx);
        }
        true
    }

    pub(super) fn paste_active_text_input(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(target) = self.active_ime_target(cx) else {
            return false;
        };
        if ime_target_is_read_only(target) {
            return true;
        }
        if let Some(item) = cx.read_from_clipboard() {
            self.paste_text_input_item(target, item, cx);
        }
        true
    }

    fn paste_text_input_item(
        &mut self,
        target: WorkspaceImeTarget,
        item: ClipboardItem,
        cx: &mut Context<Self>,
    ) {
        if ime_target_is_read_only(target)
            || (target == WorkspaceImeTarget::AiChatInput && self.paste_ai_image(&item, cx))
        {
            return;
        }
        let Some(text) = item.into_text() else {
            return;
        };
        // Clipboard reads can contain private keys or passphrases. Own both the
        // platform result and normalized copy with zeroizing drop semantics.
        let clipboard_text = Zeroizing::new(text);
        let text = normalize_clipboard_text_for_ime_target(target, &clipboard_text);
        let replacement_range = self.ime_selection_range_for_target(target, cx);
        let caret = replacement_range
            .as_ref()
            .map(|range| range.start + text.encode_utf16().count());
        self.replace_ime_target_text(target, replacement_range, &text, caret, cx);
        self.clear_ime_selection();
        if let Some(caret) = caret
            && !(target == WorkspaceImeTarget::TerminalCommandSenderCompact
                && self.terminal_command_sender.read(cx).is_expanded())
        {
            self.set_ime_selection_from_anchor(target, caret, caret);
        }
        if matches!(target, WorkspaceImeTarget::Sftp(..)) {
            self.notify_ime_target(target, cx);
        }
    }

    pub(super) fn select_all_active_text_input(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(target) = self.active_ime_target(cx) else {
            return false;
        };
        if self.text_for_ime_target(target, cx).is_none() {
            return false;
        }
        self.selected_ime_target = Some(target);
        self.selected_ime_range = None;
        self.ime_drag_selection = None;
        self.ime_marked_text = None;
        self.notify_ime_target(target, cx);
        true
    }

    fn ime_selection_for_navigation(
        &self,
        target: WorkspaceImeTarget,
        text_len: usize,
        cx: &App,
    ) -> Option<WorkspaceImeSelection> {
        self.ime_selection_for_target(target)
            .or_else(|| {
                (self.selected_ime_target == Some(target)).then_some(WorkspaceImeSelection {
                    target,
                    range: 0..text_len,
                    reversed: false,
                })
            })
            .or_else(|| {
                (self.active_ime_target(cx) == Some(target)).then_some(WorkspaceImeSelection {
                    target,
                    range: text_len..text_len,
                    reversed: false,
                })
            })
    }

    fn text_input_navigation_destination(
        &self,
        target: WorkspaceImeTarget,
        text: &str,
        selection: &WorkspaceImeSelection,
        keystroke: &Keystroke,
        cx: &App,
    ) -> Option<usize> {
        let text_len = text.encode_utf16().count();
        let key = keystroke.key.as_str();
        let focus = selection_focus(selection);
        let has_selection = selection.range.start < selection.range.end;
        let is_multiline = ime_target_accepts_newline(target);
        if target == WorkspaceImeTarget::AiMessageEdit
            && !keystroke.modifiers.control
            && !keystroke.modifiers.alt
            && !keystroke.modifiers.platform
            && matches!(key, "up" | "arrowup" | "down" | "arrowdown")
        {
            let lines = self.ai_editor_visual_lines(target, text, cx);
            return Some(ai_edit_vertical_destination(
                text,
                &lines,
                focus,
                matches!(key, "down" | "arrowdown"),
            ));
        }
        let destination = match key {
            "a" if keystroke.modifiers.control => {
                if is_multiline {
                    line_start_for_utf16_offset(text, focus)
                } else {
                    0
                }
            }
            "e" if keystroke.modifiers.control => {
                if is_multiline {
                    line_end_for_utf16_offset(text, focus)
                } else {
                    text_len
                }
            }
            "b" if keystroke.modifiers.control => previous_utf16_boundary(text, focus),
            "f" if keystroke.modifiers.control => next_utf16_boundary(text, focus),
            "p" if keystroke.modifiers.control && is_multiline => {
                vertical_line_navigation_destination(text, focus, false)
            }
            "n" if keystroke.modifiers.control && is_multiline => {
                vertical_line_navigation_destination(text, focus, true)
            }
            "left" | "arrowleft" if keystroke.modifiers.platform && is_multiline => {
                line_start_for_utf16_offset(text, focus)
            }
            "right" | "arrowright" if keystroke.modifiers.platform && is_multiline => {
                line_end_for_utf16_offset(text, focus)
            }
            "left" | "arrowleft" if keystroke.modifiers.platform => 0,
            "right" | "arrowright" if keystroke.modifiers.platform => text_len,
            "left" | "arrowleft" if keystroke.modifiers.alt || keystroke.modifiers.control => {
                previous_word_boundary(text, focus)
            }
            "right" | "arrowright" if keystroke.modifiers.alt || keystroke.modifiers.control => {
                next_word_boundary(text, focus)
            }
            "left" | "arrowleft" if !keystroke.modifiers.shift && has_selection => {
                selection.range.start
            }
            "right" | "arrowright" if !keystroke.modifiers.shift && has_selection => {
                selection.range.end
            }
            "left" | "arrowleft" => previous_utf16_boundary(text, focus),
            "right" | "arrowright" => next_utf16_boundary(text, focus),
            "up" | "arrowup" if keystroke.modifiers.platform => 0,
            "down" | "arrowdown" if keystroke.modifiers.platform => text_len,
            "pageup" => 0,
            "pagedown" => text_len,
            "up" | "arrowup" if is_multiline => {
                vertical_line_navigation_destination(text, focus, false)
            }
            "down" | "arrowdown" if is_multiline => {
                vertical_line_navigation_destination(text, focus, true)
            }
            "up" | "arrowup" => 0,
            "down" | "arrowdown" => text_len,
            "home" if is_multiline => line_start_for_utf16_offset(text, focus),
            "end" if is_multiline => line_end_for_utf16_offset(text, focus),
            "home" => 0,
            "end" => text_len,
            _ => return None,
        };
        Some(destination.min(text_len))
    }

    fn text_input_delete_range_for_caret(
        &self,
        target: WorkspaceImeTarget,
        text: &str,
        caret: usize,
        keystroke: &Keystroke,
    ) -> Option<Range<usize>> {
        let text_len = text.encode_utf16().count();
        let is_multiline = ime_target_accepts_newline(target);
        match keystroke.key.as_str() {
            "backspace" if keystroke.modifiers.platform && is_multiline => {
                let line_start = line_start_for_utf16_offset(text, caret);
                Some(line_start..caret)
            }
            "delete" if keystroke.modifiers.platform && is_multiline => {
                let line_end = line_end_for_utf16_offset(text, caret);
                Some(caret..line_end)
            }
            "backspace" if keystroke.modifiers.platform && caret > 0 => Some(0..caret),
            "delete" if keystroke.modifiers.platform && caret < text_len => Some(caret..text_len),
            "h" if keystroke.modifiers.control && caret > 0 => {
                Some(previous_utf16_boundary(text, caret)..caret)
            }
            "d" if keystroke.modifiers.control && caret < text_len => {
                Some(caret..next_utf16_boundary(text, caret))
            }
            "k" if keystroke.modifiers.control && caret < text_len => {
                Some(caret..control_k_delete_end(text, caret))
            }
            "u" if keystroke.modifiers.control => {
                Some(line_start_for_utf16_offset(text, caret)..caret)
            }
            "backspace"
                if (keystroke.modifiers.alt || keystroke.modifiers.control) && caret > 0 =>
            {
                Some(previous_word_boundary(text, caret)..caret)
            }
            "delete"
                if (keystroke.modifiers.alt || keystroke.modifiers.control) && caret < text_len =>
            {
                Some(caret..next_word_boundary(text, caret))
            }
            "backspace"
                if !keystroke.modifiers.platform && !keystroke.modifiers.control && caret > 0 =>
            {
                Some(previous_utf16_boundary(text, caret)..caret)
            }
            "delete"
                if !keystroke.modifiers.platform
                    && !keystroke.modifiers.control
                    && caret < text_len =>
            {
                Some(caret..next_utf16_boundary(text, caret))
            }
            "backspace" | "delete" => Some(caret..caret),
            "h" | "d" | "k" | "u" if keystroke.modifiers.control => Some(caret..caret),
            _ => None,
        }
    }

    fn replace_host_tools_text_input(
        &mut self,
        input: HostToolsTextInput,
        replacement_range: Option<Range<usize>>,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        let changed = self.host_tools.update(cx, |host_tools, cx| {
            let changed = host_tools.replace_text_input(input, replacement_range, text);
            if changed {
                cx.notify();
            }
            changed
        });
        if changed {
            self.show_active_input_caret(cx);
        }
    }

    pub(super) fn replace_ime_target_text(
        &mut self,
        target: WorkspaceImeTarget,
        replacement_range: Option<Range<usize>>,
        text: &str,
        caret_after: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.sync_input_history_owner(target, cx);
        let before = (!ime_target_is_secret(target) && !ime_target_is_read_only(target))
            .then(|| self.text_for_ime_target(target, cx).map(Zeroizing::new))
            .flatten();
        let selection = before.as_ref().and_then(|value| {
            self.ime_selection_for_navigation(target, value.encode_utf16().count(), cx)
        });
        self.replace_ime_target_text_inner(target, replacement_range, text, cx);
        if let (Some(before), Some(selection), Some(after)) = (
            before,
            selection,
            self.text_for_ime_target(target, cx).map(Zeroizing::new),
        ) {
            let after_len = after.encode_utf16().count();
            let caret = caret_after.unwrap_or(after_len).min(after_len);
            self.workspace_input.update(cx, |input, _| {
                input.history.record(
                    InputSnapshot {
                        text: before,
                        selection,
                    },
                    InputSnapshot {
                        text: after,
                        selection: selection_from_anchor(target, caret, caret),
                    },
                )
            });
        }
    }

    fn sync_input_history_owner(&self, target: WorkspaceImeTarget, cx: &mut Context<Self>) {
        if !matches!(target, WorkspaceImeTarget::NewConnection(_)) {
            return;
        }
        let presence = self.connection_form_state(cx).presence;
        self.workspace_input.update(cx, |input, _| {
            if input.connection_form_presence != Some(presence) {
                // Reopening a connection draft creates new inputs, even when their defaults match.
                input.history.clear_matching(|target| {
                    matches!(target, WorkspaceImeTarget::NewConnection(_))
                });
                input.connection_form_presence = Some(presence);
            }
        });
    }

    fn replace_ime_target_text_inner(
        &mut self,
        target: WorkspaceImeTarget,
        replacement_range: Option<Range<usize>>,
        text: &str,
        cx: &mut Context<Self>,
    ) {
        match target {
            WorkspaceImeTarget::ReadOnlyText(_) => {}
            WorkspaceImeTarget::CommandPalette => {
                self.command_palette.update(cx, |palette, cx| {
                    palette.replace_query_utf16(replacement_range, text, cx);
                });
                self.show_active_input_caret(cx);
            }
            WorkspaceImeTarget::KnowledgeSearch | WorkspaceImeTarget::KnowledgeRename => {
                if let Some(mut draft) = self.knowledge_input_text(target, cx) {
                    replace_utf16(&mut draft, replacement_range, text);
                    self.set_knowledge_input_text(target, draft, cx);
                }
                self.show_active_input_caret(cx);
            }
            WorkspaceImeTarget::ActiveSessionSearch => {
                replace_utf16(&mut self.session_search_query, replacement_range, text);
                self.show_active_input_caret(cx);
                cx.notify();
            }
            WorkspaceImeTarget::ShortcutsModalSearch => {
                if self.shortcuts_modal.presence.phase()
                    == oxideterm_gpui_ui::motion::ExitPhase::Exiting
                {
                    return;
                }
                replace_utf16(&mut self.shortcuts_modal.query, replacement_range, text);
                self.shortcuts_modal.scroll_handle = gpui::UniformListScrollHandle::new();
                self.show_active_input_caret(cx);
                cx.notify();
            }
            WorkspaceImeTarget::TerminalCommandSenderCompact => {
                let mut draft = Zeroizing::new(
                    self.terminal_command_sender
                        .read(cx)
                        .active_compact_draft()
                        .unwrap_or_default()
                        .to_string(),
                );
                replace_utf16(&mut draft, replacement_range, text);
                if draft.contains('\n') || draft.contains('\r') {
                    self.replace_terminal_command_sender_text(std::mem::take(&mut *draft), cx);
                } else {
                    self.terminal_command_sender.update(cx, |sender, cx| {
                        sender.replace_active_compact_text(std::mem::take(&mut *draft), cx);
                    });
                }
                self.show_active_input_caret(cx);
                cx.notify();
            }
            WorkspaceImeTarget::TerminalCwdSearch => {
                if self.terminal_tools.update(cx, |terminal, _cx| {
                    terminal.replace_cwd_query(replacement_range, text)
                }) {
                    self.show_active_input_caret(cx);
                    cx.notify();
                }
            }
            WorkspaceImeTarget::TerminalGitBranchSearch => {
                if self.terminal_tools.update(cx, |terminal, _cx| {
                    terminal.replace_git_panel_query(replacement_range, text)
                }) {
                    self.show_active_input_caret(cx);
                    cx.notify();
                }
            }
            WorkspaceImeTarget::TerminalGitCommitMessage => {
                if self.terminal_tools.update(cx, |terminal, _cx| {
                    terminal.replace_git_commit_message(replacement_range, text)
                }) {
                    self.show_active_input_caret(cx);
                    cx.notify();
                }
            }
            WorkspaceImeTarget::TerminalProjectSearch => {
                if self.terminal_tools.read(cx).project_panel_open()
                    && let Some(key) = self.active_terminal_project_key(cx)
                    && self.terminal_tools.update(cx, |terminal, _cx| {
                        terminal.replace_project_query(&key, replacement_range, text)
                    })
                {
                    self.show_active_input_caret(cx);
                    cx.notify();
                }
            }
            WorkspaceImeTarget::TerminalBroadcastGroupName => {
                if self.terminal.update(cx, |terminal, _cx| {
                    terminal
                        .broadcast
                        .replace_broadcast_group_editor_text(replacement_range, text)
                }) {
                    self.show_active_input_caret(cx);
                    cx.notify();
                }
            }
            WorkspaceImeTarget::TerminalCastSearch => {
                if self.terminal.update(cx, |terminal, cx| {
                    terminal.replace_cast_search(replacement_range, text, cx)
                }) {
                    self.show_active_input_caret(cx);
                    cx.notify();
                }
            }
            WorkspaceImeTarget::HostProcessSearch => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::ProcessSearch,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostProcessRenice => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::ProcessRenice,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostServiceSearch => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::ServiceSearch,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostLogSearch => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::LogSearch,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostTmuxSearch => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::TmuxSearch,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostTmuxDialogInput => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::TmuxDialog,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostMuxDialog => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::MuxDialog,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostPortSearch => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::PortSearch,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostScheduleSearch => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::ScheduleSearch,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostFilesystemSearch => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::FilesystemSearch,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostPackageSearch => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::PackageSearch,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostContainerSearch => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::ContainerSearch,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostContainerDialog => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::ContainerDialog,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostContainerDialogRegistry => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::ContainerDialogRegistry,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostContainerRunName => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::ContainerRunName,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostContainerRunPorts => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::ContainerRunPorts,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostContainerRunVolumes => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::ContainerRunVolumes,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostContainerRunCommand => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::ContainerRunCommand,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostRedisPassword => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::RedisPassword,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostRedisRename => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::RedisRename,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostRedisSetValue => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::RedisSetValue,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostRedisSetValueField => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::RedisSetValueField,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostRedisCreateKeyName => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::RedisCreateKeyName,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostRedisCreateKeyValue => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::RedisCreateKeyValue,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostRedisCreateKeyField => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::RedisCreateKeyField,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostRedisCreateKeyTtl => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::RedisCreateKeyTtl,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostRedisTtl => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::RedisTtl,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::HostRedisSearch => {
                self.replace_host_tools_text_input(
                    HostToolsTextInput::RedisSearch,
                    replacement_range,
                    text,
                    cx,
                );
            }
            WorkspaceImeTarget::QuickCommand(input) => {
                if self.terminal.update(cx, |terminal, _cx| {
                    terminal
                        .quick_commands
                        .replace_input(input, replacement_range, text)
                }) {
                    self.show_active_input_caret(cx);
                    self.notify_quick_commands_views(cx);
                }
            }
            WorkspaceImeTarget::Settings(input) => {
                let entity_input_focused = self
                    .settings_workspace
                    .read(cx)
                    .settings_entity_focused_input()
                    == Some(input);
                if entity_input_focused {
                    self.settings_workspace.update(cx, |settings, cx| {
                        settings.replace_settings_entity_input(input, replacement_range, text, cx);
                    });
                } else if self.knowledge_page(cx).read(cx).focused_settings_input() == Some(input) {
                    self.knowledge_page(cx).update(cx, |ai, cx| {
                        ai.replace_settings_input(input, replacement_range, text, cx);
                    });
                } else if self.focused_settings_input == Some(input) {
                    replace_utf16(&mut self.settings_input_draft, replacement_range, text);
                    self.apply_settings_input_draft(input, cx);
                }
            }
            WorkspaceImeTarget::SessionManager(input) => {
                let mut batch_input_changed = false;
                let search_changed =
                    self.connections
                        .session_manager
                        .update(cx, |session_manager, cx| {
                            if session_manager.focused_input() != Some(input) {
                                return false;
                            }
                            // The Entity owns secret buffers and applies the platform
                            // replacement without copying their contents to WorkspaceApp.
                            if !session_manager.replace_input(input, replacement_range, text, cx) {
                                return false;
                            }
                            batch_input_changed = matches!(
                                input,
                                SessionManagerInput::BatchPassword
                                    | SessionManagerInput::BatchKeyPath
                            );
                            input == SessionManagerInput::Search
                        });
                if batch_input_changed {
                    // The batch preview embeds the fallback authentication, so
                    // every committed keystroke must re-resolve the rows.
                    self.refresh_batch_add_preview(cx);
                }
                if search_changed {
                    self.clear_session_selection_for_invisible_rows(cx);
                }
            }
            WorkspaceImeTarget::Forwards(page, input) => {
                if let Some(state) = self.forwarding.read(cx).page_state(page)
                    && state.read(cx).focused_input() == Some(input)
                {
                    state.update(cx, |state, cx| {
                        state.replace_input_text(input, replacement_range, text);
                        cx.notify();
                    });
                    self.show_active_input_caret(cx);
                }
            }
            WorkspaceImeTarget::FileManager(input) => {
                if self.file_manager.update(cx, |file_manager, cx| {
                    file_manager.replace_input(input, replacement_range, text, cx)
                }) {
                    if input == FileManagerInput::Path {
                        self.refresh_file_manager_path_completion(cx);
                    }
                    self.show_active_input_caret(cx);
                    cx.notify();
                }
            }
            WorkspaceImeTarget::Graphics(input) => {
                if self.graphics.update(cx, |graphics, cx| {
                    graphics.replace_input(input, replacement_range, text, cx)
                }) {
                    self.show_active_input_caret(cx);
                    cx.notify();
                }
            }
            WorkspaceImeTarget::TabRename => {
                if let Some(dialog) = self.tab_rename_dialog.as_mut() {
                    replace_utf16(&mut dialog.draft, replacement_range, text);
                    self.show_active_input_caret(cx);
                    cx.notify();
                }
            }
            WorkspaceImeTarget::AiModelSelectorSearch => {
                if self.ai.state.read(cx).model_selector_search_focused() {
                    self.ai.state.update(cx, |ai, _cx| {
                        ai.replace_model_selector_search(replacement_range, text);
                    });
                    // Search changes rebuild the visible model rows; clear the
                    // Radix-style active item so keyboard focus cannot point at
                    // a filtered-out model.
                    self.show_active_input_caret(cx);
                    self.notify_ime_target(target, cx);
                }
            }
            WorkspaceImeTarget::AiInlinePrompt => {
                let changed = self.ai.state.update(cx, |ai, _| {
                    ai.replace_terminal_inline_prompt(replacement_range, text)
                });
                if changed {
                    self.show_active_input_caret(cx);
                    self.notify_ime_target(target, cx);
                }
            }
            WorkspaceImeTarget::AiChatInput => {
                let changed = self
                    .ai
                    .state
                    .update(cx, |ai, _cx| ai.replace_chat_input(replacement_range, text));
                if changed {
                    self.show_active_input_caret(cx);
                    cx.notify();
                }
            }
            WorkspaceImeTarget::AiConversationRename => {
                let changed = self.ai.state.update(cx, |ai, _cx| {
                    ai.replace_conversation_rename(replacement_range, text)
                });
                if changed {
                    self.show_active_input_caret(cx);
                    cx.notify();
                }
            }
            WorkspaceImeTarget::AiMessageEdit => {
                let changed = self.ai.state.update(cx, |ai, _cx| {
                    ai.replace_message_edit(replacement_range, text)
                });
                if changed {
                    self.show_active_input_caret(cx);
                    cx.notify();
                }
            }
            WorkspaceImeTarget::PluginControl { key, .. } => {
                if self.plugin_ui_state(cx).focused_input == Some(key)
                    && self.native_plugin_ui_control_is_visible(key, cx)
                {
                    self.update_plugin_ui_state(cx, |ui| {
                        if let Some(value) = ui.text_mut(key) {
                            replace_utf16(value, replacement_range, text);
                        }
                    });
                    self.show_active_input_caret(cx);
                    self.dispatch_native_plugin_ui_input_event(key, cx);
                    cx.notify();
                }
            }
            WorkspaceImeTarget::Sftp(surface, input) => {
                if !self.has_sftp_surface(surface) {
                    return;
                }
                let _scope = self.enter_sftp_surface(surface);
                if self.sftp_view().read(cx).focused_input() == Some(input) {
                    self.sftp_view().update(cx, |sftp, cx| {
                        replace_utf16(sftp.input_value_mut(input), replacement_range, text);
                        cx.notify();
                    });
                    if matches!(input, SftpInput::LocalPath | SftpInput::RemotePath) {
                        self.refresh_sftp_path_completion(input, cx);
                    }
                    self.show_active_input_caret(cx);
                }
            }
            WorkspaceImeTarget::NewConnection(field) => {
                let changed = self.connections.flow.update(cx, |flow, cx| {
                    flow.replace_form_input(field, replacement_range, text, cx)
                });
                if changed {
                    self.show_active_input_caret(cx);
                }
            }
            WorkspaceImeTarget::KeyboardInteractive(index) => {
                let replaced = self.connections.flow.update(cx, |connection_flow, cx| {
                    connection_flow.replace_keyboard_interactive_response(
                        index,
                        replacement_range,
                        text,
                        cx,
                    )
                });
                if replaced {
                    self.show_active_input_caret(cx);
                }
            }
        }
    }
}

fn is_terminal_tab(tab: &oxideterm_workspace::Tab) -> bool {
    matches!(
        tab.kind,
        oxideterm_workspace::TabKind::LocalTerminal
            | oxideterm_workspace::TabKind::SshTerminal
            | oxideterm_workspace::TabKind::MoshTerminal
            | oxideterm_workspace::TabKind::EtTerminal
    )
}

fn normalize_clipboard_text_for_ime_target(
    target: WorkspaceImeTarget,
    text: &str,
) -> Zeroizing<String> {
    // Normalize in one zeroizing allocation so CRLF conversion never creates
    // an unprotected intermediate copy of secret clipboard contents.
    let mut normalized = Zeroizing::new(String::with_capacity(text.len()));
    let connection_name = matches!(
        target,
        WorkspaceImeTarget::NewConnection(NewConnectionField::Name)
    );
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '\r' {
            if characters.peek() == Some(&'\n') {
                characters.next();
            }
            normalized.push('\n');
        } else if character == '\t' && connection_name {
            normalized.push(' ');
        } else {
            normalized.push(character);
        }
    }
    if ime_target_accepts_newline(target)
        || target == WorkspaceImeTarget::TerminalCommandSenderCompact
    {
        normalized
    } else {
        Zeroizing::new(normalized.lines().collect::<Vec<_>>().join(" "))
    }
}

fn ime_target_accepts_newline(target: WorkspaceImeTarget) -> bool {
    match target {
        WorkspaceImeTarget::ReadOnlyText(_) => true,
        WorkspaceImeTarget::Settings(input) => input.accepts_newline(),
        WorkspaceImeTarget::AiChatInput | WorkspaceImeTarget::AiMessageEdit => true,
        // Redis values are multi-line text; the inline editor wraps them.
        WorkspaceImeTarget::HostRedisSetValue => true,
        // Run-dialog ports and volumes are one spec per line.
        WorkspaceImeTarget::HostContainerRunPorts | WorkspaceImeTarget::HostContainerRunVolumes => {
            true
        }
        WorkspaceImeTarget::NewConnection(NewConnectionField::Notes) => true,
        WorkspaceImeTarget::QuickCommand(QuickCommandInput::CommandText) => true,
        WorkspaceImeTarget::SessionManager(SessionManagerInput::OxideExportDescription) => true,
        _ => false,
    }
}

fn ime_target_is_read_only(target: WorkspaceImeTarget) -> bool {
    matches!(target, WorkspaceImeTarget::ReadOnlyText(_))
}

fn ime_target_is_secret(target: WorkspaceImeTarget) -> bool {
    matches!(
        target,
        WorkspaceImeTarget::KeyboardInteractive(_)
            | WorkspaceImeTarget::HostTmuxDialogInput
            | WorkspaceImeTarget::HostMuxDialog
            // Every Redis editor buffer that holds server data is zeroizing;
            // the platform text-input state must only ever see the mask.
            | WorkspaceImeTarget::HostRedisPassword
            | WorkspaceImeTarget::HostRedisRename
            | WorkspaceImeTarget::HostRedisSetValue
            | WorkspaceImeTarget::HostRedisSetValueField
            | WorkspaceImeTarget::HostRedisCreateKeyName
            | WorkspaceImeTarget::HostRedisCreateKeyValue
            | WorkspaceImeTarget::HostRedisCreateKeyField
            | WorkspaceImeTarget::HostRedisCreateKeyTtl
    ) || matches!(target, WorkspaceImeTarget::NewConnection(field) if field.is_secret())
        || matches!(target, WorkspaceImeTarget::Settings(input) if input.is_secret())
        || matches!(target, WorkspaceImeTarget::SessionManager(input) if input.is_secret())
        || matches!(
            target,
            WorkspaceImeTarget::PluginControl { secret: true, .. }
        )
}

/// The Host Tools dialog inputs hold user-authored command text, so they stay
/// secret-classified and never cross the plain-text IME frame. Their renderers
/// still paint the draft itself, which is why geometry may not use the mask.
fn host_tools_dialog_input(target: WorkspaceImeTarget) -> Option<HostToolsTextInput> {
    match target {
        WorkspaceImeTarget::HostTmuxDialogInput => Some(HostToolsTextInput::TmuxDialog),
        WorkspaceImeTarget::HostMuxDialog => Some(HostToolsTextInput::MuxDialog),
        _ => None,
    }
}

/// Whether a target's caret geometry is measured against a mask instead of the
/// text itself. Credential owners paint the mask, so the two bases coincide
/// there; only the dialog inputs above paint plaintext from a secret-classified
/// draft and therefore leave the masked basis.
fn ime_geometry_uses_secret_mask(target: WorkspaceImeTarget) -> bool {
    ime_target_is_secret(target) && host_tools_dialog_input(target).is_none()
}

fn ime_target_should_blink_caret(target: WorkspaceImeTarget) -> bool {
    !ime_target_is_read_only(target)
}

fn collapsed_copy_shortcut_is_owned_by_target(target: WorkspaceImeTarget) -> bool {
    !ime_target_is_read_only(target)
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum CopyShortcutOwner {
    SelectedRange(Range<usize>),
    FocusedEditableInput,
    NextOwner,
}

fn copy_shortcut_owner_for_target(
    target: WorkspaceImeTarget,
    selection: Option<&Range<usize>>,
) -> CopyShortcutOwner {
    if let Some(range) = selection.filter(|range| range.start < range.end) {
        return CopyShortcutOwner::SelectedRange(range.clone());
    }
    if collapsed_copy_shortcut_is_owned_by_target(target) {
        // Browser inputs own Cmd-C even with a collapsed caret. Read-only page
        // selections do not, so terminal selection/app copy can run next.
        CopyShortcutOwner::FocusedEditableInput
    } else {
        CopyShortcutOwner::NextOwner
    }
}

// Mirrors the browser selection shape used by Shift+navigation and mouse drag.
fn selection_from_anchor(
    target: WorkspaceImeTarget,
    anchor: usize,
    index: usize,
) -> WorkspaceImeSelection {
    if anchor == index {
        WorkspaceImeSelection {
            target,
            range: index..index,
            reversed: false,
        }
    } else if index < anchor {
        WorkspaceImeSelection {
            target,
            range: index..anchor,
            reversed: true,
        }
    } else {
        WorkspaceImeSelection {
            target,
            range: anchor..index,
            reversed: false,
        }
    }
}

fn selection_focus(selection: &WorkspaceImeSelection) -> usize {
    if selection.reversed {
        selection.range.start
    } else {
        selection.range.end
    }
}

fn selection_anchor(selection: &WorkspaceImeSelection) -> usize {
    if selection.reversed {
        selection.range.end
    } else {
        selection.range.start
    }
}

fn ai_edit_vertical_destination(
    text: &str,
    lines: &[super::sidebar::AiInputVisualLine<'_>],
    focus: usize,
    down: bool,
) -> usize {
    let index = ai_input_line_index_for_offset(lines, focus);
    let current = lines[index].utf16_range();
    let next_index = if down {
        index + 1
    } else {
        let Some(previous) = index.checked_sub(1) else {
            return 0;
        };
        previous
    };
    let Some(next) = lines.get(next_index).map(|line| line.utf16_range()) else {
        return text.encode_utf16().count();
    };
    let offset = next.start
        + focus
            .saturating_sub(current.start)
            .min(next.end - next.start);
    utf16_offset_for_byte_index(text, byte_index_for_utf16(text, offset))
}

fn multiline_ime_line_ranges(
    target: WorkspaceImeTarget,
    text: &str,
    bounds: Bounds<Pixels>,
    ai_wrap_columns: Option<usize>,
) -> Vec<Range<usize>> {
    if target == WorkspaceImeTarget::AiChatInput {
        // Mouse hit testing must use the same soft wraps as the painted chat draft.
        return ai_input_visual_lines(text, ai_wrap_columns.expect("AI input wrap width"))
            .into_iter()
            .map(|line| line.utf16_range())
            .collect();
    }
    if ime_target_is_read_only(target) {
        soft_wrapped_line_ranges_utf16(
            text,
            f32::from(bounds.size.width),
            f32::from(bounds.size.height),
        )
    } else {
        line_ranges_utf16(text)
    }
}

fn soft_wrapped_line_ranges_utf16(
    value: &str,
    max_width_px: f32,
    bounds_height_px: f32,
) -> Vec<Range<usize>> {
    let hard_ranges = line_ranges_utf16(value);
    if value.is_empty() || max_width_px <= 1.0 {
        return hard_ranges;
    }

    let target_lines = (bounds_height_px / READ_ONLY_TEXT_LINE_HEIGHT_ESTIMATE)
        .round()
        .max(hard_ranges.len() as f32) as usize;
    let mut scale = 1.0;
    for _ in 0..8 {
        let lines = soft_wrapped_line_ranges_with_scale(value, max_width_px, scale);
        if lines.len() == target_lines || target_lines <= hard_ranges.len() {
            return lines;
        }
        if lines.len() < target_lines {
            scale *= 1.12;
        } else {
            scale *= 0.92;
        }
    }
    soft_wrapped_line_ranges_with_scale(value, max_width_px, scale)
}

fn soft_wrapped_line_ranges_with_scale(
    value: &str,
    max_width_px: f32,
    scale: f32,
) -> Vec<Range<usize>> {
    let mut lines = Vec::new();
    let mut line_start = 0usize;
    let mut line_width = 0.0f32;
    let mut offset = 0usize;
    let mut last_break: Option<(usize, f32)> = None;

    for ch in value.chars() {
        let char_len = ch.len_utf16();
        if ch == '\n' {
            lines.push(line_start..offset);
            offset += char_len;
            line_start = offset;
            line_width = 0.0;
            last_break = None;
            continue;
        }

        let char_width = estimated_read_only_char_width(ch) * scale;
        if line_width + char_width > max_width_px && offset > line_start {
            if let Some((break_offset, break_width)) = last_break.take()
                && break_offset > line_start
            {
                lines.push(line_start..break_offset);
                line_start = break_offset;
                line_width = (line_width - break_width).max(0.0);
            } else {
                lines.push(line_start..offset);
                line_start = offset;
                line_width = 0.0;
            }
        }

        line_width += char_width;
        offset += char_len;
        if ch.is_whitespace() || matches!(ch, '-' | '/' | '\\' | ',' | '.' | ';' | ':') {
            last_break = Some((offset, line_width));
        }
    }

    lines.push(line_start..offset);
    lines
}

fn estimated_read_only_char_width(ch: char) -> f32 {
    if ch == '\t' {
        READ_ONLY_TEXT_EM_WIDTH * 1.8
    } else if ch.is_whitespace() {
        READ_ONLY_TEXT_EM_WIDTH * 0.35
    } else if ch.is_ascii() {
        READ_ONLY_TEXT_EM_WIDTH * 0.58
    } else if ch.len_utf16() > 1 {
        READ_ONLY_TEXT_EM_WIDTH * 1.1
    } else {
        READ_ONLY_TEXT_EM_WIDTH
    }
}

fn platform_text_commit_is_duplicate(
    pending_commit: &mut Option<PendingPlatformTextCommit>,
    target: WorkspaceImeTarget,
    text: &str,
) -> bool {
    let Some(pending) = pending_commit.as_mut() else {
        return false;
    };
    if pending.target != target || pending.text.as_str() != text {
        return false;
    }
    if pending.consumed {
        *pending_commit = None;
        return true;
    }
    pending.consumed = true;
    false
}

fn effective_platform_text_replacement_range(
    platform_range: Option<Range<usize>>,
    current_selection: impl FnOnce() -> Option<Range<usize>>,
    marked_text: Option<&WorkspaceImeMarkedText>,
) -> Option<Range<usize>> {
    if let Some(platform_range) = platform_range {
        if let Some(marked_text) = marked_text
            && platform_range == marked_text.virtual_range()
        {
            return Some(marked_text.replacement_range.clone());
        }
        return Some(platform_range);
    }
    // GPUI may deliver plain printable text without an explicit replacement
    // range. Browser inputs still insert at the live caret, so fall back to the
    // selection state maintained from mouse clicks and keyboard navigation.
    current_selection()
}

fn path_completion_owns_vertical_navigation(
    target: WorkspaceImeTarget,
    key: &str,
    completion_visible: bool,
    has_command_modifier: bool,
) -> bool {
    completion_visible
        && !has_command_modifier
        && matches!(key, "up" | "arrowup" | "down" | "arrowdown")
        && matches!(
            target,
            WorkspaceImeTarget::FileManager(FileManagerInput::Path)
                | WorkspaceImeTarget::Sftp(_, SftpInput::LocalPath)
                | WorkspaceImeTarget::Sftp(_, SftpInput::RemotePath)
        )
}

#[cfg(test)]
mod tests {

    use gpui::{Keystroke, Modifiers};
    use zeroize::Zeroizing;

    use super::{
        CopyShortcutOwner, FileManagerInput, HostToolsTextInput, NewConnectionField,
        PendingPlatformTextCommit, QuickCommandInput, SettingsInput, SftpInput,
        WorkspaceCaretState, WorkspaceCaretVisibility, WorkspaceImeMarkedText, WorkspaceImeTarget,
        active_ime_should_defer_input_key, copy_shortcut_owner_for_target,
        effective_platform_text_replacement_range, host_tools_dialog_input,
        ime_geometry_uses_secret_mask, ime_target_is_secret, ime_text_snapshot,
        keystroke_platform_text, normalize_clipboard_text_for_ime_target,
        path_completion_owns_vertical_navigation, platform_text_commit_is_duplicate,
        secret_ime_proxy, utf16_offset_for_char_index,
        workspace_ime_target_for_plain_host_tools_input,
    };

    #[test]
    fn history_editor_vertical_navigation_follows_soft_rows() {
        let text = "abcdefghij😀klmn\nZ";
        let lines = super::ai_input_visual_lines(text, 12);
        for (focus, down, expected) in [
            (2, true, 14),
            (10, true, 16),
            (14, false, 2),
            (12, false, 0),
            (17, true, 18),
        ] {
            assert_eq!(
                super::ai_edit_vertical_destination(text, &lines, focus, down),
                expected
            );
        }
    }

    fn key(key: &str, key_char: Option<&str>, modifiers: Modifiers) -> Keystroke {
        Keystroke {
            key: key.to_string(),
            key_char: key_char.map(str::to_string),
            modifiers,
        }
    }

    #[test]
    fn history_shortcuts_belong_to_ui_inputs_not_terminal_job_control() {
        let target = Some(WorkspaceImeTarget::CommandPalette);
        let control_z = key(
            "z",
            None,
            Modifiers {
                control: true,
                ..Modifiers::default()
            },
        );
        let platform_z = key(
            "z",
            None,
            Modifiers {
                platform: true,
                ..Modifiers::default()
            },
        );
        assert_eq!(super::input_history_action(&control_z, None), None);
        assert_eq!(super::input_history_action(&platform_z, None), None);
        assert_eq!(
            super::input_history_action(&platform_z, target),
            Some(false)
        );
        assert_eq!(
            super::input_history_action(&control_z, target),
            if cfg!(target_os = "macos") {
                None
            } else {
                Some(false)
            }
        );
        let mut redo = platform_z;
        redo.modifiers.shift = true;
        assert_eq!(super::input_history_action(&redo, target), Some(true));
        let control_y = key(
            "y",
            None,
            Modifiers {
                control: true,
                ..Modifiers::default()
            },
        );
        assert_eq!(
            super::input_history_action(&control_y, target),
            if cfg!(target_os = "macos") {
                None
            } else {
                Some(true)
            }
        );
    }

    #[test]
    fn caret_state_pauses_scrolled_settings_and_resets_when_visible_owner_changes() {
        let now = std::time::Instant::now();
        let visibility = WorkspaceCaretVisibility::default();
        let mut caret = WorkspaceCaretState::new(visibility.clone());
        let target = WorkspaceImeTarget::Settings(SettingsInput::KeybindingSearch);
        assert!(caret.sync_active_target(Some(target)));
        assert!(caret.pause_settings_caret(now + std::time::Duration::from_millis(700)));
        assert_eq!(
            caret.next_tick_delay(now),
            Some(std::time::Duration::from_millis(700))
        );
        assert!(!caret.advance_tick(now + std::time::Duration::from_millis(699)));
        assert!(visibility.visible());
        assert!(caret.advance_tick(now + std::time::Duration::from_millis(700)));
        assert!(!visibility.visible());

        caret.pause_settings_caret(now + std::time::Duration::from_secs(1));
        caret.advance_tick(now + std::time::Duration::from_secs(1));
        assert!(!visibility.visible());

        assert!(caret.sync_active_target(Some(WorkspaceImeTarget::TerminalCwdSearch)));
        assert!(visibility.visible());
        assert_eq!(
            caret.next_tick_delay(now),
            Some(super::CARET_BLINK_INTERVAL)
        );
        assert!(caret.sync_active_target(Some(WorkspaceImeTarget::ReadOnlyText(7))));
        assert_eq!(caret.next_tick_delay(now), None);
    }

    #[test]
    fn platform_text_input_accepts_printable_text_and_rejects_manual_keys() {
        assert!(keystroke_platform_text(&key("a", Some("a"), Modifiers::default())).is_some());
        assert!(keystroke_platform_text(&key("space", Some(" "), Modifiers::default())).is_some());
        assert!(
            keystroke_platform_text(&key(
                "s",
                Some("ß"),
                Modifiers {
                    alt: true,
                    ..Modifiers::default()
                }
            ))
            .is_some()
        );
        assert!(keystroke_platform_text(&key("backspace", None, Modifiers::default())).is_none());
        assert!(
            keystroke_platform_text(&key(
                "v",
                None,
                Modifiers {
                    platform: true,
                    ..Modifiers::default()
                }
            ))
            .is_none()
        );
        assert!(
            keystroke_platform_text(&key(
                "a",
                Some("\u{1}"),
                Modifiers {
                    control: true,
                    ..Modifiers::default()
                }
            ))
            .is_none()
        );
    }

    #[test]
    fn active_ime_defers_only_platform_owned_text_and_composition_keys() {
        let printable = key("a", Some("a"), Modifiers::default());
        let shortcut = key(
            "a",
            Some("a"),
            Modifiers {
                platform: true,
                ..Modifiers::default()
            },
        );

        assert!(active_ime_should_defer_input_key(true, false, &printable));
        assert!(!active_ime_should_defer_input_key(false, false, &printable));
        assert!(!active_ime_should_defer_input_key(true, false, &shortcut));
        let space = key("space", None, Modifiers::default());
        let enter = key("enter", None, Modifiers::default());
        let modified_space = key(
            "space",
            None,
            Modifiers {
                control: true,
                ..Modifiers::default()
            },
        );

        assert!(active_ime_should_defer_input_key(true, true, &space));
        assert!(active_ime_should_defer_input_key(true, true, &enter));
        assert!(!active_ime_should_defer_input_key(true, false, &enter));
        assert!(!active_ime_should_defer_input_key(
            true,
            true,
            &modified_space
        ));
    }

    #[test]
    fn plain_host_tools_ime_frame_rejects_credential_and_command_inputs() {
        assert_eq!(
            workspace_ime_target_for_plain_host_tools_input(HostToolsTextInput::ProcessRenice),
            Some(WorkspaceImeTarget::HostProcessRenice)
        );
        for input in [
            HostToolsTextInput::TmuxDialog,
            HostToolsTextInput::MuxDialog,
            HostToolsTextInput::RedisPassword,
        ] {
            assert_eq!(workspace_ime_target_for_plain_host_tools_input(input), None);
        }
    }

    #[test]
    fn platform_text_commit_dedupes_only_same_deferred_key() {
        let mut pending = Some(PendingPlatformTextCommit {
            target: WorkspaceImeTarget::CommandPalette,
            text: Zeroizing::new("a".to_string()),
            generation: 7,
            consumed: false,
        });

        assert!(!platform_text_commit_is_duplicate(
            &mut pending,
            WorkspaceImeTarget::CommandPalette,
            "a",
        ));
        assert!(!platform_text_commit_is_duplicate(
            &mut pending,
            WorkspaceImeTarget::ShortcutsModalSearch,
            "a",
        ));
        assert!(!platform_text_commit_is_duplicate(
            &mut pending,
            WorkspaceImeTarget::CommandPalette,
            "b",
        ));
        assert!(platform_text_commit_is_duplicate(
            &mut pending,
            WorkspaceImeTarget::CommandPalette,
            "a",
        ));
        assert_eq!(pending, None);

        let mut next_key = Some(PendingPlatformTextCommit {
            target: WorkspaceImeTarget::CommandPalette,
            text: Zeroizing::new("a".to_string()),
            generation: 8,
            consumed: false,
        });
        assert!(!platform_text_commit_is_duplicate(
            &mut next_key,
            WorkspaceImeTarget::CommandPalette,
            "a",
        ));
    }

    #[test]
    fn platform_text_commit_resolves_explicit_current_and_marked_ranges() {
        let cases = [
            (None, Some(2..2), Some(2..2)),
            (None, Some(1..4), Some(1..4)),
            (Some(5..6), Some(1..4), Some(5..6)),
        ];
        for (platform_range, current_range, expected) in cases {
            assert_eq!(
                effective_platform_text_replacement_range(
                    platform_range,
                    || current_range.clone(),
                    None,
                ),
                expected
            );
        }

        let marked = WorkspaceImeMarkedText {
            target: WorkspaceImeTarget::CommandPalette,
            replacement_range: 2..2,
            text: Zeroizing::new("拼".to_string()),
        };
        let virtual_range = marked.virtual_range();

        let range = effective_platform_text_replacement_range(
            Some(virtual_range),
            || Some(9..9),
            Some(&marked),
        );

        assert_eq!(range, Some(2..2));
    }

    #[test]
    fn secret_ime_proxy_redacts_content_and_preserves_utf16_boundaries() {
        let secret = "a密😄b";
        let proxy = secret_ime_proxy(secret);

        assert!(!proxy.contains('a'));
        assert!(!proxy.contains('密'));
        assert!(!proxy.contains('😄'));
        assert_eq!(proxy.encode_utf16().count(), secret.encode_utf16().count());
        for character_index in 0..=secret.chars().count() {
            assert_eq!(
                utf16_offset_for_char_index(&proxy, character_index),
                utf16_offset_for_char_index(secret, character_index)
            );
        }
    }

    #[test]
    fn classified_secret_ime_targets_project_only_masked_utf16_geometry() {
        let secret = "token密😄";
        let targets = [
            WorkspaceImeTarget::Settings(SettingsInput::AiProviderApiKey(0)),
            WorkspaceImeTarget::NewConnection(NewConnectionField::Password),
            WorkspaceImeTarget::NewConnection(NewConnectionField::UpstreamProxyPassword),
            WorkspaceImeTarget::NewConnection(NewConnectionField::StandaloneSftpSecondaryPassword),
            WorkspaceImeTarget::NewConnection(
                NewConnectionField::StandaloneSftpSecondaryPassphrase,
            ),
            WorkspaceImeTarget::NewConnection(
                NewConnectionField::StandaloneSftpSecondaryUpstreamProxyPassword,
            ),
            WorkspaceImeTarget::KeyboardInteractive(0),
            WorkspaceImeTarget::HostTmuxDialogInput,
            WorkspaceImeTarget::HostRedisPassword,
            WorkspaceImeTarget::HostRedisRename,
            WorkspaceImeTarget::HostRedisSetValue,
            WorkspaceImeTarget::HostRedisSetValueField,
            WorkspaceImeTarget::HostRedisCreateKeyName,
            WorkspaceImeTarget::HostRedisCreateKeyValue,
            WorkspaceImeTarget::HostRedisCreateKeyField,
            WorkspaceImeTarget::HostRedisCreateKeyTtl,
            WorkspaceImeTarget::PluginControl {
                key: 42,
                secret: true,
            },
        ];

        for target in targets {
            assert!(ime_target_is_secret(target));
            let projection = ime_text_snapshot(target, secret);
            assert!(!projection.contains(secret));
            assert_eq!(
                projection.encode_utf16().count(),
                secret.encode_utf16().count()
            );
        }
        assert_eq!(
            ime_text_snapshot(WorkspaceImeTarget::TerminalCwdSearch, secret),
            secret
        );
    }

    #[test]
    fn plaintext_dialog_inputs_stay_secret_but_measure_the_rendered_draft() {
        // The dialog drafts keep the secret classification that keeps them out
        // of plain-text frames, yet they paint plaintext, so only their
        // platform projection — never their geometry — is masked.
        for (target, input) in [
            (
                WorkspaceImeTarget::HostTmuxDialogInput,
                HostToolsTextInput::TmuxDialog,
            ),
            (
                WorkspaceImeTarget::HostMuxDialog,
                HostToolsTextInput::MuxDialog,
            ),
        ] {
            assert_eq!(host_tools_dialog_input(target), Some(input));
            assert!(ime_target_is_secret(target));
            assert!(!ime_geometry_uses_secret_mask(target));
        }
        for target in [
            WorkspaceImeTarget::NewConnection(NewConnectionField::Password),
            WorkspaceImeTarget::KeyboardInteractive(0),
            WorkspaceImeTarget::Settings(SettingsInput::AiProviderApiKey(0)),
            WorkspaceImeTarget::HostTmuxSearch,
        ] {
            assert_eq!(
                ime_geometry_uses_secret_mask(target),
                ime_target_is_secret(target)
            );
        }
    }

    #[test]
    fn every_host_tools_text_input_maps_to_one_ime_target_with_a_unique_anchor() {
        let inputs = [
            HostToolsTextInput::ProcessSearch,
            HostToolsTextInput::ProcessRenice,
            HostToolsTextInput::ServiceSearch,
            HostToolsTextInput::LogSearch,
            HostToolsTextInput::TmuxSearch,
            HostToolsTextInput::TmuxDialog,
            HostToolsTextInput::MuxDialog,
            HostToolsTextInput::PortSearch,
            HostToolsTextInput::ScheduleSearch,
            HostToolsTextInput::FilesystemSearch,
            HostToolsTextInput::PackageSearch,
            HostToolsTextInput::ContainerSearch,
            HostToolsTextInput::ContainerDialog,
            HostToolsTextInput::ContainerDialogRegistry,
            HostToolsTextInput::RedisPassword,
            HostToolsTextInput::RedisRename,
            HostToolsTextInput::RedisSetValue,
            HostToolsTextInput::RedisSetValueField,
            HostToolsTextInput::RedisCreateKeyName,
            HostToolsTextInput::RedisCreateKeyValue,
            HostToolsTextInput::RedisCreateKeyField,
            HostToolsTextInput::RedisCreateKeyTtl,
            HostToolsTextInput::RedisTtl,
            HostToolsTextInput::RedisSearch,
            HostToolsTextInput::ContainerRunName,
            HostToolsTextInput::ContainerRunPorts,
            HostToolsTextInput::ContainerRunVolumes,
            HostToolsTextInput::ContainerRunCommand,
        ];
        let mut anchor_ids = std::collections::BTreeSet::new();
        for input in inputs {
            let target = super::modal::host_target(input);
            assert!(
                anchor_ids.insert(target.anchor_id().0),
                "{input:?} shares a text-input anchor id with another target"
            );
        }
    }

    #[test]
    fn clipboard_normalization_preserves_multiline_inputs_and_flattens_secret_fields() {
        for (target, text, expected) in [
            (
                WorkspaceImeTarget::Settings(SettingsInput::ManagedKeyPastePrivateKey),
                "-----BEGIN TEST KEY-----\r\nfake-material\r-----END TEST KEY-----",
                "-----BEGIN TEST KEY-----\nfake-material\n-----END TEST KEY-----",
            ),
            (
                WorkspaceImeTarget::QuickCommand(QuickCommandInput::CommandText),
                "first\r\nsecond\rthird",
                "first\nsecond\nthird",
            ),
            (
                WorkspaceImeTarget::TerminalCommandSenderCompact,
                "vllm serve \\\r\n  --port 1234",
                "vllm serve \\\n  --port 1234",
            ),
            (
                WorkspaceImeTarget::Settings(SettingsInput::ManagedKeyPastePassphrase),
                "fake\r\npassphrase",
                "fake passphrase",
            ),
        ] {
            let normalized = normalize_clipboard_text_for_ime_target(target, text);
            assert_eq!(normalized.as_str(), expected, "{target:?}");
        }
    }

    #[test]
    fn only_connection_name_paste_replaces_tabs() {
        for (field, expected) in [
            (NewConnectionField::Name, "Demo server"),
            (NewConnectionField::Notes, "Demo\tserver"),
            (NewConnectionField::Password, "Demo\tserver"),
        ] {
            let actual = normalize_clipboard_text_for_ime_target(
                WorkspaceImeTarget::NewConnection(field),
                "Demo\tserver",
            );
            assert_eq!(actual.as_str(), expected, "{field:?}");
        }
    }

    #[test]
    fn platform_commit_and_marked_text_debug_are_redacted() {
        let secret = "debug-secret";
        let pending = PendingPlatformTextCommit {
            target: WorkspaceImeTarget::Settings(SettingsInput::AiProviderApiKey(0)),
            text: Zeroizing::new(secret.to_string()),
            generation: 9,
            consumed: false,
        };
        let marked = WorkspaceImeMarkedText {
            target: pending.target,
            replacement_range: 0..0,
            text: Zeroizing::new(secret.to_string()),
        };

        assert!(!format!("{pending:?}").contains(secret));
        assert!(!format!("{marked:?}").contains(secret));
        assert!(format!("{pending:?}").contains("<redacted>"));
        assert!(format!("{marked:?}").contains("<redacted>"));
    }

    #[test]
    fn marked_text_replacement_reuses_owned_secret_allocation() {
        let mut marked = WorkspaceImeMarkedText {
            target: WorkspaceImeTarget::KeyboardInteractive(0),
            replacement_range: 0..0,
            text: Zeroizing::new("old-composition-secret".to_string()),
        };
        let allocation = marked.text.as_ptr();

        marked.replace(2..4, "新值");

        assert_eq!(marked.replacement_range, 2..4);
        assert_eq!(marked.text.as_str(), "新值");
        assert_eq!(marked.text.as_ptr(), allocation);
    }

    #[test]
    fn visible_path_completion_owns_unmodified_vertical_navigation() {
        for target in [
            WorkspaceImeTarget::FileManager(FileManagerInput::Path),
            WorkspaceImeTarget::Sftp(
                crate::workspace::sftp::SftpSurfaceId::Sidebar,
                SftpInput::LocalPath,
            ),
            WorkspaceImeTarget::Sftp(
                crate::workspace::sftp::SftpSurfaceId::Sidebar,
                SftpInput::RemotePath,
            ),
        ] {
            assert!(path_completion_owns_vertical_navigation(
                target, "arrowup", true, false,
            ));
            assert!(path_completion_owns_vertical_navigation(
                target, "down", true, false,
            ));
            assert!(!path_completion_owns_vertical_navigation(
                target, "arrowup", false, false,
            ));
            assert!(!path_completion_owns_vertical_navigation(
                target, "arrowup", true, true,
            ));
        }
        assert!(!path_completion_owns_vertical_navigation(
            WorkspaceImeTarget::TerminalCwdSearch,
            "arrowdown",
            true,
            false,
        ));
        assert!(!path_completion_owns_vertical_navigation(
            WorkspaceImeTarget::Sftp(
                crate::workspace::sftp::SftpSurfaceId::Sidebar,
                SftpInput::RemotePath
            ),
            "left",
            true,
            false,
        ));
    }

    #[test]
    fn copy_shortcut_owner_prioritizes_selection_then_focused_input_then_terminal() {
        assert_eq!(
            copy_shortcut_owner_for_target(WorkspaceImeTarget::ReadOnlyText(1), Some(&(2..5))),
            CopyShortcutOwner::SelectedRange(2..5)
        );
        assert_eq!(
            copy_shortcut_owner_for_target(WorkspaceImeTarget::TerminalCwdSearch, Some(&(3..3))),
            CopyShortcutOwner::FocusedEditableInput
        );
        assert_eq!(
            copy_shortcut_owner_for_target(WorkspaceImeTarget::ReadOnlyText(1), Some(&(4..4))),
            CopyShortcutOwner::NextOwner
        );
    }

    #[gpui::test]
    fn revealed_secret_inputs_copy_and_cut_plaintext_while_masked_inputs_block_clipboard(
        cx: &mut gpui::TestAppContext,
    ) {
        use gpui::AppContext as _;

        cx.executor().allow_parking();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let workspace = cx.new(|cx| super::WorkspaceApp::new(window, cx, None, None).unwrap());
            crate::workspace::window_shell::WorkspaceWindowShell::new(workspace, window, cx)
        });
        let workspace = shell.read_with(cx, |shell, _| shell.session_entity());

        let password = "p@ss-密😄123";
        let target = WorkspaceImeTarget::NewConnection(NewConnectionField::Password);

        // Set up an active connection form with a saved password loaded into the draft.
        cx.update(|window, cx| {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string("sentinel".to_string()));
            workspace.update(cx, |workspace, cx| {
                workspace.connections.flow.update(cx, |flow, cx| {
                    let mut form = oxideterm_gpui_connections::NewConnectionForm::default();
                    form.focused_field = NewConnectionField::Password;
                    form.field_focused = true;
                    form.password_loaded = true;
                    form.password_from_store = true;
                    form.password_visible = false;
                    flow.form.replace_with_new_form(form);
                    assert!(flow.replace_form_input(
                        NewConnectionField::Password,
                        None,
                        password,
                        cx,
                    ));
                });
                assert_eq!(workspace.active_ime_target(cx), Some(target));
                assert!(workspace.select_all_active_text_input(cx));

                // Masked password must neither leak plaintext nor overwrite clipboard with bullets.
                assert!(workspace.copy_active_text_input(cx));
                assert_eq!(
                    cx.read_from_clipboard().and_then(|item| item.text()),
                    Some("sentinel".to_string())
                );
                assert!(workspace.cut_active_text_input(cx));
                assert_eq!(
                    cx.read_from_clipboard().and_then(|item| item.text()),
                    Some("sentinel".to_string())
                );
                assert_eq!(
                    workspace
                        .connections
                        .flow
                        .read(cx)
                        .form_input_value(NewConnectionField::Password),
                    Some(password)
                );
                assert!(workspace.ime_rendered_geometry_text(target, cx).is_none());

                // Clicking the eye icon reveals the password in the UI while platform IME stays masked.
                workspace.connections.flow.update(cx, |flow, cx| {
                    let form = flow.form.form.as_mut().unwrap();
                    form.password_visible = true;
                    cx.notify();
                });
                let ime_projection = workspace.text_for_ime_target(target, cx).unwrap();
                assert!(!ime_projection.contains("p@ss"));
                assert_eq!(
                    ime_projection.encode_utf16().count(),
                    password.encode_utf16().count()
                );
                assert_eq!(
                    workspace
                        .ime_rendered_geometry_text(target, cx)
                        .as_deref()
                        .map(String::as_str),
                    Some(password)
                );

                // Copying a revealed password writes the exact plaintext, including CJK and astral chars.
                assert!(workspace.select_all_active_text_input(cx));
                assert!(workspace.copy_active_text_input(cx));
                assert_eq!(
                    cx.read_from_clipboard().and_then(|item| item.text()),
                    Some(password.to_string())
                );

                // Partial UTF-16 range cut exports the selected slice and removes only that slice.
                // "p@ss-" is 5 UTF-16 units; "密😄" is 1 + 2 = 3 UTF-16 units (range 5..8).
                workspace.set_ime_selection_from_anchor(target, 5, 8);
                assert!(workspace.cut_active_text_input(cx));
                assert_eq!(
                    cx.read_from_clipboard().and_then(|item| item.text()),
                    Some("密😄".to_string())
                );
                assert_eq!(
                    workspace
                        .connections
                        .flow
                        .read(cx)
                        .form_input_value(NewConnectionField::Password),
                    Some("p@ss-123")
                );

                // Close the connection form and verify SettingsInput::AiMcpAuthToken follows the same rule.
                workspace.connections.flow.update(cx, |flow, cx| {
                    flow.form.clear();
                    cx.notify();
                });
                workspace.open_settings_tab(window, cx);
                let mcp_target = WorkspaceImeTarget::Settings(SettingsInput::AiMcpAuthToken);
                let token = "mcp-secret-token";
                workspace.settings_workspace.update(cx, |settings, cx| {
                    settings.open_ai_mcp(cx);
                    settings.update_ai_mcp(
                        |draft| {
                            draft.auth_token = token.to_string();
                            draft.show_auth_token = false;
                        },
                        cx,
                    );
                    settings.focus_settings_entity_input(SettingsInput::AiMcpAuthToken, cx);
                });
                assert_eq!(workspace.active_ime_target(cx), Some(mcp_target));
                cx.write_to_clipboard(gpui::ClipboardItem::new_string("sentinel-mcp".to_string()));
                assert!(workspace.select_all_active_text_input(cx));
                assert!(workspace.copy_active_text_input(cx));
                assert_eq!(
                    cx.read_from_clipboard().and_then(|item| item.text()),
                    Some("sentinel-mcp".to_string())
                );

                workspace.settings_workspace.update(cx, |settings, cx| {
                    settings.update_ai_mcp(|draft| draft.show_auth_token = true, cx);
                });
                assert!(
                    !workspace
                        .text_for_ime_target(mcp_target, cx)
                        .unwrap()
                        .contains(token)
                );
                assert!(workspace.copy_active_text_input(cx));
                assert_eq!(
                    cx.read_from_clipboard().and_then(|item| item.text()),
                    Some(token.to_string())
                );
            });
        });
    }
}
