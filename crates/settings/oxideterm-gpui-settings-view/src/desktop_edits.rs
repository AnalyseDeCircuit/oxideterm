// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::components::SettingsEdit;
use crate::{
    SettingsInput,
    appearance_page::{AppearanceAction, AppearancePageData},
    entity::SettingsWorkspaceEntity,
    local_terminal::{effective_local_shells, expand_local_terminal_cwd},
};
use gpui::{Context, ImageSource};
use oxideterm_gpui_platform::vibrancy::{NativeVibrancyMode, VibrancySupport};
use oxideterm_i18n::I18n;
use oxideterm_render_policy::EffectiveRenderPolicy;
use oxideterm_settings::{AppIconVariant, AppearanceScheme, PersistedSettings};
use oxideterm_terminal::ShellInfo;

pub enum AppearanceEffect {
    Mode(Option<AppearanceScheme>),
    Edit(SettingsEdit),
    RefreshChrome(SettingsEdit),
    EditorOpened,
    Handled,
}
pub struct IconSource {
    pub variants: &'static [AppIconVariant],
    pub size: f32,
    pub image: fn(AppIconVariant) -> ImageSource,
}
impl SettingsWorkspaceEntity {
    pub fn appearance_data(
        &self,
        system_dark: bool,
        onboarding: bool,
        render_policy: EffectiveRenderPolicy,
        mode: NativeVibrancyMode,
        vibrancy_support: VibrancySupport,
        icons: IconSource,
    ) -> AppearancePageData {
        AppearancePageData {
            system_dark,
            edit_scheme: self.editing_scheme(),
            theme_gallery_target: self.theme_gallery_target,
            theme_gallery_filter: self.theme_gallery_filter,
            ui_font_custom: self.ui_font_custom,
            onboarding,
            render_policy,
            vibrancy_mode: if render_policy.allow_vibrancy {
                mode
            } else {
                NativeVibrancyMode::Off
            },
            vibrancy_support,
            icon_variants: icons.variants,
            icon_size: icons.size,
            icon_source: icons.image,
        }
    }
    pub fn appearance_change(
        &mut self,
        action: AppearanceAction,
        settings: &PersistedSettings,
        system_dark: bool,
        i18n: &I18n,
        runtime: &tokio::runtime::Handle,
        cx: &mut Context<Self>,
    ) -> AppearanceEffect {
        use AppearanceAction::*;
        let editing = matches!(action, Edit(_));
        match action {
            Mode(scheme) => {
                self.finish_background_blur_drag(cx);
                AppearanceEffect::Mode(scheme)
            }
            Scheme(dark) => {
                self.appearance_edit_dark = Some(dark);
                cx.notify();
                AppearanceEffect::Handled
            }
            Assign(selected) => AppearanceEffect::Edit(Box::new(move |settings| {
                oxideterm_settings_model::assign_current_appearance(
                    settings,
                    AppearanceScheme::from_dark(selected),
                    system_dark,
                )
            })),
            SelectTheme(target, id) => {
                let scheme = self.editing_scheme();
                AppearanceEffect::Edit(Box::new(move |settings| {
                    target.apply_for_scheme(settings, scheme, id)
                }))
            }
            EditCustomTheme(target, id) => {
                let editor = crate::theme_editor::prepare_theme_editor_with_base(
                    settings,
                    target,
                    &id,
                    Some(id.clone()),
                    self.editing_scheme(),
                    i18n.t("settings_view.custom_theme.new_theme_name"),
                );
                self.open_theme_editor(editor, cx);
                AppearanceEffect::EditorOpened
            }
            ThemeGalleryTarget(target) => {
                self.theme_gallery_target = target;
                cx.notify();
                AppearanceEffect::Handled
            }
            ThemeGalleryFilter(filter) => {
                self.theme_gallery_filter = filter;
                cx.notify();
                AppearanceEffect::Handled
            }
            SyncTerminalToApp => {
                let scheme = self.editing_scheme();
                let dark = scheme.unwrap_or(system_dark);
                let app_id = oxideterm_settings_model::ThemeTarget::Application
                    .scheme_id(settings, dark)
                    .to_string();
                AppearanceEffect::Edit(Box::new(move |settings| {
                    oxideterm_settings_model::ThemeTarget::Terminal
                        .apply_for_scheme(settings, scheme, app_id)
                }))
            }
            Import(target) => {
                self.pick_theme_import(target, i18n, runtime.clone(), cx);
                AppearanceEffect::Handled
            }
            Export(target) => {
                self.pick_theme_export(target, settings, system_dark, runtime.clone(), cx);
                AppearanceEffect::Handled
            }
            Edit(target) | New(target) => {
                let id = editing.then(|| {
                    target
                        .scheme_id(settings, self.editing_scheme().unwrap_or(system_dark))
                        .to_string()
                });
                let editor = crate::theme_editor::prepare_theme_editor(
                    settings,
                    target,
                    id,
                    self.editing_scheme(),
                    system_dark,
                    i18n.t("settings_view.custom_theme.new_theme_name"),
                );
                self.open_theme_editor(editor, cx);
                AppearanceEffect::EditorOpened
            }
            UiStyle(style) => {
                AppearanceEffect::Edit(Box::new(move |s| s.appearance.ui_style = style))
            }
            Corner(style) => {
                AppearanceEffect::Edit(Box::new(move |s| s.appearance.corner_style = style))
            }
            Icon(variant) => {
                AppearanceEffect::Edit(Box::new(move |s| s.appearance.app_icon = variant))
            }
            SystemTitlebar(checked) => AppearanceEffect::RefreshChrome(Box::new(move |s| {
                s.appearance.use_system_titlebar = !checked
            })),
            Titlebar(checked) => AppearanceEffect::RefreshChrome(Box::new(move |s| {
                s.appearance.show_window_titlebar = !checked
            })),
            ZenModeKeepTabbar(enabled) => AppearanceEffect::Edit(Box::new(move |s| {
                s.appearance.zen_mode_keep_tabbar = enabled
            })),
            DimInactivePanes(enabled) => {
                AppearanceEffect::Edit(Box::new(move |s| s.appearance.dim_inactive_panes = enabled))
            }
        }
    }
}

