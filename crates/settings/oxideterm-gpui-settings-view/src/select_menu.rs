use crate::*;
use gpui::{AnyElement, App, Entity, MouseDownEvent, Window, prelude::*};
use oxideterm_gpui_ui::{
    modal::overlay_content_boundary,
    select::{
        select_option, select_option_action, select_overlay_popup,
        select_panel_overlay_popup_with_max_height,
    },
};
use oxideterm_i18n::I18n;
use oxideterm_settings::{
    ConnectionPoolSettings, Language, NO_TIMEOUT_SECS, PersistedSettings,
    SettingsApplicationProxyMode, SettingsUpstreamProxyProtocol, SftpPresentationPreference,
};
use oxideterm_theme::{BUILT_IN_THEMES, ThemeTokens};
use std::rc::Rc;

mod network;

#[cfg(not(target_family = "wasm"))]
mod desktop;
#[cfg(not(target_family = "wasm"))]
pub use desktop::*;

pub enum SelectMenuRequest {
    Close,
    Blur,
    Focus(SettingsInput),
    Edit(Box<dyn FnOnce(&mut PersistedSettings)>),
    #[cfg(not(target_family = "wasm"))]
    Background(Box<dyn FnOnce(&mut oxideterm_settings::BackgroundStyle)>),
    #[cfg(not(target_family = "wasm"))]
    RemoteShell(oxideterm_settings::RemoteShellIntegrationMode),
    #[cfg(not(target_family = "wasm"))]
    Trigger(
        bool,
        Box<dyn FnOnce(&mut crate::terminal_triggers::TerminalTriggersSettingsState)>,
    ),
    #[cfg(not(target_family = "wasm"))]
    External(ExternalSelect),
    #[cfg(not(target_family = "wasm"))]
    AddDiscoverySource(Box<oxideterm_settings::DiscoverySource>),
    #[cfg(not(target_family = "wasm"))]
    KnowledgeCollectionScope(Option<String>),
    #[cfg(not(target_family = "wasm"))]
    KnowledgeDocumentFormat(&'static str),
    #[cfg(not(target_family = "wasm"))]
    CloseSemantic,
    #[cfg(not(target_family = "wasm"))]
    CloseHighlight,
    #[cfg(not(target_family = "wasm"))]
    Highlight(
        usize,
        Box<dyn FnOnce(&mut oxideterm_settings::HighlightRule)>,
    ),
    #[cfg(not(target_family = "wasm"))]
    HighlightPreset(Vec<oxideterm_settings::HighlightRule>),
    ProxyAuth(crate::proxy_page::NetworkProxyAuthMode),
    SftpPresentation(SftpPresentationPreference),
}

mod anchored;
pub use anchored::select_popup;

pub fn settings_select_popover(
    tokens: &ThemeTokens,
    select: SettingsSelect,
    anchor: oxideterm_gpui_ui::select::OverlayAnchor,
    content: AnyElement,
    dismiss: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> AnyElement {
    anchored::overlay(
        tokens,
        gpui::SharedString::from(format!("settings-select-popup-{select:?}")),
        anchor,
        content,
        -6.,
        dismiss,
    )
}

pub type SelectMenuDispatch = Rc<dyn Fn(SelectMenuRequest, &mut Window, &mut App)>;

pub trait CoreSelectOwner: Sized + 'static {
    fn custom_cjk(&self, ide: bool) -> bool;
    fn set_custom_cjk(&mut self, ide: bool, custom: bool);
    fn duplicate_id(&self) -> Option<&str>;
    fn duplicate(&mut self, id: &str, cx: &mut gpui::Context<Self>);
}

pub struct CoreSelectMenu<'a, S> {
    pub settings: &'a PersistedSettings,
    pub tokens: &'a ThemeTokens,
    pub i18n: &'a I18n,
    pub owner: &'a Entity<S>,
    pub dispatch: SelectMenuDispatch,
}

#[cfg(target_family = "wasm")]
pub use CoreSelectMenu as SettingsSelectMenu;

struct CoreMenuActions<S> {
    owner: Entity<S>,
    dispatch: SelectMenuDispatch,
}

impl<S> CoreMenuActions<S> {
    fn send(&self, request: SelectMenuRequest, window: &mut Window, cx: &mut App) {
        (self.dispatch)(request, window, cx);
    }
}

