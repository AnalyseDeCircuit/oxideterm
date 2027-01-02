use super::*;
use crate::{
    appearance_page::CoreAppearancePage,
    components::{SettingsWindowDispatch, TerminalPreviewFont, settings_mono_font_family},
    help_page::{HelpPresentation, HelpRequest, SettingsMarkdownDialog},
    keybinding_page::{KeybindingPageView, KeybindingRequest, KeybindingTextRole},
    proxy_page::ProxyPresentation,
    select_menu::{CoreSelectMenu, settings_select_popover},
    terminal_page::TerminalSettingsSection,
    theme_editor::{ThemeEditorBody, ThemeEditorFrame},
};
use oxideterm_gpui_ui::motion::ExitPhase;

pub(super) fn tokens(settings: &PersistedSettings, dark: bool) -> ThemeTokens {
    use oxideterm_theme::{UiDensityProfile, UiRadii};
    // Only RGB swatches are needed here. The runtime terminal parser interns selection colors.
    let app = oxideterm_settings_model::ThemeTarget::Application.resolved_id(settings, dark);
    let terminal = oxideterm_settings_model::ThemeTarget::Terminal.resolved_id(settings, dark);
    let mut tokens = ThemeTokens::from_builtin(oxideterm_theme::theme_by_id(app));
    tokens.ui = oxideterm_settings_model::theme_ui_colors(settings, app);
    tokens.terminal = crate::theme_picker::appearance_theme_palette(settings, terminal);
    tokens.refresh_palette_metrics();
    let radius = settings.appearance.border_radius as f32;
    tokens.radii = UiRadii {
        xs: (radius - 4.0).max(0.0),
        sm: (radius - 2.0).max(0.0),
        md: radius,
        lg: radius + 4.0,
        active_indicator: radius.clamp(1.0, 2.0),
    };
    tokens.apply_density(match settings.appearance.ui_density {
        oxideterm_settings::UiDensity::Compact => UiDensityProfile::Compact,
        oxideterm_settings::UiDensity::Comfortable => UiDensityProfile::Comfortable,
        oxideterm_settings::UiDensity::Spacious => UiDensityProfile::Spacious,
    });
    tokens.apply_shell_style(match settings.appearance.ui_style {
        oxideterm_settings::UiStyle::Classic => oxideterm_theme::UiShellStyle::Classic,
        oxideterm_settings::UiStyle::Modern => oxideterm_theme::UiShellStyle::Modern,
    });
    tokens.apply_ui_font_scale(
        settings.appearance.ui_font_size as f32 / oxideterm_settings::DEFAULT_UI_FONT_SIZE as f32,
    );
    tokens.apply_motion(match settings.appearance.animation_speed {
        oxideterm_settings::AnimationSpeed::Off => oxideterm_theme::UiMotionProfile::Off,
        oxideterm_settings::AnimationSpeed::Reduced => oxideterm_theme::UiMotionProfile::Reduced,
        oxideterm_settings::AnimationSpeed::Normal => oxideterm_theme::UiMotionProfile::Normal,
        oxideterm_settings::AnimationSpeed::Fast => oxideterm_theme::UiMotionProfile::Fast,
    });
    tokens
}

fn font_preview(settings: &PersistedSettings, cx: &App) -> TerminalPreviewFont {
    use oxideterm_gpui_terminal_view::metrics::{
        resolve_portable_terminal_font, terminal_letter_spacing_for_font,
        terminal_line_height_for_font,
    };
    let term = &settings.terminal;
    let resolved = resolve_portable_terminal_font(cx.text_system(), term);
    let size = px(term.font_size as f32);
    let spacing = (term.character_spacing
        * oxideterm_settings::TERMINAL_CHARACTER_SPACING_BASELINE_SCALE) as f32;
    TerminalPreviewFont {
        line_height: terminal_line_height_for_font(
            cx.text_system(),
            &resolved.font,
            size,
            term.line_height as f32,
        ),
        letter_spacing: terminal_letter_spacing_for_font(
            cx.text_system(),
            &resolved.font,
            size,
            spacing,
        ),
        font: resolved.font,
        font_size: size,
        unavailable_families: resolved.unavailable_families,
    }
}

