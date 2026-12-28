use std::{path::Path, rc::Rc};

use gpui::{AnyElement, App, Context, Entity, Rgba, ScrollHandle, WeakEntity, Window};
use oxideterm_connections::ConnectionStore;
use oxideterm_gpui_ui::{ConfirmDialogAction, typography::tauri_ui_font_family};
use oxideterm_settings_model::{
    SettingsDynamicSectionCounts, SettingsNavigationLayout, SettingsSectionId,
};

use super::{
    KnowledgePageData, PreparedSettingsPage, SettingsPageAction, SettingsPageData,
    SettingsPageFrame, SettingsPageWindowAction, SettingsSurfaceBindings, SettingsSurfaceFrame,
    SettingsSurfaceRequest, TriggerPageRuntime,
};
use crate::{
    SettingsInput, SettingsTab, appearance_page::AppearancePageData, components::SettingsControls,
    entity::SettingsWorkspaceEntity, keybinding_page::KeybindingTextRole,
    knowledge_page::KnowledgeSection, mcp_page::McpSettingsFrame,
    remote_shell::RemoteShellIntegrationCardSnapshot, terminal_page::TerminalSettingsSection,
};

pub fn settings_controls_source<H: SettingsSurfaceHost>(
    owner: WeakEntity<H>,
) -> crate::components::SettingsControlsSource {
    Rc::new(move |cx| {
        let owner = owner.upgrade()?;
        Some(owner.read(cx).controls(owner, cx))
    })
}

pub type SettingsDocumentText = Rc<dyn Fn(KeybindingTextRole, u64, String, u32) -> AnyElement>;
pub type McpTargetLabel = Rc<dyn Fn(&oxideterm_public_mcp::ClientRef, &str, &App) -> String>;