pub enum DraftTarget {
    Settings(PersistedSettings),
    Background(oxideterm_settings::BackgroundStyle),
    Invalid,
    Shell {
        id: String,
        path: Option<String>,
        clear_focus: bool,
    },
    PublicMcpPort,
    Manager(ManagerField, String),
    Plugin(usize),
    External,
    Retain,
}
pub enum ManagerField {
    InstallUrl,
    Checksum,
    Registry,
    Search,
}
pub fn draft_target(
    state: &SettingsWorkspaceEntity,
    externally_owned: impl FnOnce() -> bool,
    input: SettingsInput,
    draft: &str,
    settings: &PersistedSettings,
    shells: &[ShellInfo],
) -> DraftTarget {
    use crate::input::SettingsDraftEdit;
    use SettingsInput::*;
    if !matches!(input, LocalShellPath(_)) {
        match state.prepare_draft_edit(settings, input, draft) {
            SettingsDraftEdit::Settings(next) => return DraftTarget::Settings(next),
            SettingsDraftEdit::Background(style) => return DraftTarget::Background(style),
            SettingsDraftEdit::Invalid => return DraftTarget::Invalid,
            SettingsDraftEdit::Unhandled if externally_owned() => return DraftTarget::External,
            SettingsDraftEdit::Unhandled => {}
        }
    }
    let field = match input {
        LocalShellPath(index) => {
            let list = effective_local_shells(
                shells,
                settings.local_terminal.git_bash_path.as_deref(),
                &settings.local_terminal.shell_paths,
            );
            let Some(shell) = list.get(index) else {
                return DraftTarget::External;
            };
            let path = draft.trim();
            if !path.is_empty() && !expand_local_terminal_cwd(path).is_absolute() {
                return DraftTarget::External;
            }
            return DraftTarget::Shell {
                id: shell.id.clone(),
                path: (!path.is_empty()).then(|| path.to_owned()),
                clear_focus: path.is_empty() && !shells.iter().any(|known| known.id == shell.id),
            };
        }
        _ if crate::input::has_dedicated_draft_owner(input) => return DraftTarget::Retain,
        PublicMcpPort => return DraftTarget::PublicMcpPort,
        NativePluginInstallUrl => ManagerField::InstallUrl,
        NativePluginInstallChecksum => ManagerField::Checksum,
        NativePluginRegistryUrl => ManagerField::Registry,
        NativePluginMarketplaceSearch => ManagerField::Search,
        PluginSetting(index) => return DraftTarget::Plugin(index),
        _ => return DraftTarget::External,
    };
    DraftTarget::Manager(field, draft.trim().to_owned())
}