impl<S: CoreSelectOwner> CoreSelectMenu<'_, S> {
    fn action<F>(&self, action: F) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + use<F, S>
    where
        F: Fn(&CoreMenuActions<S>, &MouseDownEvent, &mut Window, &mut App) + 'static,
    {
        let actions = CoreMenuActions {
            dispatch: self.dispatch.clone(),
            owner: self.owner.clone(),
        };
        move |event, window, cx| action(&actions, event, window, cx)
    }

    pub fn render(
        &self,
        active_tab: SettingsTab,
        open_select: SettingsSelect,
        width: f32,
        cx: &App,
    ) -> Option<AnyElement> {
        let settings = self.settings;
        let popup = match (active_tab, open_select) {
            (SettingsTab::Sftp, SettingsSelect::SftpPresentation) => {
                let mut popup = select_overlay_popup(self.tokens, width);
                for preference in [
                    SftpPresentationPreference::Ask,
                    SftpPresentationPreference::Tab,
                    SftpPresentationPreference::Sidebar,
                ] {
                    popup = popup.child(select_option_action(
                        select_option(
                            self.tokens,
                            crate::sftp_page::sftp_presentation_label(preference, self.i18n),
                            preference == settings.sftp.presentation,
                        ),
                        false,
                        false,
                        self.action(move |this, _, window, cx| {
                            this.send(SelectMenuRequest::Close, window, cx);
                            this.send(SelectMenuRequest::SftpPresentation(preference), window, cx);
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (_, SettingsSelect::Language) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for language in language_options() {
                    let label = language_label(language);
                    popup = popup.child(select_option_action(
                        select_option(&self.tokens, label, language == settings.general.language),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.general.language = language
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Appearance, SettingsSelect::CustomThemeDuplicate) => {
                let mut popup = select_panel_overlay_popup_with_max_height(
                    &self.tokens,
                    width,
                    self.tokens.metrics.settings_theme_select_popup_max_height,
                );
                let mut themes: Vec<_> = BUILT_IN_THEMES.iter().collect();
                themes.sort_by_key(|theme| theme.id);
                for theme in themes {
                    let theme_id = theme.id.to_string();
                    let selected = self.owner.read(cx).duplicate_id() == Some(theme_id.as_str());
                    popup = popup.child(select_option_action(
                        select_option(&self.tokens, theme_display_name(theme.id), selected),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.owner.update(cx, |settings, cx| {
                                settings.duplicate(&theme_id, cx);
                            });
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Appearance, SettingsSelect::AppearanceDensity) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for &density in density_options() {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            density_label(density, &self.i18n),
                            density == settings.appearance.ui_density,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.appearance.ui_density = density
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Appearance, SettingsSelect::AppearanceAnimation) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for &speed in animation_options() {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            animation_label(speed, &self.i18n),
                            speed == settings.appearance.animation_speed,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            // Apply the selected profile before starting the
                            // exit so choosing Off closes in this same event.
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.appearance.animation_speed = speed
                                })),
                                _window,
                                cx,
                            );
                            this.send(SelectMenuRequest::Close, _window, cx);
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Appearance, SettingsSelect::AppearanceRenderProfile) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for &profile in render_profile_options() {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            render_profile_label(profile, &self.i18n),
                            profile == settings.appearance.render_profile,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.appearance.render_profile = profile
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Appearance, SettingsSelect::AppearanceGpuBackend) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for &backend in gpu_backend_options() {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            gpu_backend_label(backend, &self.i18n),
                            backend == settings.appearance.gpu_backend,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, window, cx| {
                            this.send(SelectMenuRequest::Close, window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.appearance.gpu_backend = backend
                                })),
                                window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Appearance, SettingsSelect::AppearanceDisplayProtocol) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for &protocol in display_protocol_options() {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            display_protocol_label(protocol, &self.i18n),
                            protocol == settings.appearance.display_protocol,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, window, cx| {
                            this.send(SelectMenuRequest::Close, window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.appearance.display_protocol = protocol
                                })),
                                window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Ide, SettingsSelect::IdeFontFamily) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for family in
                    std::iter::once(None).chain(font_family_options().iter().copied().map(Some))
                {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            family.map(font_family_label).unwrap_or_else(|| {
                                self.i18n.t("settings_view.ide.follow_terminal")
                            }),
                            family == settings.ide.font_family,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.ide.font_family = family
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Ide, SettingsSelect::IdeCjkFontFamily) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                let current_family = settings.ide.cjk_font_family.as_deref().map(str::trim);
                let custom = self.owner.read(cx).custom_cjk(true)
                    || current_family.is_some_and(cjk_font_is_custom);
                for family in std::iter::once(None)
                    .chain(terminal_cjk_font_options().iter().copied().map(Some))
                {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            family
                                .map(|family| terminal_cjk_font_label(family, &self.i18n))
                                .unwrap_or_else(|| {
                                    self.i18n.t("settings_view.ide.follow_terminal")
                                }),
                            !custom && family == current_family,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.owner.update(cx, |state, _| {
                                state.set_custom_cjk(true, false);
                            });
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.ide.cjk_font_family = family.map(str::to_string)
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                popup = popup.child(select_option_action(
                    select_option(
                        &self.tokens,
                        self.i18n.t("settings_view.terminal.cjk_font_custom"),
                        custom,
                    ),
                    false,
                    false,
                    self.action(|this, _, window, cx| {
                        this.owner.update(cx, |state, _| {
                            state.set_custom_cjk(true, true);
                        });
                        this.send(
                            SelectMenuRequest::Focus(SettingsInput::IdeCjkFontFamily),
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                ));
                Some(popup)
            }
            (SettingsTab::Terminal, SettingsSelect::TerminalFontFamily) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for &family in font_family_options() {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            font_family_label(family),
                            family == settings.terminal.font_family,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.terminal.font_family = family
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Terminal, SettingsSelect::TerminalCjkFontFamily) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                let current_family = settings.terminal.cjk_font_family.trim();
                let custom =
                    self.owner.read(cx).custom_cjk(false) || cjk_font_is_custom(current_family);
                for &family in terminal_cjk_font_options() {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            terminal_cjk_font_label(family, &self.i18n),
                            !custom && family == current_family,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.owner.update(cx, |state, _| {
                                state.set_custom_cjk(false, false);
                            });
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.terminal.cjk_font_family = family.to_string()
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                popup = popup.child(select_option_action(
                    select_option(
                        &self.tokens,
                        self.i18n.t("settings_view.terminal.cjk_font_custom"),
                        custom,
                    ),
                    false,
                    false,
                    self.action(|this, _, window, cx| {
                        this.owner.update(cx, |state, _| {
                            state.set_custom_cjk(false, true);
                        });
                        this.send(
                            SelectMenuRequest::Focus(SettingsInput::TerminalCjkFontFamily),
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                ));
                Some(popup)
            }
            (SettingsTab::Terminal, SettingsSelect::TerminalEncoding) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for &encoding in terminal_encoding_options() {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            terminal_encoding_label(encoding),
                            encoding == settings.terminal.terminal_encoding,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.terminal.terminal_encoding = encoding
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Terminal, SettingsSelect::TerminalUnicodeWidth) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for &mode in terminal_unicode_width_options() {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            terminal_unicode_width_label(mode, &self.i18n),
                            mode == settings.terminal.unicode.width_mode,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, window, cx| {
                            this.send(SelectMenuRequest::Close, window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.terminal.unicode.width_mode = mode;
                                })),
                                window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Terminal, SettingsSelect::TerminalMousePriority) => {
                if settings.terminal.selection_requires_shift {
                    return None;
                }
                let mut popup = select_overlay_popup(&self.tokens, width);
                for application_first in [false, true] {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            mouse_priority_label(application_first, &self.i18n),
                            application_first == settings.terminal.application_mouse_first,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, window, cx| {
                            this.send(SelectMenuRequest::Close, window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.terminal.application_mouse_first = application_first;
                                })),
                                window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Terminal, SettingsSelect::TerminalRightClickAction) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for action in TERMINAL_RIGHT_CLICK_ACTIONS {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            terminal_right_click_action_label(action, &self.i18n),
                            action == settings.terminal.right_click_action(),
                        ),
                        false,
                        false,
                        self.action(move |this, _event, window, cx| {
                            this.send(SelectMenuRequest::Close, window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.terminal.set_right_click_action(action);
                                })),
                                window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Terminal, SettingsSelect::TerminalBackspaceSequence) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for &sequence in terminal_backspace_sequence_options() {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            terminal_backspace_sequence_label(sequence),
                            sequence == settings.terminal.backspace_sequence,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.terminal.backspace_sequence = sequence
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Terminal, SettingsSelect::TerminalDeleteSequence) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for &sequence in terminal_delete_sequence_options() {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            terminal_delete_sequence_label(sequence),
                            sequence == settings.terminal.delete_sequence,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.terminal.delete_sequence = sequence
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Terminal, SettingsSelect::TerminalCursorStyle) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for &style in cursor_style_options() {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            cursor_style_label(style, &self.i18n),
                            style == settings.terminal.cursor_style,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.terminal.cursor_style = style
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Terminal, SettingsSelect::TerminalBellStyle) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for &style in terminal_bell_style_options() {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            terminal_bell_style_label(style, &self.i18n),
                            style == settings.terminal.bell_style,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.terminal.bell_style = style
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Sftp, SettingsSelect::SftpProtocol) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for protocol in [
                    oxideterm_settings::FileTransferProtocolPreference::Auto,
                    oxideterm_settings::FileTransferProtocolPreference::Sftp,
                    oxideterm_settings::FileTransferProtocolPreference::Scp,
                ] {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            file_transfer_protocol_label(protocol, &self.i18n),
                            protocol == settings.sftp.transfer_protocol,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.sftp.transfer_protocol = protocol
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Sftp, SettingsSelect::SftpConcurrent) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for &count in sftp_concurrent_options() {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            sftp_transfer_count_label(&self.i18n, count),
                            count == settings.sftp.max_concurrent_transfers,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.sftp.max_concurrent_transfers = count
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Sftp, SettingsSelect::SftpDirectoryParallelism) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for &count in sftp_directory_parallelism_options() {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            sftp_transfer_count_label(&self.i18n, count),
                            count == settings.sftp.directory_parallelism,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.sftp.directory_parallelism = count
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Sftp, SettingsSelect::SftpDefaultEditor) => {
                use oxideterm_settings::SftpDefaultEditor;
                let mut popup = select_overlay_popup(&self.tokens, width);
                let mut options: Vec<(String, SftpDefaultEditor)> = vec![
                    (
                        self.i18n.t("settings_view.sftp.editor_builtin"),
                        SftpDefaultEditor::BuiltIn,
                    ),
                    (
                        self.i18n.t("settings_view.sftp.editor_system_default"),
                        SftpDefaultEditor::SystemDefault,
                    ),
                ];
                for editor in &settings.sftp.external_editors {
                    options.push((
                        editor.name.clone(),
                        SftpDefaultEditor::Custom {
                            id: editor.id.clone(),
                        },
                    ));
                }
                for (label, choice) in options {
                    let selected = choice == settings.sftp.default_editor;
                    popup = popup.child(select_option_action(
                        select_option(&self.tokens, label, selected),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            let next = choice.clone();
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.sftp.default_editor = next;
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Sftp, SettingsSelect::SftpExternalEditConflict) => {
                use oxideterm_settings::SftpExternalEditConflictAction;
                let mut popup = select_overlay_popup(&self.tokens, width);
                for action in [
                    SftpExternalEditConflictAction::Ask,
                    SftpExternalEditConflictAction::Overwrite,
                    SftpExternalEditConflictAction::KeepLocal,
                ] {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            crate::sftp_page::sftp_external_edit_conflict_label(action, &self.i18n),
                            action == settings.sftp.external_edit_conflict_action,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.sftp.external_edit_conflict_action = action;
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Sftp, SettingsSelect::SftpConflict) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for action in [
                    oxideterm_settings::ConflictAction::Ask,
                    oxideterm_settings::ConflictAction::Overwrite,
                    oxideterm_settings::ConflictAction::Skip,
                    oxideterm_settings::ConflictAction::Rename,
                ] {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            conflict_label(action, &self.i18n),
                            action == settings.sftp.conflict_action,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.sftp.conflict_action = action
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Terminal, SettingsSelect::SshLatencyInterval) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for seconds in [5, 10, 15, 30, 60] {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            seconds.to_string(),
                            seconds == settings.terminal.command_bar.ssh_latency_interval_secs,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.terminal.command_bar.ssh_latency_interval_secs =
                                        seconds
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Terminal, SettingsSelect::TerminalSessionLogFileMode) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for &mode in terminal_session_log_file_mode_options() {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            terminal_session_log_file_mode_label(mode, &self.i18n),
                            mode == settings.terminal.session_log.file_mode,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.terminal.session_log.file_mode = mode
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Terminal, SettingsSelect::TerminalSessionLogSizeLimitPolicy) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for &policy in terminal_session_log_size_limit_policy_options() {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            terminal_session_log_size_limit_policy_label(policy, &self.i18n),
                            policy == settings.terminal.session_log.size_limit_policy,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.terminal.session_log.size_limit_policy = policy
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Terminal, SettingsSelect::TerminalDropFallback) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                let trzsz_enabled = settings.terminal.in_band_transfer.enabled;
                for fallback in [
                    oxideterm_settings::TerminalDropFallback::Off,
                    oxideterm_settings::TerminalDropFallback::Zmodem,
                    oxideterm_settings::TerminalDropFallback::Trzsz,
                ] {
                    let disabled = fallback == oxideterm_settings::TerminalDropFallback::Trzsz
                        && !trzsz_enabled;
                    let option = select_option(
                        &self.tokens,
                        terminal_drop_fallback_label(fallback, &self.i18n),
                        fallback == settings.terminal.terminal_drop_fallback,
                    )
                    .when(disabled, |option| option.opacity(0.5));
                    popup = popup.child(select_option_action(
                        option,
                        disabled,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.terminal.terminal_drop_fallback = fallback
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Terminal, SettingsSelect::XmodemBlockSize) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for size in [
                    oxideterm_settings::XmodemBlockSize::Bytes128,
                    oxideterm_settings::XmodemBlockSize::Bytes1024,
                ] {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            xmodem_block_size_label(size, &self.i18n),
                            size == settings.terminal.xmodem_block_size,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.terminal.xmodem_block_size = size
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Terminal, SettingsSelect::KermitMode) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for mode in [
                    oxideterm_settings::KermitTransferMode::Binary,
                    oxideterm_settings::KermitTransferMode::TextUtf8,
                    oxideterm_settings::KermitTransferMode::TextLatin1,
                ] {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            kermit_mode_label(mode, &self.i18n),
                            mode == settings.terminal.kermit.mode,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.terminal.kermit.mode = mode;
                                    if mode != oxideterm_settings::KermitTransferMode::Binary {
                                        settings.terminal.kermit.request_resume = false;
                                    }
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Terminal, SettingsSelect::KermitConflict) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for conflict in [
                    oxideterm_settings::KermitConflictAction::Rename,
                    oxideterm_settings::KermitConflictAction::Skip,
                    oxideterm_settings::KermitConflictAction::Replace,
                ] {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            kermit_conflict_label(conflict, &self.i18n),
                            conflict == settings.terminal.kermit.conflict,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.terminal.kermit.conflict = conflict;
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Terminal, SettingsSelect::RemoteShellIntegrationMode) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for mode in [
                    oxideterm_settings::RemoteShellIntegrationMode::Ask,
                    oxideterm_settings::RemoteShellIntegrationMode::Enabled,
                    oxideterm_settings::RemoteShellIntegrationMode::Disabled,
                ] {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            remote_shell_integration_mode_label(mode, &self.i18n),
                            mode == settings.terminal.remote_shell_integration_mode,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.terminal.remote_shell_integration_mode = mode
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Terminal, SettingsSelect::TerminalSemanticScheme) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for &scheme in terminal_semantic_scheme_options() {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            terminal_semantic_scheme_label(scheme, &self.i18n),
                            settings.terminal.semantic_custom_scheme.is_none()
                                && scheme == settings.terminal.semantic_scheme,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.terminal.semantic_scheme = scheme;
                                    settings.terminal.semantic_custom_scheme = None;
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            (SettingsTab::Ide | SettingsTab::Ai, SettingsSelect::IdeAgentMode) => {
                let mut popup = select_overlay_popup(&self.tokens, width);
                for mode in [
                    oxideterm_settings::IdeAgentMode::Disabled,
                    oxideterm_settings::IdeAgentMode::Enabled,
                    oxideterm_settings::IdeAgentMode::Ask,
                ] {
                    popup = popup.child(select_option_action(
                        select_option(
                            &self.tokens,
                            ide_agent_label(mode, &self.i18n),
                            mode == settings.ide.agent_mode,
                        ),
                        false,
                        false,
                        self.action(move |this, _event, _window, cx| {
                            this.send(SelectMenuRequest::Close, _window, cx);
                            this.send(
                                SelectMenuRequest::Edit(Box::new(move |settings| {
                                    settings.ide.agent_mode = mode
                                })),
                                _window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ));
                }
                Some(popup)
            }
            _ => self.network_or_update_menu(active_tab, open_select, width),
        }?;
        Some(overlay_content_boundary(popup).into_any_element())
    }
}
pub fn language_label(language: Language) -> String {
    match language {
        Language::De => "Deutsch",
        Language::En => "English",
        Language::EsEs => "Español (España)",
        Language::FrFr => "Français (France)",
        Language::It => "Italiano",
        Language::Ko => "한국어",
        Language::PtBr => "Português (Brasil)",
        Language::Vi => "Tiếng Việt",
        Language::Ja => "日本語",
        Language::ZhCn => "简体中文",
        Language::ZhTw => "繁體中文",
    }
    .to_string()
}
pub fn connection_duration_label(select: SettingsSelect, seconds: i64, i18n: &I18n) -> String {
    let key = match (select, seconds) {
        (SettingsSelect::ClosedSessionRetention, NO_TIMEOUT_SECS) => {
            "settings_view.connections.retention.never"
        }
        (SettingsSelect::ClosedSessionRetention, 0) => {
            "settings_view.connections.retention.immediate"
        }
        (
            SettingsSelect::ConnectionIdleTimeout,
            ConnectionPoolSettings::DISCONNECT_IMMEDIATELY_SECS,
        ) => "settings_view.connections.idle_timeout.immediate",
        (SettingsSelect::ConnectionIdleTimeout, 0) => {
            "settings_view.connections.idle_timeout.never"
        }
        (_, 300) => "settings_view.connections.idle_timeout.5min",
        (_, 900) => "settings_view.connections.idle_timeout.15min",
        (_, 1800) => "settings_view.connections.idle_timeout.30min",
        (_, 3600) => "settings_view.connections.idle_timeout.1hr",
        _ => return seconds.to_string(),
    };
    i18n.t(key)
}

pub fn host_tools_sampling_interval_label(seconds: u64, i18n: &I18n) -> String {
    if seconds == 0 {
        return i18n.t("settings_view.connections.host_tools.manual");
    }
    i18n.t("settings_view.connections.host_tools.seconds")
        .replace("{{seconds}}", &seconds.to_string())
}

pub fn network_proxy_protocol_label(
    protocol: SettingsUpstreamProxyProtocol,
    i18n: &I18n,
) -> String {
    match protocol {
        SettingsUpstreamProxyProtocol::Socks5 => i18n.t("settings_view.network.protocol_socks5"),
        SettingsUpstreamProxyProtocol::HttpConnect => {
            i18n.t("settings_view.network.protocol_http_connect")
        }
    }
}

pub fn network_application_proxy_mode_label(
    mode: SettingsApplicationProxyMode,
    i18n: &oxideterm_i18n::I18n,
) -> String {
    match mode {
        SettingsApplicationProxyMode::System => {
            i18n.t("settings_view.network.application_mode_system")
        }
        SettingsApplicationProxyMode::Direct => {
            i18n.t("settings_view.network.application_mode_direct")
        }
        SettingsApplicationProxyMode::Shared => {
            i18n.t("settings_view.network.application_mode_shared")
        }
    }
}

#[cfg(not(target_family = "wasm"))]
pub fn application_semantic_scheme_label(settings: &PersistedSettings, i18n: &I18n) -> String {
    settings
        .terminal
        .active_custom_semantic_scheme()
        .map(|scheme| scheme.name.clone())
        .unwrap_or_else(|| terminal_semantic_scheme_label(settings.terminal.semantic_scheme, i18n))
}