pub(super) fn render_section(
    owner: &Entity<PageState>,
    tokens: &ThemeTokens,
    dark: bool,
    section: SettingsSectionId,
    dispatch: SettingsWindowDispatch,
    cx: &App,
) -> AnyElement {
    use SettingsSectionId::*;
    let state = owner.read(cx);
    let c = state.controls(tokens, dispatch);
    if state.host == SettingsHost::Browser {
        if let Some(limit) = availability::restriction(section) {
            return limit.render(&c, section, cx);
        }
        match section {
            ConnectionsDisplay => return c.connection_preference_card(section, cx),
            ConnectionsSshConfigImport => {
                return availability::import_card(&c, state.import_connections.clone(), cx);
            }
            AppearanceBackground if state.wallpaper_gallery.is_none() => {
                return availability::Restriction {
                    title: "settings_view.terminal.bg_title",
                    reason: "settings_view.web_limits.desktop",
                }
                .disabled_card(&c, cx);
            }
            AppearanceAppIcon if state.app_icon_picker.is_none() => {
                return availability::Restriction {
                    title: "settings_view.appearance.app_icon",
                    reason: "settings_view.web_limits.desktop",
                }
                .disabled_card(&c, cx);
            }
            _ => {}
        }
    }
    match section {
        GeneralLanguage
        | GeneralPrivacy
        | GeneralWindowBehavior
        | GeneralOfflineMode
        | GeneralExternalConnectionUris => {
            c.general_preference_section(section, state.host != SettingsHost::Browser, cx)
        }
        AiGeneralSettings | AiGeneralPrivacy | AiToolsWebSearch => {
            crate::ai::basic::basic_section(&c, section, true, cx)
        }
        AiContextSystemPrompt | AiContextMemory | AiToolsToolUse => {
            crate::ai::context::AiContextPage {
                controls: c,
                state: owner,
            }
            .render(section, cx)
        }
        AiContextModelWindows => {
            let state = owner.downgrade();
            let dispatch = c.dispatch.clone();
            crate::ai::context_windows::render(
                &c,
                owner,
                Rc::new(move |cx| {
                    let entity = state.upgrade()?;
                    let s = entity.read(cx);
                    Some(s.controls(&s.tokens_cache, dispatch.clone()))
                }),
                false,
                cx,
            )
        }
        AiToolsAgents => crate::ai::subagents::render(&c, false, cx),
        AiToolsSkills => {
            let enabled = state.settings.ai.enabled;
            let card = c.settings_card(
                "settings_view.ai.skills_title",
                "",
                vec![
                    div()
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .text_color(rgb(tokens.ui.text_muted))
                        .child(state.i18n.t("settings_view.ai.skills_empty"))
                        .into_any_element(),
                ],
            );
            crate::ai::available(card, enabled)
        }
        AiToolsMcpServers => {
            let enabled = state.settings.ai.enabled;
            let card = c.settings_card("settings_view.ai.mcp_title", "", vec![]);
            crate::ai::available(card, enabled)
        }
        PortableRuntime => c.settings_card(
            "settings_view.general.portable_runtime",
            "",
            vec![
                div()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(tokens.ui.text_muted))
                    .line_height(px(18.0))
                    .child(
                        state
                            .i18n
                            .t("settings_view.general.portable_activation_disabled"),
                    )
                    .into_any_element(),
            ],
        ),
        PrivilegeCredentials => c.settings_card(
            "settings_view.privilege_credentials.scopes",
            "",
            vec![
                div()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(tokens.ui.text_muted))
                    .line_height(px(18.0))
                    .child(state.i18n.t("sessionManager.privilege_credentials.empty"))
                    .into_any_element(),
            ],
        ),
        KnowledgeEmbeddingConfig => library::render(&c, section, owner, cx),
        ConnectionsKnownHosts => {
            let hosts = &state.known_hosts;
            let owner = owner.downgrade();
            c.known_hosts_list(
                &hosts.snapshot,
                &hosts.query,
                hosts.selected.as_ref(),
                &hosts.scroll,
                hosts.handler.is_some(),
                None,
                Rc::new(move |request, cx| {
                    let _ = owner.update(cx, |s, cx| s.known_hosts_action(request, cx));
                }),
                cx,
            )
        }
        NetworkSharedProxy | NetworkRouting => {
            let owner = owner.downgrade();
            ProxyPresentation {
                controls: c,
                password: None,
                probe: state.probe.form.clone(),
                can_probe: state.probe.handler.is_some(),
                dispatch: Rc::new(move |request, cx| {
                    let _ = owner.update(cx, |s, cx| s.proxy_action(request, cx));
                }),
            }
            .section(section, cx)
        }
        HelpVersion | HelpDiagnostics | HelpTechStack | HelpResources | HelpSafety | HelpLegal => {
            let owner = owner.downgrade();
            let toggle_owner = owner.clone();
            let page = HelpPresentation {
                controls: c,
                year: &chrono::Utc::now().format("%Y").to_string(),
                community_expanded: state.help_community_expanded,
                toggle_community: Rc::new(move |cx| {
                    let _ = toggle_owner.update(cx, |s, cx| {
                        s.help_community_expanded = !s.help_community_expanded;
                        cx.notify();
                    });
                }),
                dispatch: Rc::new(move |request, cx| match request {
                    HelpRequest::Url(url) => cx.open_url(url),
                    HelpRequest::Legal | HelpRequest::ThirdParty => {
                        let _ = owner.update(cx, |s, cx| {
                            s.fields.blur();
                            s.document = Some((
                                matches!(request, HelpRequest::ThirdParty),
                                Default::default(),
                            ));
                            cx.notify();
                        });
                    }
                    _ => unreachable!("desktop help operations are not mounted"),
                }),
            };
            if state.host == SettingsHost::Browser {
                page.browser_section(section, state.browser_report.clone(), cx)
            } else {
                page.section(section, cx)
            }
        }
        SftpOpening | SftpEditing | SftpPerformance | SftpConflict => c.settings_sftp_section(
            section,
            #[cfg(not(target_family = "wasm"))]
            None,
            cx,
        ),
        IdeEditing | IdeTypography | IdeAgent | IdeAgentPrivacy => {
            c.settings_ide_section(section, state.ide_custom, false, cx)
        }
        AppearanceTheme | AppearanceBackground | AppearanceLayout | AppearanceEffects
        | AppearanceAppIcon => {
            let settings_owner = owner;
            let owner = owner.downgrade();
            let page = CoreAppearancePage {
                controls: c,
                system_dark: dark,
                edit_scheme: state.edit_scheme(dark),
                theme_gallery_target: state.theme_gallery_target,
                theme_gallery_filter: state.theme_gallery_filter,
                ui_font_custom: state.ui_font_custom,
                onboarding: false,
                desktop: false,
                dispatch: Rc::new(move |action, cx| {
                    let _ = owner.update(cx, |s, cx| s.appearance(action, dark, cx));
                }),
            };
            match section {
                AppearanceBackground => wallpaper::card(&page, settings_owner, cx),
                AppearanceTheme => page.theme_card(&state.settings, None, cx),
                AppearanceLayout => page.appearance_layout_card(&state.settings, cx),
                AppearanceEffects => {
                    page.effects_card(vec![page.animation_row(&state.settings, cx)], None)
                }
                AppearanceAppIcon => {
                    if let Some((variants, size, source)) = state.app_icon_picker {
                        page.appearance_app_icon_card(&state.settings, variants, size, source)
                    } else {
                        div().into_any_element()
                    }
                }
                _ => unreachable!(),
            }
        }
        KeybindingsToolbar | KeybindingsScope(_) => keybindings(owner, &c, false, section, cx),
        TerminalLocalShell => c.settings_card(
            "settings_view.local_terminal.shell",
            "",
            vec![
                c.setting_row(
                    "settings_view.local_terminal.default_cwd",
                    "",
                    c.settings_text_input_control(
                        SettingsInput::LocalDefaultCwd,
                        state
                            .settings
                            .local_terminal
                            .default_cwd
                            .clone()
                            .unwrap_or_default(),
                        "~".to_string(),
                        tokens.metrics.settings_select_width,
                        cx,
                    ),
                    cx,
                ),
            ],
        ),
        TerminalLocalShellProfile => c.settings_card(
            "settings_view.local_terminal.shell_profile",
            "",
            vec![c.bool_row(
                "settings_view.local_terminal.load_shell_profile",
                "",
                state.settings.local_terminal.load_shell_profile,
                crate::options::set_load_shell_profile,
                cx,
            )],
        ),
        TerminalLocalPrivilegeCredentials => c.settings_card(
            "settings_view.privilege_credentials.scopes",
            "",
            vec![
                div()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(tokens.ui.text_muted))
                    .child(state.i18n.t("sessionManager.privilege_credentials.empty"))
                    .into_any_element(),
            ],
        ),
        TerminalCommandHistory
        | TerminalCommandBarControls
        | TerminalCommandBarFocusHandoff
        | TerminalCommandBarQuickCommands
        | TerminalAwarenessControls => c.command_bar_section(
            section,
            crate::general_page::CommandBarControls {
                browser: state.host == SettingsHost::Browser,
                ..Default::default()
            },
            cx,
        ),
        TerminalAwarenessShellIntegration => c.settings_card(
            "settings_view.connections.shell_integration.mode_label",
            "",
            vec![],
        ),
        TerminalAwarenessTriggers => {
            c.settings_card("settings_view.terminal.triggers.title", "", vec![])
        }
        TerminalHighlightSelection => c.highlight_selection_card(&state.settings, cx),
        TerminalHighlightSemantic => c.semantic_card(vec![], cx),
        TerminalHighlightRules => c.rules_card(None, vec![], |_| None, None),
        _ => terminal_card(&c, section, state.terminal_custom, cx),
    }
}
pub(super) fn terminal_card(
    c: &SettingsControls<'_>,
    section: SettingsSectionId,
    custom_cjk: bool,
    cx: &App,
) -> AnyElement {
    use SettingsSectionId::*;
    c.terminal_settings_section(
        match section {
            TerminalDisplayFont => TerminalSettingsSection::Font {
                custom_cjk,
                preview: font_preview(c.settings, cx),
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
                default_directory: "~/logs/terminal".into(),
            },
            _ => unreachable!("only supported sections are mounted"),
        },
        cx,
    )
}
fn keybindings(
    owner: &Entity<PageState>,
    c: &SettingsControls<'_>,
    reset: bool,
    section: SettingsSectionId,
    cx: &App,
) -> AnyElement {
    let state = owner.read(cx);
    let search = |cx: &App| {
        c.keybinding_search_field(
            c.ime.frame(
                SettingsInput::KeybindingSearch,
                state.shortcuts.keybinding_search_query(),
                cx,
            ),
            c.dispatch.clone(),
        )
    };
    let label = |_: KeybindingTextRole, _, value: String, color: u32| {
        div().text_color(rgb(color)).child(value).into_any_element()
    };
    let weak = owner.downgrade();
    let page = KeybindingPageView {
        components: c.components,
        state: owner,
        catalog: &state.catalog,
        search: &search,
        label: &label,
        edit: c.dispatch.clone(),
        dispatch: Rc::new(move |req: KeybindingRequest, cx| {
            let _ = weak.update(cx, |s, cx| s.shortcut(req, cx));
        }),
    };
    if reset {
        page.render_keybinding_reset_all_confirm_dialog(cx)
    } else {
        page.settings_keybindings_section(section, cx)
    }
}