/// Supplies live application data and accepts operations that belong to the window or runtime.
pub trait SettingsSurfaceHost: Sized + 'static {
    fn ai_providers(&self) -> Entity<crate::ai::providers::AiProviderSettingsView>;
    fn ai_mcp(&self) -> Entity<crate::ai::mcp::AiMcpSettingsView>;
    fn ai_skills(&self) -> crate::ai::AiSkillData;
    fn settings_state(&self) -> &Entity<SettingsWorkspaceEntity>;
    fn controls(&self, owner: Entity<Self>, cx: &App) -> SettingsControls<'_>;
    fn document_text(&self, owner: Entity<Self>, cx: &App) -> SettingsDocumentText;
    fn scroll_handle(&self, key: &str) -> ScrollHandle;
    fn layout(
        &self,
        data: &mut super::SettingsLayoutData,
        cx: &App,
    ) -> (SettingsDynamicSectionCounts, Vec<u64>, Rgba);
    fn footer_focus(&self) -> Option<ConfirmDialogAction>;
    fn connections(&self) -> &ConnectionStore;
    fn settings_path(&self) -> &Path;
    fn data_directory(&self) -> oxideterm_settings::DataDirectoryInfo;
    fn history_failed(&self) -> bool;
    fn components(&self) -> crate::components::SettingsComponents<'_>;
    fn command_specs(&self) -> (String, String) {
        crate::desktop_controls::command_specs_info(self.settings_path(), self.components().i18n)
    }
    fn local_shells(&self) -> Vec<oxideterm_terminal::ShellInfo>;
    fn focused_input(&self) -> Option<(SettingsInput, &str)>;
    fn app_lock(&self) -> (bool, bool, Option<String>);
    fn appearance(&self, cx: &App) -> AppearancePageData;
    fn background_is_bundled(&self) -> Rc<dyn Fn(&Path) -> bool>;
    fn remote_shell(&self, cx: &App) -> (Option<String>, RemoteShellIntegrationCardSnapshot);
    fn triggers<'a>(&'a self, owner: WeakEntity<Self>) -> TriggerPageRuntime<'a>;
    fn public_mcp(
        &self,
        owner: WeakEntity<Self>,
        prepared: Option<PreparedSettingsPage>,
    ) -> (McpSettingsFrame<'_>, McpTargetLabel);
    fn knowledge<'a>(&'a self, owner: WeakEntity<Self>, cx: &'a App) -> KnowledgePageData<'a>;
    fn knowledge_available(&self, cx: &App) -> bool;
    fn remote_agent_installed(&self, _cx: &App) -> bool {
        false
    }
    fn terminal_font(&self, cx: &App) -> crate::components::TerminalPreviewFont;

    #[cfg(target_os = "windows")]
    fn prepare_local_shells(&mut self, cx: &mut Context<Self>);
    fn prepare_portable(&mut self, cx: &mut Context<Self>);
    fn prepare_knowledge(
        &mut self,
        data: &super::SettingsLayoutData,
        section: SettingsSectionId,
        cx: &mut Context<Self>,
    ) -> KnowledgeSection;
    fn active_theme_preview(&self, cx: &App) -> Option<String>;
    fn keybinding_note(&mut self, note: String, color: u32, cx: &mut Context<Self>) -> AnyElement;
    fn on_scroll(&mut self, cx: &mut Context<Self>);
    fn surface_request(
        &mut self,
        request: SettingsSurfaceRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
    fn page_action(&mut self, action: SettingsPageAction<'_>, cx: &mut Context<Self>);
    fn window_action(
        &mut self,
        action: SettingsPageWindowAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
}

impl SettingsSurfaceBindings {
    pub fn for_host<H: SettingsSurfaceHost>(weak: WeakEntity<H>) -> Self {
        macro_rules! bind {
            (|$owner:ident, $($arg:ident),+| $body:expr) => {{
                let $owner = weak.clone();
                Rc::new(move |$($arg),+| $body)
            }};
        }
        Self {
            frame: bind!(|weak, data, cx| {
                let entity = weak.upgrade()?;
                let host = entity.read(cx);
                let controls = host.controls(entity, cx);
                let (counts, signatures, divider) = host.layout(data, cx);
                Some(SettingsSurfaceFrame {
                    tokens: *controls.tokens,
                    i18n: controls.i18n.clone(),
                    has_background: controls.has_background,
                    ui_font: tauri_ui_font_family(&controls.settings.appearance.ui_font_family),
                    groups: SettingsNavigationLayout::from_persisted_groups(
                        &controls.settings.settings_navigation.groups,
                    )
                    .into_groups(),
                    counts,
                    signatures,
                    divider,
                })
            }),
            page: bind!(|weak, section, prepared, cx| {
                SettingsPageFrame::from_host(weak.upgrade()?, section, prepared, cx)
            }),
            prepare_page: bind!(|weak, section, data, cx| {
                use SettingsSectionId::*;
                match section {
                    NetworkPublicMcp => Some(PreparedSettingsPage::Mcp(
                        data.clients.clone(),
                        data.approvals.clone(),
                    )),
                    #[cfg(target_os = "windows")]
                    TerminalLocalShell | TerminalLocalShellProfile => {
                        let _ = weak.update(cx, |host, cx| host.prepare_local_shells(cx));
                        None
                    }
                    PortableRuntime => {
                        let _ = weak.update(cx, |host, cx| host.prepare_portable(cx));
                        None
                    }
                    KnowledgeError
                    | KnowledgeCollections
                    | KnowledgeDocuments
                    | KnowledgeEmbeddingConfig => weak
                        .update(cx, |host, cx| host.prepare_knowledge(data, section, cx))
                        .ok()
                        .map(PreparedSettingsPage::Knowledge),
                    AppearanceTheme | AppearanceBackground => {
                        prepare_appearance(weak.upgrade()?, section, cx)
                    }
                    _ => None,
                }
            }),
            scrolled: bind!(|weak, cx| {
                let _ = weak.update(cx, |host, cx| host.on_scroll(cx));
            }),
            keybinding_note: bind!(|weak, note, color, cx| weak
                .update(cx, |host, cx| host.keybinding_note(note, color, cx))
                .ok()),
            dispatch: bind!(|weak, request, window, cx| {
                let _ = weak.update(cx, |host, cx| host.surface_request(request, window, cx));
            }),
            search_field: bind!(|weak, value, focused, cx| {
                let owner = weak.upgrade()?;
                let controls = owner.read(cx).controls(owner, cx);
                let mut ime = controls.ime.frame(SettingsInput::SettingsSearch, value, cx);
                ime.focused = focused;
                Some(controls.navigation_search_field(ime, controls.dispatch.clone()))
            }),
            knowledge_available: bind!(|weak, cx| weak
                .upgrade()
                .is_some_and(|host| host.read(cx).knowledge_available(cx))),
        }
    }
}

fn prepare_appearance<H: SettingsSurfaceHost>(
    owner: Entity<H>,
    section: SettingsSectionId,
    cx: &mut App,
) -> Option<PreparedSettingsPage> {
    use crate::appearance_page::AppearancePreview;
    let host = owner.read(cx);
    let state = host.settings_state().clone();
    let controls = host.controls(owner, cx);
    if section == SettingsSectionId::AppearanceTheme {
        let hovered = host.active_theme_preview(cx);
        let preview = AppearancePreview {
            tokens: *controls.tokens,
            i18n: controls.i18n,
            state: &state,
            open_settings_select: controls.open_select,
            hovered_theme: hovered.as_deref(),
        };
        let player = state.read(cx).theme_background_preview.clone();
        let (element, preferences) = preview.prepare(controls.settings, player.clone(), true, cx);
        player.update(cx, |preview, cx| preview.set_preferences(preferences, cx));
        return Some(PreparedSettingsPage::ThemePreview(element));
    }
    let resolved = state
        .read(cx)
        .background_settings_for_controls(controls.settings);
    let animated = state.update(cx, |state, cx| {
        state.background_media_is_animated(resolved.image.as_deref(), cx)
    });
    // Keep a single live Appearance preview inside the Theme section so the
    // Background card stays compact and avoids repeating the same preview.
    Some(PreparedSettingsPage::Background {
        style: Box::new(resolved),
        preview: None,
        animated,
    })
}

impl<'a> SettingsPageFrame<'a> {
    pub fn from_host<H: SettingsSurfaceHost>(
        owner: Entity<H>,
        section: SettingsSectionId,
        prepared: Option<PreparedSettingsPage>,
        cx: &'a App,
    ) -> Option<Self> {
        use SettingsSectionId::*;
        let weak = owner.downgrade();
        let host = owner.read(cx);
        let state = host.settings_state().read(cx);
        let data = match section {
            AiGeneralSettings | AiGeneralPrivacy | AiToolsWebSearch => SettingsPageData::AiBasic,
            AiContextSystemPrompt | AiContextMemory | AiToolsToolUse => SettingsPageData::AiContext,
            AiContextModelWindows => {
                SettingsPageData::AiContextWindows(settings_controls_source(weak.clone()))
            }
            AiProvidersSettings => SettingsPageData::AiProviders(host.ai_providers()),
            AiToolsMcpServers => SettingsPageData::AiMcp(host.ai_mcp()),
            AiToolsAgents => SettingsPageData::AiSubagents,
            AiToolsSkills => SettingsPageData::AiSkills(host.ai_skills()),
            GeneralAppLock => {
                let (configured, pending, error) = host.app_lock();
                SettingsPageData::AppLock(configured, pending, error)
            }
            GeneralStartup
            | GeneralWindowBehavior
            | GeneralPrivacy
            | GeneralLanguage
            | GeneralOfflineMode
            | GeneralExternalConnectionUris
            | GeneralDataDirectory
            | GeneralCliCompanion
            | TerminalCommandHistory
            | TerminalCommandBarControls
            | TerminalCommandBarFocusHandoff
            | TerminalCommandBarQuickCommands
            | TerminalAwarenessControls => SettingsPageData::General {
                data_dir: (section == GeneralDataDirectory).then(|| host.data_directory()),
                history_failed: host.history_failed(),
                command_specs: if section == TerminalCommandBarQuickCommands {
                    host.command_specs()
                } else {
                    Default::default()
                },
            },
            TerminalLocalShell
            | TerminalLocalShellProfile
            | TerminalLocalPrivilegeCredentials
            | ConnectionsReconnect => SettingsPageData::LocalTerminal {
                shells: host.local_shells(),
                focused_input: host.focused_input(),
                credential_count: host
                    .connections()
                    .privilege_credential_count(
                        oxideterm_connections::LOCAL_SHELL_PRIVILEGE_CONNECTION_ID,
                    )
                    .unwrap_or_default(),
            },
            PortableRuntime => SettingsPageData::Portable(host.settings_path()),
            KeybindingsToolbar | KeybindingsScope(_) => {
                SettingsPageData::Keybindings(state.shortcuts.catalog.borrow().clone())
            }
            KnowledgeError
            | KnowledgeCollections
            | KnowledgeDocuments
            | KnowledgeEmbeddingConfig => {
                let Some(PreparedSettingsPage::Knowledge(content)) = prepared else {
                    return None;
                };
                SettingsPageData::Knowledge(content, host.knowledge(weak.clone(), cx))
            }
            AppearanceTheme | AppearanceBackground | AppearanceLayout | AppearanceEffects
            | AppearanceAppIcon => SettingsPageData::Appearance(
                host.appearance(cx),
                prepared,
                host.background_is_bundled(),
            ),
            TerminalAwarenessShellIntegration => {
                let (title, snapshot) = host.remote_shell(cx);
                SettingsPageData::RemoteShell(title, snapshot)
            }
            TerminalAwarenessTriggers => SettingsPageData::Triggers(host.triggers(weak.clone())),
            NetworkPublicMcp => {
                let (frame, label) = host.public_mcp(weak.clone(), prepared);
                SettingsPageData::Mcp(frame, label)
            }
            ConnectionsDefaults
            | ConnectionsGroups
            | ConnectionsDisplay
            | ConnectionsIdleTimeout
            | ConnectionsRetention
            | ConnectionsHostTools
            | ConnectionsSshKeys
            | DiscoverySources
            | ConnectionsSshConfigImport
            | ConnectionsImporters => {
                SettingsPageData::Connections(host.connections(), host.footer_focus())
            }
            ConnectionsKnownHosts => SettingsPageData::KnownHosts,
            SshLoginCredentials | PrivilegeCredentials | PrivilegeTotp => {
                SettingsPageData::Credentials(host.connections())
            }
            NetworkSharedProxy | NetworkRouting => SettingsPageData::Proxy,
            HelpVersion | HelpDiagnostics | HelpTechStack | HelpResources | HelpSafety
            | HelpLegal => SettingsPageData::Help(chrono::Local::now().format("%Y").to_string()),
            TerminalHighlightSelection | TerminalHighlightSemantic | TerminalHighlightRules => {
                SettingsPageData::Highlight
            }
            _ => match state.route_snapshot().active_tab {
                SettingsTab::Sftp => SettingsPageData::Sftp,
                SettingsTab::Ide => SettingsPageData::Ide {
                    remote_agent_installed: host.remote_agent_installed(cx),
                },
                SettingsTab::Terminal => SettingsPageData::Terminal(match section {
                    TerminalDisplayFont => TerminalSettingsSection::Font {
                        custom_cjk: state.terminal_cjk_font_custom,
                        preview: host.terminal_font(cx),
                    },
                    TerminalDisplayBehavior => TerminalSettingsSection::DisplayBehavior,
                    TerminalDisplayCursor => TerminalSettingsSection::Cursor,
                    TerminalDisplayCommandMarks => TerminalSettingsSection::CommandMarks,
                    TerminalDisplayBuffer => TerminalSettingsSection::Buffer,
                    TerminalInputClipboard => TerminalSettingsSection::Clipboard,
                    TerminalInputMouseLinks => TerminalSettingsSection::MouseLinks,
                    TerminalInputKeyboard => TerminalSettingsSection::Keyboard,
                    TerminalTransferInBand => TerminalSettingsSection::InBandTransfer,
                    TerminalTransferXmodem => TerminalSettingsSection::Xmodem,
                    TerminalTransferKermit => TerminalSettingsSection::Kermit,
                    TerminalLoggingSession => TerminalSettingsSection::SessionLogging {
                        default_directory:
                            crate::terminal_page::terminal_session_log_root_directory(
                                host.settings_path(),
                                None,
                            )
                            .to_string_lossy()
                            .into_owned(),
                    },
                    _ => return None,
                }),
                _ => return None,
            },
        };

        Some(Self {
            text: host.document_text(owner.clone(), cx),
            controls: host.controls(owner, cx),
            data,
            scroll: Rc::new({
                let weak = weak.clone();
                move |key, cx| {
                    weak.upgrade()
                        .map(|host| host.read(cx).scroll_handle(key))
                        .unwrap_or_default()
                }
            }),
            action: Rc::new({
                let weak = weak.clone();
                move |action, cx| {
                    let _ = weak.update(cx, |host, cx| host.page_action(action, cx));
                }
            }),
            window_action: Rc::new(move |action, window, cx| {
                let _ = weak.update(cx, |host, cx| host.window_action(action, window, cx));
            }),
        })
    }
}