use oxideterm_settings_model::{SettingsDynamicSectionCounts, SettingsSectionId, SettingsTab};

#[derive(Clone, Copy)]
pub enum Destination {
    Appearance(Option<bool>),
    Import,
    Knowledge,
    PublicMcp,
}

impl SettingsWorkspaceEntity {
    pub fn navigate_to_destination(&mut self, destination: Destination, cx: &mut Context<Self>) {
        match destination {
            Destination::Appearance(scheme) => {
                self.appearance_edit_dark = scheme.or(self.appearance_edit_dark);
                self.set_active_tab(SettingsTab::Appearance, cx);
                cx.notify();
            }
            Destination::Import => {
                self.set_connections_page(
                    oxideterm_settings_model::ConnectionsSettingsPage::Import,
                    cx,
                );
                self.set_active_tab(SettingsTab::Connections, cx);
            }
            Destination::Knowledge => {
                self.set_active_tab(SettingsTab::Ai, cx);
                self.set_ai_page(oxideterm_settings_model::AiSettingsPage::Providers, cx);
            }
            Destination::PublicMcp => {
                self.set_active_tab(SettingsTab::Ai, cx);
                self.set_ai_page(oxideterm_settings_model::AiSettingsPage::Mcp, cx);
            }
        }
        self.set_slider_drag(None);
    }

    pub fn scroll_to_destination(
        &self,
        destination: Destination,
        counts: impl FnOnce() -> SettingsDynamicSectionCounts,
    ) {
        match destination {
            Destination::Appearance(_) => self.section_list.state().scroll_to(gpui::ListOffset {
                item_ix: 0,
                offset_in_item: gpui::px(0.),
            }),
            Destination::Knowledge => self.section_list.scroll_to_section(
                SettingsTab::Ai,
                SettingsSectionId::KnowledgeEmbeddingConfig,
                counts(),
            ),
            Destination::Import => self.section_list.scroll_to_section(
                SettingsTab::Connections,
                SettingsSectionId::ConnectionsImporters,
                counts(),
            ),
            Destination::PublicMcp => self.section_list.scroll_to_section(
                SettingsTab::Ai,
                SettingsSectionId::NetworkPublicMcp,
                counts(),
            ),
        }
    }

    pub fn commit_highlight_draft(
        &mut self,
        input: SettingsInput,
        store: &mut oxideterm_settings::SettingsStore,
        cx: &mut Context<Self>,
    ) -> Option<serde_json::Value> {
        use oxideterm_settings_model::{
            SettingsInputDraftApply, apply_persisted_settings_input_draft,
        };
        let draft = self.settings_entity_input_value(input)?;
        let mut next = store.settings().clone();
        if !matches!(
            apply_persisted_settings_input_draft(&mut next, input, draft),
            SettingsInputDraftApply::Applied
        ) || &next == store.settings()
        {
            return None;
        }
        match store.replace_and_save(next) {
            Ok(saved) => {
                self.acknowledge_external_store_state();
                self.queue_highlight_preferences_refresh(cx);
                serde_json::to_value(saved.settings).ok()
            }
            Err(error) => {
                tracing::warn!(error=%format!("{error:#}"),"failed to save terminal highlight settings");
                None
            }
        }
    }
}

pub fn data_directory_info(path: &std::path::Path) -> oxideterm_settings::DataDirectoryInfo {
    oxideterm_settings::data_directory_info().unwrap_or_else(|_| {
        let path = path.parent().unwrap_or_else(|| path).to_path_buf();
        oxideterm_settings::DataDirectoryInfo {
            default_path: path.clone(),
            path,
            is_custom: false,
            is_portable: false,
            can_change: false,
        }
    })
}
