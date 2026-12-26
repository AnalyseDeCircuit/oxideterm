use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Bounds, CursorStyle, Div, Element, ElementId, GlobalElementId,
    InspectorElementId, InteractiveElement, IntoElement, LayoutId, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Styled, Window, div, px, rgb, rgba, svg,
};
use oxideterm_theme::ThemeTokens;

use crate::{
    button::tauri_focus_visible_ring,
    menu::{menu_item_chrome, menu_separator, menu_surface_chrome},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BrowserFocusOrigin {
    Keyboard,
    Pointer,
}

impl BrowserFocusOrigin {
    pub fn is_focus_visible(self) -> bool {
        matches!(self, Self::Keyboard)
    }
}

pub fn browser_focus_visible(focused: bool, origin: Option<BrowserFocusOrigin>) -> bool {
    // Browser :focus-visible depends on both ownership and input modality:
    // keyboard focus gets the ring, mouse focus does not.
    focused && origin.is_some_and(BrowserFocusOrigin::is_focus_visible)
}

pub fn close_browser_trigger_select<T>(
    open_select: &mut Option<T>,
    focus_origin: &mut Option<BrowserFocusOrigin>,
) -> bool {
    let had_open_select = open_select.take().is_some();
    if had_open_select {
        // Release the transient input modality before the next trigger opens.
        *focus_origin = None;
    }
    had_open_select
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BrowserSelectKeyDirection {
    Previous,
    Next,
}

pub fn browser_select_next_index(
    current: usize,
    option_count: usize,
    direction: BrowserSelectKeyDirection,
) -> usize {
    // Radix Select clamps keyboard highlight movement at the first/last item.
    // Keep the clamp shared so Cloud Sync, new connection, and future native
    // selects do not each define their own arrow-key boundary behavior.
    if option_count == 0 {
        return 0;
    }
    match direction {
        BrowserSelectKeyDirection::Previous => current.saturating_sub(1),
        BrowserSelectKeyDirection::Next => (current + 1).min(option_count - 1),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OpenSelectKey {
    Dismiss,
    Highlight(usize),
    Activate(usize),
}

/// Resolve only the open list. Each host decides where focus goes when it closes.
pub fn open_select_key(key: &str, current: usize, len: usize) -> Option<OpenSelectKey> {
    use OpenSelectKey::*;
    let Some(last) = len.checked_sub(1) else {
        return Some(Dismiss);
    };
    let current = current.min(last);
    Some(match key {
        "escape" | "tab" => Dismiss,
        "enter" | "space" | " " => Activate(current),
        "home" => Highlight(0),
        "end" => Highlight(last),
        "arrowup" | "up" => Highlight(browser_select_next_index(
            current,
            len,
            BrowserSelectKeyDirection::Previous,
        )),
        "arrowdown" | "down" => Highlight(browser_select_next_index(
            current,
            len,
            BrowserSelectKeyDirection::Next,
        )),
        _ => return None,
    })
}

const TAURI_INLINE_SELECT_SELECTED_BG_ALPHA: u32 = 0x1f;
const TAURI_INLINE_SELECT_HIGHLIGHT_BG_ALPHA: u32 = 0x26;
const SELECT_OPTION_SURFACE_INSET_RATIO: f32 = 0.5;
const SELECT_CHEVRON_DOWN_PATH: &str = "lucide/chevron-down.svg";

#[derive(Clone, Copy, Debug, PartialEq)]
struct SelectTriggerChromeSpec {
    cursor: CursorStyle,
    opacity: f32,
    show_chevron: bool,
}

fn interactive_select_trigger_spec(disabled: bool) -> SelectTriggerChromeSpec {
    SelectTriggerChromeSpec {
        cursor: if disabled {
            CursorStyle::OperationNotAllowed
        } else {
            CursorStyle::PointingHand
        },
        opacity: if disabled { 0.5 } else { 1.0 },
        show_chevron: true,
    }
}

fn readonly_value_trigger_spec() -> SelectTriggerChromeSpec {
    // Read-only settings values borrow the select field chrome from Tauri, but
    // they must not advertise popup affordance or click ownership.
    SelectTriggerChromeSpec {
        cursor: CursorStyle::Arrow,
        opacity: 1.0,
        show_chevron: false,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum SelectAnchorId {
    NewConnectionTunnelHost,
    PluginMarketplaceSort,
    NativePluginControl(u64),
    ActiveSessionSort,
    AuditCategory,
    AuditSeverity,
    AuditSource,
    AuditOutcome,
    AuditTime,
    AuditSearchField,
    SettingsLanguage,
    SessionManagerBatchTemplate,
    SessionManagerBatchKeyAuth,
    SettingsUpdateChannel,
    SettingsUpdateSource,
    SettingsDiagnosticsLogLevel,
    SettingsAppearanceTheme,
    SettingsAppearanceTerminalTheme,
    SettingsAppearanceThemeLight,
    SettingsAppearanceThemeDark,
    SettingsAppearanceTerminalThemeLight,
    SettingsAppearanceTerminalThemeDark,
    SettingsAppearanceDensity,
    SettingsAppearanceUiFontSizeSlider,
    SettingsAppearanceBorderRadiusSlider,
    OnboardingBorderRadiusSlider,
    SettingsAppearanceWindowOpacitySlider,
    SettingsAppearanceFrostedGlassOpacitySlider,
    SettingsAppearanceFrostedGlassBlurStrengthSlider,
    VersionMigrationBorderRadiusSlider,
    SettingsAppearanceAnimation,
    SettingsAppearanceRenderProfile,
    SettingsAppearanceGpuBackend,
    SettingsAppearanceDisplayProtocol,
    SettingsAppearanceFrostedGlass,
    SettingsAppearanceBackgroundOpacitySlider,
    SettingsAppearanceBackgroundBlurSlider,
    SettingsBackgroundSurfaceOpacity,
    SettingsBackgroundReadability,
    SettingsBackgroundEffectStrength,
    SettingsBackgroundEffectSheen,
    SettingsAppearanceBackgroundFit,
    SettingsBackgroundEffectSpeed,
    SettingsBackgroundEffectSize,
    SettingsBackgroundEffectBrightness,
    SettingsBackgroundEffectRoughness,
    SettingsBackgroundEffectDirection,
    SettingsBackgroundParticleCount,
    SettingsBackgroundCameraAmount,
    SettingsBackgroundCameraSpeed,
    SettingsCustomThemeDuplicate,
    SettingsUpdateProxyMode,
    SettingsUpdateProxyProtocol,
    SettingsIdeFontFamily,
    SettingsIdeCjkFontFamily,
    SettingsTerminalFontFamily,
    SettingsTerminalCjkFontFamily,
    SettingsTerminalFontSizeSlider,
    SettingsTerminalEncoding,
    SettingsTerminalUnicodeWidth,
    SettingsSshLatencyInterval,
    SettingsTerminalBackspaceSequence,
    SettingsTerminalDeleteSequence,
    SettingsTerminalMousePriority,
    SettingsTerminalRightClickAction,
    SettingsTerminalSessionLogFileMode,
    SettingsTerminalSessionLogSizeLimitPolicy,
    SettingsTerminalCursorStyle,
    SettingsTerminalBellStyle,
    SettingsRemoteShellIntegrationMode,
    SettingsTerminalDropFallback,
    SettingsXmodemBlockSize,
    SettingsKermitMode,
    SettingsKermitConflict,
    SettingsTerminalTriggerMatchMode,
    SettingsTerminalTriggerAction,
    SettingsTerminalTriggerClickAction,
    SettingsTerminalTriggerProcessMode,
    SettingsTerminalTriggerQuickCommand,
    SettingsTerminalTriggerTiming,
    SettingsTerminalTriggerScope,
    SettingsIdeAgentMode,
    SettingsLocalShell,
    SettingsLocalShellSemanticScheme(usize),
    SettingsLocalPrivilegePromptType,
    SettingsLocalPrivilegeResponseMode,
    SettingsLocalPrivilegeTotpCredential,
    SettingsLoginKeySource,
    SettingsLoginManagedKey,
    SettingsConnectionIdleTimeout,
    SettingsClosedSessionRetention,
    SettingsMonitorSamplingInterval,
    SettingsGpuSamplingInterval,
    SettingsProcessesSamplingInterval,
    SettingsContainerSamplingInterval,
    SettingsServicesSamplingInterval,
    SettingsLogsSamplingInterval,
    SettingsPortsSamplingInterval,
    SettingsFilesystemsSamplingInterval,
    SettingsReconnectMaxAttempts,
    SettingsReconnectBaseDelay,
    SettingsReconnectMaxDelay,
    SettingsNetworkApplicationProxyMode,
    SettingsNetworkProxyProtocol,
    SettingsNetworkProxyAuth,
    SettingsAiProviderTemplate,
    SettingsAiProviderProxy(usize),
    SettingsAiEmbeddingProvider,
    SettingsAiWebSearchProvider,
    SettingsAiSubagentModel,
    SettingsKnowledgeCollectionScope,
    SettingsKnowledgeDocumentFormat,
    SettingsAiMcpTransport,
    SettingsAiMcpAuthMode,
    SettingsSftpPresentation,
    SettingsSftpProtocol,
    SettingsSftpDefaultEditor,
    SettingsSftpExternalEditConflict,
    SettingsSftpConcurrent,
    SettingsSftpDirectoryParallelism,
    SettingsSftpConflict,
    SettingsTerminalSemanticScheme,
    SettingsSemanticSchemeRuleClass(usize),
    SettingsSemanticSchemeRuleContext(usize),
    SettingsHighlightRuleSet,
    SettingsHighlightPreset,
    SettingsHighlightRenderMode(usize),
    SettingsHighlightMatchScope(usize),
    AiPanelRoot,
    AiConversationList,
    AiChatMenu,
    AiModelSelector,
    AiInlineModelSelector,
    AiReasoningMenu,
    AiSafetyMenu,
    AiContextPopover,
    AiAutocomplete,
    KnowledgeFormatHeading,
    KnowledgeFormatList,
    KnowledgeFormatInsert,
    NewConnectionGroup,
    NewConnectionKeyAuthSource,
    NewConnectionManagedKey,
    NewConnectionLoginCredential,
    NewConnectionJumpLoginCredential,
    NewConnectionSecondaryLoginCredential,
    NewConnectionTotp,
    NewConnectionJumpTotp,
    NewConnectionStandaloneSftpSecondaryKeyAuthSource,
    NewConnectionStandaloneSftpSecondaryManagedKey,
    NewConnectionJumpSavedConnection,
    NewConnectionRemoteDesktopSshGateway,
    NewConnectionJumpKeyAuthSource,
    NewConnectionJumpManagedKey,
    NewConnectionPrivilegeKind,
    NewConnectionUpstreamProxyPolicy,
    NewConnectionUpstreamProxyProtocol,
    NewConnectionUpstreamProxyAuth,
    NewConnectionStandaloneSftpSecondaryUpstreamProxyPolicy,
    NewConnectionStandaloneSftpSecondaryUpstreamProxyProtocol,
    NewConnectionStandaloneSftpSecondaryUpstreamProxyAuth,
    NewConnectionLocalShell,
    NewConnectionSerialPort,
    NewConnectionContainerEngine,
    NewConnectionContainerNamespace,
    NewConnectionContainerPodContainer,
    NewConnectionBleAdapter,
    NewConnectionSerialDataBits,
    NewConnectionSerialStopBits,
    NewConnectionSerialParity,
    NewConnectionSerialFlowControl,
    NewConnectionSshTerm,
    NewConnectionTerminalEncoding,
    NewConnectionTerminalEmulationMode,
    NewConnectionTerminalBackspaceSequence,
    NewConnectionTerminalDeleteSequence,
    NewConnectionTelnetInputLineEnding,
    NewConnectionTelnetOutputLineEnding,
    NewConnectionBleInputLineEnding,
    NewConnectionBleOutputLineEnding,
    NewConnectionBleSendMode,
    NewConnectionBleDisplayMode,
    NewConnectionTerminalSemanticScheme,
    NewConnectionTerminalHighlightRuleSet,
    NewConnectionSftpOnConnect,
    NewConnectionTerminalSessionLogPolicy,
    NewConnectionTerminalBellPolicy,
    NewConnectionX11Mode,
    NewConnectionX11Timeout,
    NewConnectionPrimaryAction,
    SettingsDiscoveryProvider,
    SettingsDiscoveryChoice(usize),
    SettingsConnectionImportSource,
    SettingsConnectionImportDuplicateStrategy,
    CloudSyncBackend,
    CloudSyncAuthMode,
    CloudSyncConflictStrategy,
    IdeAgentStatus,
    IdeFileEncoding,
    IdeFileLineEnding,
    TerminalBroadcastMenu,
    TerminalHighlightRuleSet,
    TerminalCommandBar,
    TerminalCwdMenu,
    TerminalGitBranchMenu,
    TerminalProjectMenu,
    TerminalCastSeekbar,
    RemoteDesktopResizeMenu(u64),
    RemoteDesktopKeysMenu(u64),
    RemoteDesktopSpiceUsbMenu(u64),
    RemoteDesktopSpiceDisplayMenu(u64),
    SessionManagerViewMode,
    SessionManagerSort,
    SessionManagerSidebarSort,
    SessionManagerBatchMove,
    TitlebarTabScope,
}

impl SelectAnchorId {
    pub fn is_settings_select_trigger(self) -> bool {
        // Settings SelectTrigger mirrors Radix: the popup can read the trigger
        // rect immediately on pointer-down. GPUI portal overlays need the same
        // rect prewarmed while closed so the first click does not wait for a
        // follow-up notify/prepaint cycle.
        matches!(
            self,
            Self::SettingsLanguage
                | Self::SettingsUpdateChannel
                | Self::SettingsUpdateSource
                | Self::SettingsDiagnosticsLogLevel
                | Self::SettingsUpdateProxyMode
                | Self::SettingsUpdateProxyProtocol
                | Self::SettingsAppearanceTheme
                | Self::SettingsAppearanceTerminalTheme
                | Self::SettingsAppearanceThemeLight
                | Self::SettingsAppearanceThemeDark
                | Self::SettingsAppearanceTerminalThemeLight
                | Self::SettingsAppearanceTerminalThemeDark
                | Self::SettingsAppearanceDensity
                | Self::SettingsAppearanceAnimation
                | Self::SettingsAppearanceRenderProfile
                | Self::SettingsAppearanceGpuBackend
                | Self::SettingsAppearanceDisplayProtocol
                | Self::SettingsAppearanceFrostedGlass
                | Self::SettingsAppearanceBackgroundFit
                | Self::SettingsCustomThemeDuplicate
                | Self::SettingsTerminalFontFamily
                | Self::SettingsIdeFontFamily
                | Self::SettingsIdeCjkFontFamily
                | Self::SettingsTerminalCjkFontFamily
                | Self::SettingsTerminalEncoding
                | Self::SettingsTerminalUnicodeWidth
                | Self::SettingsSshLatencyInterval
                | Self::SettingsTerminalBackspaceSequence
                | Self::SettingsTerminalDeleteSequence
                | Self::SettingsTerminalCursorStyle
                | Self::SettingsRemoteShellIntegrationMode
                | Self::SettingsTerminalDropFallback
                | Self::SettingsXmodemBlockSize
                | Self::SettingsKermitMode
                | Self::SettingsKermitConflict
                | Self::SettingsTerminalTriggerMatchMode
                | Self::SettingsTerminalTriggerAction
                | Self::SettingsTerminalTriggerClickAction
                | Self::SettingsTerminalTriggerProcessMode
                | Self::SettingsTerminalTriggerQuickCommand
                | Self::SettingsTerminalTriggerTiming
                | Self::SettingsTerminalTriggerScope
                | Self::SettingsIdeAgentMode
                | Self::SettingsLocalShell
                | Self::SettingsLocalShellSemanticScheme(_)
                | Self::SettingsLocalPrivilegePromptType
                | Self::SettingsLocalPrivilegeResponseMode
                | Self::SettingsLoginKeySource
                | Self::SettingsLoginManagedKey
                | Self::SettingsConnectionIdleTimeout
                | Self::SettingsClosedSessionRetention
                | Self::SettingsMonitorSamplingInterval
                | Self::SettingsGpuSamplingInterval
                | Self::SettingsProcessesSamplingInterval
                | Self::SettingsContainerSamplingInterval
                | Self::SettingsServicesSamplingInterval
                | Self::SettingsLogsSamplingInterval
                | Self::SettingsPortsSamplingInterval
                | Self::SettingsFilesystemsSamplingInterval
                | Self::SettingsReconnectMaxAttempts
                | Self::SettingsReconnectBaseDelay
                | Self::SettingsReconnectMaxDelay
                | Self::SettingsNetworkApplicationProxyMode
                | Self::SettingsNetworkProxyProtocol
                | Self::SettingsNetworkProxyAuth
                | Self::SettingsAiProviderTemplate
                | Self::SettingsAiProviderProxy(_)
                | Self::SettingsAiEmbeddingProvider
                | Self::SettingsAiWebSearchProvider
                | Self::SettingsAiSubagentModel
                | Self::SettingsKnowledgeCollectionScope
                | Self::SettingsKnowledgeDocumentFormat
                | Self::SettingsAiMcpTransport
                | Self::SettingsAiMcpAuthMode
                | Self::SettingsSftpPresentation
                | Self::SettingsSftpProtocol
                | Self::SettingsSftpDefaultEditor
                | Self::SettingsSftpExternalEditConflict
                | Self::SettingsSftpConcurrent
                | Self::SettingsSftpDirectoryParallelism
                | Self::SettingsSftpConflict
                | Self::SettingsTerminalSemanticScheme
                | Self::SettingsSemanticSchemeRuleClass(_)
                | Self::SettingsSemanticSchemeRuleContext(_)
                | Self::SettingsHighlightRuleSet
                | Self::SettingsHighlightPreset
                | Self::SettingsHighlightRenderMode(_)
                | Self::SettingsHighlightMatchScope(_)
                | Self::SettingsDiscoveryProvider
                | Self::SettingsDiscoveryChoice(_)
                | Self::SettingsConnectionImportSource
                | Self::SettingsConnectionImportDuplicateStrategy
        )
    }

    pub fn is_new_connection_select_trigger(self) -> bool {
        // New-connection SelectTrigger is also rendered through a portal-style
        // overlay, so it needs the same closed-state anchor cache as settings.
        matches!(
            self,
            Self::NewConnectionGroup
                | Self::NewConnectionKeyAuthSource
                | Self::NewConnectionManagedKey
                | Self::NewConnectionLoginCredential
                | Self::NewConnectionJumpLoginCredential
                | Self::NewConnectionSecondaryLoginCredential
                | Self::NewConnectionTotp
                | Self::NewConnectionJumpTotp
                | Self::NewConnectionStandaloneSftpSecondaryKeyAuthSource
                | Self::NewConnectionStandaloneSftpSecondaryManagedKey
                | Self::NewConnectionJumpSavedConnection
                | Self::NewConnectionRemoteDesktopSshGateway
                | Self::NewConnectionJumpKeyAuthSource
                | Self::NewConnectionJumpManagedKey
                | Self::NewConnectionPrivilegeKind
                | Self::NewConnectionUpstreamProxyPolicy
                | Self::NewConnectionUpstreamProxyProtocol
                | Self::NewConnectionUpstreamProxyAuth
                | Self::NewConnectionStandaloneSftpSecondaryUpstreamProxyPolicy
                | Self::NewConnectionStandaloneSftpSecondaryUpstreamProxyProtocol
                | Self::NewConnectionStandaloneSftpSecondaryUpstreamProxyAuth
                | Self::NewConnectionLocalShell
                | Self::NewConnectionSerialPort
                | Self::NewConnectionContainerEngine
                | Self::NewConnectionContainerNamespace
                | Self::NewConnectionContainerPodContainer
                | Self::NewConnectionBleAdapter
                | Self::NewConnectionSerialDataBits
                | Self::NewConnectionSerialStopBits
                | Self::NewConnectionSerialParity
                | Self::NewConnectionSerialFlowControl
                | Self::NewConnectionSshTerm
                | Self::NewConnectionTerminalEncoding
                | Self::NewConnectionTerminalEmulationMode
                | Self::NewConnectionTerminalBackspaceSequence
                | Self::NewConnectionTerminalDeleteSequence
                | Self::NewConnectionTelnetInputLineEnding
                | Self::NewConnectionTelnetOutputLineEnding
                | Self::NewConnectionBleInputLineEnding
                | Self::NewConnectionBleOutputLineEnding
                | Self::NewConnectionBleSendMode
                | Self::NewConnectionBleDisplayMode
                | Self::NewConnectionTerminalSemanticScheme
                | Self::NewConnectionTerminalHighlightRuleSet
        )
    }

    pub fn is_cloud_sync_select_trigger(self) -> bool {
        // Cloud Sync select popups are root-mounted like settings popups. Keep
        // their closed trigger rect warm so the first pointer click can open
        // immediately instead of waiting for a second prepaint cycle.
        matches!(
            self,
            Self::CloudSyncBackend | Self::CloudSyncAuthMode | Self::CloudSyncConflictStrategy
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayAnchor {
    pub id: SelectAnchorId,
    pub bounds: Bounds<Pixels>,
}

type AnchorBoundsCallback = Box<dyn FnOnce(OverlayAnchor, &mut Window, &mut App)>;

pub struct SelectAnchorProbe {
    id: SelectAnchorId,
    child: Option<AnyElement>,
    on_bounds: Option<AnchorBoundsCallback>,
}

pub fn select_anchor_probe(
    id: SelectAnchorId,
    child: impl IntoElement,
    on_bounds: impl FnOnce(OverlayAnchor, &mut Window, &mut App) + 'static,
) -> SelectAnchorProbe {
    SelectAnchorProbe {
        id,
        child: Some(child.into_any_element()),
        on_bounds: Some(Box::new(on_bounds)),
    }
}

impl Element for SelectAnchorProbe {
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
        let layout_id = self
            .child
            .as_mut()
            .expect("select anchor child should render once")
            .request_layout(window, cx);
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if let Some(child) = self.child.as_mut() {
            child.prepaint(window, cx);
        }
        // Keep the anchor in the same draw pass as the trigger. Deferring this by a
        // frame lets scroll containers expose stale bounds to deferred popups.
        if let Some(on_bounds) = self.on_bounds.take() {
            let anchor = OverlayAnchor {
                id: self.id,
                bounds,
            };
            on_bounds(anchor, window, cx);
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(child) = self.child.as_mut() {
            child.paint(window, cx);
        }
    }
}

/// Computes a select trigger width that respects `min_width` while expanding
/// up to `max_width` so longer localized option labels do not truncate.
pub fn estimate_select_trigger_width<'a>(
    tokens: &ThemeTokens,
    min_width: f32,
    max_width: f32,
    labels: impl IntoIterator<Item = &'a str>,
) -> f32 {
    let chrome = tokens.metrics.ui_control_padding_x * 2.0
        + tokens.spacing.two
        + tokens.metrics.ui_select_check_size
        + 12.0;
    let widest = labels
        .into_iter()
        .map(|label| crate::menu::estimate_text_width(label, tokens.metrics.ui_text_sm))
        .fold(0.0_f32, f32::max);
    (widest + chrome)
        .ceil()
        .clamp(min_width, max_width.max(min_width))
}

pub fn select_trigger(
    tokens: &ThemeTokens,
    value: impl Into<String>,
    placeholder: bool,
    disabled: bool,
) -> Div {
    let spec = interactive_select_trigger_spec(disabled);
    select_trigger_chrome(
        tokens,
        value.into(),
        placeholder,
        spec.cursor,
        spec.opacity,
        spec.show_chevron,
    )
}

pub fn select_trigger_with_focus_visible(
    tokens: &ThemeTokens,
    value: impl Into<String>,
    placeholder: bool,
    disabled: bool,
    focused: bool,
) -> Div {
    // Tauri SelectTrigger owns both the base chrome and its focus-visible class.
    // Native callers still decide keyboard-vs-pointer focus ownership, but the
    // visual composition belongs in the shared select primitive.
    select_trigger_focus_visible(
        tokens,
        select_trigger(tokens, value, placeholder, disabled),
        focused,
    )
}

pub fn readonly_value_trigger(tokens: &ThemeTokens, value: impl Into<String>) -> Div {
    // Some settings rows use Select chrome only as a fixed value display. Keep
    // that styling on a separate primitive so read-only values do not inherit
    // popup ownership, disabled affordance, or clickable cursor semantics from
    // true SelectTrigger instances.
    let spec = readonly_value_trigger_spec();
    select_trigger_chrome(
        tokens,
        value.into(),
        false,
        spec.cursor,
        spec.opacity,
        spec.show_chevron,
    )
}

pub fn select_inline_trigger_chrome(
    tokens: &ThemeTokens,
    open: bool,
    focused: bool,
    focus_visible: bool,
) -> Div {
    let modern = tokens.is_modern_shell();
    let (base_bg, hover_bg, base_border) = if modern {
        modern_select_trigger_palette(tokens)
    } else {
        (
            crate::surface::control_soft_fill_color(tokens),
            crate::surface::control_soft_hover_color(tokens),
            crate::surface::control_border_color(tokens),
        )
    };
    // Tauri SelectTrigger is h-9, border-theme-border/50, bg-theme-bg/50,
    // px-3, text-sm, and only shows the ring for keyboard focus-visible.
    let trigger = div()
        .w_full()
        .h(px(tokens.metrics.ui_control_height))
        .min_w(px(0.0))
        .rounded(px(if modern {
            tokens.radii.md.max(8.0)
        } else {
            tokens.radii.md
        }))
        .border_1()
        .border_color(if open || focused {
            rgb(tokens.ui.accent)
        } else {
            base_border
        })
        .bg(base_bg)
        .when(modern, |trigger| {
            trigger.shadow(crate::surface::modern_control_shadow(tokens))
        })
        .px(px(tokens.metrics.ui_control_padding_x))
        .flex()
        .items_center()
        .justify_between()
        .overflow_hidden()
        .text_size(px(tokens.metrics.ui_text_sm))
        .when(modern, |trigger| {
            trigger.font_weight(gpui::FontWeight::MEDIUM)
        })
        .text_color(rgb(tokens.ui.text))
        .cursor_pointer()
        .hover({
            let hover_border = if open || focused {
                rgb(tokens.ui.accent)
            } else {
                crate::surface::control_hover_border_color(tokens)
            };
            move |style| style.bg(hover_bg).border_color(hover_border)
        });

    select_trigger_focus_visible(tokens, trigger, focus_visible)
}

pub fn select_inline_menu(tokens: &ThemeTokens) -> Div {
    let modern = tokens.is_modern_shell();
    // Inline menus are rendered in-flow instead of through a portal, but still
    // use SelectContent's panel chrome and event-island behavior.
    select_event_boundary(
        div()
            .w_full()
            .rounded(px(if modern {
                tokens.radii.lg.max(10.0)
            } else {
                tokens.radii.md
            }))
            .when(modern, |menu| {
                menu.clip_rounded()
                    .p(px(4.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .shadow(crate::surface::theme_overlay_shadow(tokens))
            })
            .border_1()
            .border_color(if modern {
                crate::surface::modern_popover_border_color(tokens)
            } else {
                rgb(tokens.ui.border)
            })
            .bg(rgb(if modern {
                tokens.ui.bg_elevated
            } else {
                tokens.ui.bg_panel
            }))
            .overflow_hidden(),
    )
}

pub fn select_inline_option_row(tokens: &ThemeTokens, selected: bool, highlighted: bool) -> Div {
    let modern = tokens.is_modern_shell();
    let selected_bg = if modern {
        crate::surface::color_with_alpha(
            tokens.ui.accent,
            if tokens.ui.is_light() { 0x16 } else { 0x24 },
        )
    } else {
        rgba((tokens.ui.accent << 8) | TAURI_INLINE_SELECT_SELECTED_BG_ALPHA)
    };
    let hover_bg = if modern {
        crate::surface::control_soft_hover_color(tokens)
    } else {
        rgb(tokens.ui.bg_hover)
    };
    // Mirrors Radix SelectItem focus:bg-theme-bg-hover and selected indicator
    // semantics while letting callers render selectable/nonselectable labels.
    div()
        .w_full()
        .h(px(if modern {
            (tokens.metrics.ui_control_height - 2.0).max(30.0)
        } else {
            tokens.metrics.ui_control_height
        }))
        .px(px(tokens.metrics.ui_control_padding_x))
        .when(modern, |row| row.rounded(px(tokens.radii.sm.max(6.0))))
        .flex()
        .items_center()
        .justify_between()
        .text_size(px(tokens.metrics.ui_text_sm))
        .when(modern && selected, |row| {
            row.font_weight(gpui::FontWeight::MEDIUM)
        })
        .text_color(if selected {
            if modern {
                rgb(tokens.ui.text_heading)
            } else {
                rgb(tokens.ui.accent)
            }
        } else {
            rgb(tokens.ui.text)
        })
        .bg(if highlighted && !selected {
            if modern {
                hover_bg
            } else {
                rgba((tokens.ui.bg_hover << 8) | TAURI_INLINE_SELECT_HIGHLIGHT_BG_ALPHA)
            }
        } else if selected {
            selected_bg
        } else {
            rgba(0x00000000)
        })
        .cursor_pointer()
        .hover(move |style| {
            style.bg(if selected && modern {
                selected_bg
            } else {
                hover_bg
            })
        })
}

fn modern_select_trigger_palette(tokens: &ThemeTokens) -> (gpui::Rgba, gpui::Rgba, gpui::Rgba) {
    if tokens.ui.is_light() {
        (
            rgb(tokens.ui.bg_card),
            crate::surface::color_with_alpha(tokens.ui.bg_hover, 0x99),
            crate::surface::color_with_alpha(tokens.ui.border_strong, 0x5c),
        )
    } else {
        (rgba(0xffffff0d), rgba(0xffffff17), rgba(0xffffff1c))
    }
}

fn select_trigger_chrome(
    tokens: &ThemeTokens,
    value: String,
    placeholder: bool,
    cursor: CursorStyle,
    opacity: f32,
    show_chevron: bool,
) -> Div {
    let modern = tokens.is_modern_shell();
    let (base_bg, hover_bg, base_border) = if modern {
        modern_select_trigger_palette(tokens)
    } else {
        (
            crate::surface::control_soft_fill_color(tokens),
            crate::surface::control_soft_hover_color(tokens),
            crate::surface::control_border_color(tokens),
        )
    };
    let chevron_size = if modern {
        (tokens.metrics.ui_select_check_size - 1.0).max(11.0)
    } else {
        tokens.metrics.ui_select_check_size
    };
    div()
        .h(px(tokens.metrics.ui_control_height))
        .w_full()
        .min_w(px(0.0))
        .flex()
        .items_center()
        .justify_between()
        .overflow_hidden()
        .rounded(px(if modern {
            tokens.radii.md.max(8.0)
        } else {
            tokens.radii.md
        }))
        .border_1()
        .border_color(base_border)
        .bg(base_bg)
        .when(modern && cursor == CursorStyle::PointingHand, |trigger| {
            trigger.shadow(crate::surface::modern_control_shadow(tokens))
        })
        .pl(px(tokens.metrics.ui_control_padding_x))
        .pr(px(if modern && show_chevron {
            (tokens.metrics.ui_control_padding_x - 4.0).max(6.0)
        } else {
            tokens.metrics.ui_control_padding_x
        }))
        .text_size(px(tokens.metrics.ui_text_sm))
        .when(modern && !placeholder, |trigger| {
            trigger.font_weight(gpui::FontWeight::MEDIUM)
        })
        .text_color(rgb(if placeholder {
            tokens.ui.text_muted
        } else if modern {
            tokens.ui.text_heading
        } else {
            tokens.ui.text
        }))
        .opacity(opacity)
        // Native select-like controls share the same chrome. The caller owns
        // whether this is an interactive select cursor or a read-only display.
        .cursor(cursor)
        .when(cursor == CursorStyle::PointingHand, |trigger| {
            let hover_border = crate::surface::control_hover_border_color(tokens);
            trigger.hover(move |style| style.bg(hover_bg).border_color(hover_border))
        })
        .child(div().flex_1().min_w(px(0.0)).truncate().child(value))
        .when(show_chevron, |trigger| {
            let chevron_slot = if modern {
                div()
                    .ml(px(tokens.spacing.two))
                    .size(px(20.0))
                    .flex_none()
                    .rounded(px(6.0))
                    .bg(crate::surface::control_soft_fill_color(tokens))
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(0.88)
            } else {
                div()
                    .ml(px(tokens.spacing.two))
                    .size(px(tokens.metrics.ui_select_check_size))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(rgb(tokens.ui.text_muted))
                    .opacity(0.72)
            };
            trigger.child(
                chevron_slot
                    // Use the shared Lucide asset instead of a font glyph so
                    // select affordances render consistently across locales.
                    .child(
                        svg()
                            .path(SELECT_CHEVRON_DOWN_PATH)
                            .size(px(chevron_size))
                            .text_color(rgb(tokens.ui.text_muted)),
                    ),
            )
        })
}

pub fn select_trigger_focus_visible(tokens: &ThemeTokens, trigger: Div, focused: bool) -> Div {
    if !focused {
        return trigger;
    }
    // Tauri SelectTrigger gets the same focus-visible ring as shadcn Button.
    // Native select owners pass keyboard focus explicitly so mouse-opened
    // dropdowns do not show the keyboard ring.
    trigger.shadow(tauri_focus_visible_ring(tokens))
}

pub fn select_popup(tokens: &ThemeTokens, width: f32) -> crate::scroll::Scrollable<Div> {
    select_popup_with_max_height(tokens, width, tokens.metrics.ui_select_max_height)
}

pub fn select_popup_with_max_height(
    tokens: &ThemeTokens,
    width: f32,
    max_height: f32,
) -> crate::scroll::Scrollable<Div> {
    use crate::scroll::ScrollableElement;
    let modern = tokens.is_modern_shell();
    let padding = if modern {
        tokens.metrics.ui_menu_padding.max(4.0)
    } else {
        tokens.metrics.ui_menu_padding
    };
    // Radix SelectContent is portal-hosted and pointer/wheel input inside it
    // does not bubble to the trigger row, scroll container, or terminal behind.
    menu_surface_chrome(tokens)
        .min_w(px(width.max(tokens.metrics.ui_select_min_width)))
        .max_h(px(max_height))
        .p(px(padding))
        .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
            cx.stop_propagation();
        })
        .on_mouse_down(MouseButton::Right, |_event, _window, cx| {
            cx.stop_propagation();
        })
        .overflow_y_scrollbar()
        .id("select-popup-scroll")
        .stop_scroll_propagation()
}

pub fn select_event_boundary(menu: Div) -> Div {
    // Custom select-like popups share SelectContent's event-island semantics
    // even when a feature needs bespoke sizing or positioning.
    menu.on_mouse_down(MouseButton::Left, |_event, _window, cx| {
        cx.stop_propagation();
    })
    .on_mouse_down(MouseButton::Right, |_event, _window, cx| {
        cx.stop_propagation();
    })
    .on_scroll(|_, _, cx| cx.stop_propagation())
}

pub fn select_panel_popup_with_max_height(
    tokens: &ThemeTokens,
    width: f32,
    max_height: f32,
) -> crate::scroll::Scrollable<Div> {
    select_popup_with_max_height(tokens, width, max_height)
}

pub fn select_overlay_popup(tokens: &ThemeTokens, width: f32) -> crate::scroll::Scrollable<Div> {
    select_popup(tokens, width)
}

pub fn select_overlay_popup_with_max_height(
    tokens: &ThemeTokens,
    width: f32,
    max_height: f32,
) -> crate::scroll::Scrollable<Div> {
    select_popup_with_max_height(tokens, width, max_height)
}

pub fn select_panel_overlay_popup_with_max_height(
    tokens: &ThemeTokens,
    width: f32,
    max_height: f32,
) -> crate::scroll::Scrollable<Div> {
    select_panel_popup_with_max_height(tokens, width, max_height)
}

pub fn select_option(tokens: &ThemeTokens, label: impl Into<String>, selected: bool) -> Div {
    select_item_with_state(tokens, label.into(), selected, false, true).cursor_pointer()
}

/// Same chrome as `select_option` for rows that carry more than one text
/// column (for example container name + image + state); the element fills the
/// row ahead of the trailing check slot.
pub fn select_option_element(
    tokens: &ThemeTokens,
    content: impl IntoElement,
    selected: bool,
) -> Div {
    select_item_with_state(tokens, content, selected, false, true).cursor_pointer()
}

pub fn select_option_highlighted(
    tokens: &ThemeTokens,
    label: impl Into<String>,
    selected: bool,
    highlighted: bool,
) -> Div {
    // Radix SelectItem keeps keyboard highlight separate from the selected
    // checkmark. Expose that state for portal/select popups that are not using
    // the inline select row primitive.
    select_item_with_state(tokens, label.into(), selected, highlighted, true).cursor_pointer()
}

/// Same highlighted chrome as `select_option_highlighted` for structured rows
/// with leading icons or secondary metadata ahead of the trailing check slot.
pub fn select_option_element_highlighted(
    tokens: &ThemeTokens,
    content: impl IntoElement,
    selected: bool,
    highlighted: bool,
) -> Div {
    select_item_with_state(tokens, content, selected, highlighted, true).cursor_pointer()
}

pub fn select_option_is_actionable(disabled: bool, loading: bool) -> bool {
    // Radix SelectItem and browser-backed option rows do not invoke selection
    // while disabled. Loading rows use the same guard because the label may
    // remain visible while async state settles.
    !(disabled || loading)
}

pub fn select_option_action(
    option: Div,
    disabled: bool,
    loading: bool,
    listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> Div {
    if select_option_is_actionable(disabled, loading) {
        option.on_mouse_down(MouseButton::Left, listener)
    } else {
        option.cursor(CursorStyle::OperationNotAllowed)
    }
}

pub fn select_content(tokens: &ThemeTokens) -> Div {
    menu_surface_chrome(tokens)
        .relative()
        .max_h(px(tokens.metrics.ui_select_max_height))
        .min_w(px(tokens.metrics.ui_select_min_width))
        .child(div().p(px(tokens.metrics.ui_menu_padding)))
}

pub fn select_item(tokens: &ThemeTokens, label: impl Into<String>, selected: bool) -> Div {
    select_item_with_state(tokens, label.into(), selected, false, false)
}

fn select_item_with_state(
    tokens: &ThemeTokens,
    content: impl IntoElement,
    selected: bool,
    highlighted: bool,
    interactive: bool,
) -> Div {
    let modern = tokens.is_modern_shell();
    let surface_inset = tokens.metrics.ui_menu_padding * SELECT_OPTION_SURFACE_INSET_RATIO;
    let item_radius = if modern {
        tokens.radii.md.max(8.0)
    } else {
        tokens.radii.md
    };
    let selected_bg = if modern {
        crate::surface::color_with_alpha(
            tokens.ui.accent,
            if tokens.ui.is_light() { 0x16 } else { 0x24 },
        )
    } else {
        rgba((tokens.ui.bg_hover << 8) | 0x80)
    };
    let hover_bg = if modern {
        if selected {
            crate::surface::color_with_alpha(
                tokens.ui.accent,
                if tokens.ui.is_light() { 0x1f } else { 0x2e },
            )
        } else {
            crate::surface::control_soft_hover_color(tokens)
        }
    } else {
        rgb(tokens.ui.bg_hover)
    };
    let option_surface = div()
        .absolute()
        .inset_0()
        .when(modern, |surface| surface.my(px(1.0)))
        .when(!modern, |surface| surface.m(px(surface_inset)))
        .rounded(px(item_radius))
        .bg(if highlighted && !selected {
            if modern {
                crate::surface::control_soft_hover_color(tokens)
            } else {
                rgba((tokens.ui.bg_hover << 8) | TAURI_INLINE_SELECT_HIGHLIGHT_BG_ALPHA)
            }
        } else if selected {
            selected_bg
        } else {
            rgba(0x00000000)
        })
        .when(highlighted && !selected && !modern, |surface| {
            surface.shadow_sm()
        })
        .when(interactive, |surface| {
            // Keep the hover shadow inside a clipped row canvas so moving
            // directly between options clears and repaints the whole effect.
            surface.hover(move |hovered| {
                let hovered = hovered.bg(hover_bg);
                if modern { hovered } else { hovered.shadow_sm() }
            })
        });

    let check_badge = if modern {
        div()
            .absolute()
            .right(px(tokens.metrics.ui_menu_item_padding_x))
            .size(px(18.0))
            .rounded_full()
            .when(selected, |slot| {
                slot.bg(crate::surface::color_with_alpha(
                    tokens.ui.accent,
                    if tokens.ui.is_light() { 0x1e } else { 0x30 },
                ))
            })
            .flex()
            .items_center()
            .justify_center()
            .when(selected, |slot| {
                slot.child(
                    svg()
                        .path("lucide/check.svg")
                        .size(px(11.0))
                        .text_color(rgb(tokens.ui.accent)),
                )
            })
    } else {
        div()
            .absolute()
            .right(px(tokens.metrics.ui_menu_item_padding_x))
            .size(px(tokens.metrics.ui_select_check_size))
            .flex()
            .items_center()
            .justify_center()
            .when(selected, |slot| {
                slot.child(
                    svg()
                        .path("lucide/check.svg")
                        .size(px(tokens.metrics.ui_select_check_size - 1.0))
                        .text_color(rgb(tokens.ui.accent)),
                )
            })
    };

    menu_item_chrome(
        tokens,
        tokens.metrics.ui_menu_item_padding_x,
        tokens.metrics.ui_menu_inset_padding_left,
    )
    .w_full()
    .h(px(if modern {
        (tokens.metrics.ui_control_height - 2.0).max(30.0)
    } else {
        tokens.metrics.ui_control_height
    }))
    .min_w(px(0.0))
    .text_size(px(tokens.metrics.ui_text_sm))
    .when(modern && selected, |item| {
        item.font_weight(gpui::FontWeight::MEDIUM)
            .text_color(rgb(tokens.ui.text_heading))
    })
    .overflow_hidden()
    .child(option_surface)
    .child(check_badge)
    .child(content)
}

pub fn select_label(tokens: &ThemeTokens, label: impl Into<String>) -> Div {
    let modern = tokens.is_modern_shell();
    let label = if modern {
        label.into()
    } else {
        label.into().to_uppercase()
    };
    div()
        .px(px(tokens.metrics.ui_menu_item_padding_x))
        .when(modern, |el| el.pt(px(8.0)).pb(px(3.0)))
        .when(!modern, |el| {
            el.py(px(tokens.metrics.ui_menu_item_padding_y))
        })
        .text_size(px(if modern {
            tokens.metrics.ui_text_2xs
        } else {
            tokens.metrics.ui_text_xs
        }))
        .font_weight(if modern {
            gpui::FontWeight::SEMIBOLD
        } else {
            gpui::FontWeight::BOLD
        })
        .text_color(rgb(tokens.ui.text_muted))
        .child(label)
}

pub fn select_separator(tokens: &ThemeTokens) -> Div {
    menu_separator(tokens)
}