impl PortableSettingsSurface {
    pub(super) fn overlays(
        &self,
        tokens: &ThemeTokens,
        dispatch: SettingsWindowDispatch,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let mut layers = Vec::new();
        let state = self.state.read(cx);
        if let Some(editor) = &state.ai_editor
            && editor.read(cx).is_open()
        {
            layers.push(editor.clone().into_any_element());
        }
        if state.ai_confirm.read(cx).state().is_some() {
            layers.push(state.ai_confirm.clone().into_any_element());
        }
        if let Some((third_party, scroll)) = &state.document {
            let owner = self.state.downgrade();
            layers.push(
                SettingsMarkdownDialog {
                    tokens,
                    i18n: &state.i18n,
                    phase: ExitPhase::Visible,
                    focus: None,
                    options: oxideterm_gpui_markdown::MarkdownOptions::from_theme(tokens),
                    actions: Default::default(),
                }
                .legal_notice(*third_party, scroll, move |_, cx| {
                    let _ = owner.update(cx, |s, cx| {
                        s.document = None;
                        cx.notify();
                    });
                }),
            );
        }
        if state.reset_open {
            layers.push(keybindings(
                &self.state,
                &state.controls(tokens, dispatch.clone()),
                true,
                SettingsSectionId::KeybindingsToolbar,
                cx,
            ));
        }
        if let Some(editor) = state.editor.clone() {
            let frame = ThemeEditorFrame {
                tokens: *tokens,
                i18n: state.i18n.clone(),
                mono_font: settings_mono_font_family(&state.settings),
                scroll: state.editor_scroll.clone(),
                open_select: state.select,
                select_origin: Some(oxideterm_gpui_ui::select::BrowserFocusOrigin::Pointer),
            };
            let owner = self.state.downgrade();
            let ime = self.state.downgrade();
            let body = ThemeEditorBody {
                settings: &self.state,
                frame,
                background: None,
                window: dispatch,
                ime: &move |id, value, _, cx| {
                    Some(SettingsImeSource::frame(
                        ime.upgrade()?.read(cx),
                        id,
                        value,
                        cx,
                    ))
                },
                dispatch: Rc::new(move |r, _, cx| {
                    let _ = owner.update(cx, |s, cx| s.editor_action(r, cx));
                }),
                preview: &|editor, frame, _| {
                    let terminal =
                        crate::theme_picker::preview_palette(frame.tokens.terminal, |key| {
                            let index = oxideterm_settings_model::TERMINAL_THEME_COLOR_FIELDS
                                .iter()
                                .position(|f| f.json_key == key)?;
                            oxideterm_settings_model::parse_color_hex(
                                editor.terminal_colors.get(index)?,
                            )
                        });
                    Some(crate::settings_theme_editor_preview(
                        &frame.tokens,
                        &editor.name,
                        terminal,
                        oxideterm_settings_model::editor_ui_colors(&editor.ui_colors),
                        frame.mono_font.clone(),
                        None,
                        editor.background.scope,
                    ))
                },
            };
            layers.extend(body.render_modal(&editor, ExitPhase::Visible, cx));
        }
        let state = self.state.read(cx);
        if let Some(select) = state.select
            && let Some(&anchor) = state.anchors.get(&select.anchor_id())
        {
            let owner = self.state.downgrade();
            let width = f32::from(anchor.bounds.size.width);
            let popup = if select.theme_target().is_some() {
                Some(self.picker.clone().into_any_element())
            } else if select == SettingsSelect::AiProviderTemplate {
                let selected_type = self.ai_providers.read(cx).provider_type().to_owned();
                let providers = self.ai_providers.downgrade();
                let close_owner = self.state.downgrade();
                let mut list = oxideterm_gpui_ui::select::select_overlay_popup(tokens, width);
                for template in oxideterm_ai::AI_PROVIDER_TEMPLATES {
                    let ptype = template.provider_type;
                    let providers = providers.clone();
                    let close_owner = close_owner.clone();
                    list = list.child(oxideterm_gpui_ui::select::select_option_action(
                        oxideterm_gpui_ui::select::select_option(
                            tokens,
                            state.i18n.t(template.label_key),
                            selected_type == ptype,
                        ),
                        false,
                        false,
                        move |_, _, cx| {
                            let _ = providers.update(cx, |v, cx| v.select_type(ptype, cx));
                            let _ = close_owner.update(cx, |s, cx| {
                                s.select = None;
                                cx.notify();
                            });
                            cx.stop_propagation();
                        },
                    ));
                }
                Some(list.into_any_element())
            } else {
                if matches!(
                    select,
                    SettingsSelect::AppearanceUiFont
                        | SettingsSelect::TerminalFontFamily
                        | SettingsSelect::TerminalCjkFontFamily
                        | SettingsSelect::IdeFontFamily
                        | SettingsSelect::IdeCjkFontFamily
                ) {
                    let tokens_val = *tokens;
                    let placeholder = state
                        .i18n
                        .t("settings_view.terminal.font_search_placeholder");
                    self.state.update(cx, |state, cx| {
                        state
                            .font_search
                            .sync_environment(tokens_val, placeholder, cx);
                    });
                }
                let state = self.state.read(cx);
                CoreSelectMenu {
                    settings: &state.settings,
                    tokens,
                    i18n: &state.i18n,
                    owner: &self.state,
                    dispatch: Rc::new(move |req, _, cx| {
                        let _ = owner.update(cx, |s, cx| s.menu_action(req, cx));
                    }),
                }
                .render(state.route.route_snapshot().active_tab, select, width, cx)
            };
            if let Some(popup) = popup {
                let owner = self.state.clone();
                layers.push(settings_select_popover(
                    tokens,
                    select,
                    anchor,
                    popup,
                    move |_, cx| {
                        owner.update(cx, |s, cx| {
                            s.select = None;
                            cx.notify();
                        })
                    },
                ));
            }
        }
        layers
    }
}
