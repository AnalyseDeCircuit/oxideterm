//! Non-sensitive display preferences shared across reloads of a browser workspace.
use oxideterm_settings::*;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BundledWallpaper {
    Ambient,
    Nocturne,
    Verdant,
}

impl BundledWallpaper {
    pub const ALL: [Self; 3] = [Self::Ambient, Self::Nocturne, Self::Verdant];
    pub fn filename(self) -> &'static str {
        match self {
            Self::Ambient => "oxide-ambient-v1.png",
            Self::Nocturne => "oxide-nocturne-v1.webp",
            Self::Verdant => "oxide-verdant-v1.webp",
        }
    }
    pub fn selected(settings: &TerminalSettings) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|w| Some(w.filename()) == settings.background_image.as_deref())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WallpaperId {
    Bundled(BundledWallpaper),
    Imported(uuid::Uuid),
}

impl WallpaperId {
    pub fn selected(t: &TerminalSettings) -> Option<Self> {
        BundledWallpaper::selected(t)
            .map(Self::Bundled)
            .or_else(|| {
                uuid::Uuid::parse_str(
                    t.background_image
                        .as_deref()?
                        .strip_prefix("browser-wallpaper:")?,
                )
                .ok()
                .map(Self::Imported)
            })
    }
    pub fn key(self) -> String {
        match self {
            Self::Bundled(b) => b.filename().into(),
            Self::Imported(id) => format!("browser-wallpaper:{id}"),
        }
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct WallpaperSettings {
    pub image: WallpaperId,
    enabled: bool,
    pub opacity: f64,
    pub scope: BackgroundScope,
    enabled_tabs: Vec<String>,
}

impl WallpaperSettings {
    fn capture(settings: &TerminalSettings) -> Option<Self> {
        Some(Self {
            image: WallpaperId::selected(settings)?,
            enabled: settings.background_enabled,
            opacity: settings.background_opacity,
            scope: settings.background_scope,
            enabled_tabs: crate::background_tab_options()
                .iter()
                .filter(|(key, _, _)| settings.background_enabled_tabs.iter().any(|t| t == key))
                .map(|(key, _, _)| (*key).to_owned())
                .collect(),
        })
    }
    pub fn active(settings: &TerminalSettings) -> Option<Self> {
        settings
            .background_enabled
            .then(|| Self::capture(settings))
            .flatten()
    }
    pub fn includes(&self, key: &str) -> bool {
        self.scope == BackgroundScope::Window
            || self.scope.includes_content(&self.enabled_tabs, key)
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub struct BrowserPreferences {
    language: Language,
    onboarding_completed: bool,
    disclaimer_accepted: bool,
    ai_enabled: bool,
    ai_confirmed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ai_show_conversation_outline: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ai_font_size: Option<i64>,
    appearance: Appearance,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    wallpaper: Option<WallpaperSettings>,
    terminal: Terminal,
    sidebar_ui: Rails,
    #[serde(default)]
    sftp: FileBrowser,
    custom_themes: Map<String, Value>,
    #[serde(default, skip_serializing_if = "Map::is_empty")]
    keybindings: Map<String, Value>,
    #[serde(default)]
    shortcut_priority: ShortcutPriority,
    #[serde(default)]
    terminal_actions: std::collections::BTreeSet<String>,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Appearance {
    theme: String,
    manual_scheme: Option<AppearanceScheme>,
    follow_system_appearance: bool,
    system_themes: SystemThemeSettings,
    #[serde(default)]
    ui_style: UiStyle,
    ui_density: UiDensity,
    ui_font_family: String,
    ui_font_size: i64,
    border_radius: i64,
    corner_style: CornerStyle,
    animation_speed: AnimationSpeed,
    app_icon: AppIconVariant,
    zen_mode_keep_tabbar: bool,
    #[serde(default)]
    dim_inactive_panes: bool,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Terminal {
    theme: String,
    system_themes: SystemThemeSettings,
    font_family: FontFamily,
    custom_font_family: String,
    cjk_font_family: String,
    font_ligatures: bool,
    font_weight: i64,
    font_size: i64,
    line_height: f64,
    character_spacing: f64,
    cursor_style: CursorStyle,
    cursor_blink: bool,
    confirm_before_closing_ssh: bool,
    #[serde(default)]
    unicode_width_mode: TerminalUnicodeWidthMode,
    #[serde(default)]
    semantic_coloring: Option<bool>,
    #[serde(default)]
    selection_highlighting: Option<bool>,
    #[serde(default)]
    optical_bloom: Option<bool>,
    #[serde(default)]
    crt_effect: Option<bool>,
    #[serde(default)]
    right_click_paste: Option<bool>,
    #[serde(default)]
    right_click_paste_respects_mouse_tracking: Option<bool>,
    #[serde(default)]
    semantic_scheme: Option<TerminalSemanticScheme>,
    #[serde(default)]
    rule_enabled: std::collections::BTreeMap<String, bool>,
    #[serde(default)]
    command_bar: CommandBar,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct CommandBar {
    enabled: bool,
    show_command_sender: bool,
    current_directory_awareness: bool,
    show_current_directory: bool,
    quick_commands_enabled: bool,
    quick_bar_enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    quick_bar_category: Option<String>,
    quick_commands_confirm_before_run: bool,
    quick_commands_show_toast: bool,
}

impl From<&TerminalCommandBarSettings> for CommandBar {
    fn from(s: &TerminalCommandBarSettings) -> Self {
        Self {
            enabled: s.enabled,
            show_command_sender: s.show_command_sender,
            current_directory_awareness: s.current_directory_awareness,
            show_current_directory: s.show_current_directory,
            quick_commands_enabled: s.quick_commands_enabled,
            quick_bar_enabled: s.quick_bar_enabled,
            quick_bar_category: s.quick_bar_category.clone(),
            quick_commands_confirm_before_run: s.quick_commands_confirm_before_run,
            quick_commands_show_toast: s.quick_commands_show_toast,
        }
    }
}

impl Default for CommandBar {
    fn default() -> Self {
        Self::from(&TerminalCommandBarSettings::default())
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Rails {
    #[serde(default)]
    hidden_toolbar_items: HiddenToolbarItems,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    group_host_tools: Option<bool>,
    #[serde(default)]
    pinned_host_tools: Vec<String>,
    #[serde(default)]
    host_tools_layout: oxideterm_settings::HostToolsLayoutState,
    #[serde(default)]
    navigation_hidden: bool,
    #[serde(default)]
    tools_hidden: bool,
    #[serde(default)]
    navigation_floating: bool,
    #[serde(default)]
    tools_floating: bool,
    #[serde(default)]
    context_panel: String,
    #[serde(default)]
    host_tool: String,
    #[serde(default)]
    active_section: String,
    width: i64,
    ai_sidebar_width: i64,
    collapsed: bool,
    ai_sidebar_collapsed: bool,
    zen_mode: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    show_connection_type_badges: Option<bool>,
    #[serde(default)]
    session_sort_order: SessionSortOrder,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct FileBrowser {
    #[serde(default)]
    conflict_action: ConflictAction,
    presentation: SftpPresentationPreference,
    view_mode: SftpSidebarViewMode,
    #[serde(default)]
    sort_field: SftpSortFieldPreference,
    #[serde(default)]
    sort_direction: SftpSortDirectionPreference,
    #[serde(default)]
    sort_case_sensitive: bool,
    session_fraction: f32,
    #[serde(default = "default_preview_max_size_mb")]
    preview_max_size_mb: i64,
    #[serde(default = "default_preview_max_size_mb")]
    local_preview_max_size_mb: i64,
}

fn default_preview_max_size_mb() -> i64 {
    DEFAULT_SFTP_PREVIEW_MAX_SIZE_MB
}

impl Default for FileBrowser {
    fn default() -> Self {
        Self::from(&SftpSettings::default())
    }
}
impl From<&SftpSettings> for FileBrowser {
    fn from(s: &SftpSettings) -> Self {
        Self {
            presentation: s.presentation,
            conflict_action: s.conflict_action,
            view_mode: s.sidebar_view_mode,
            sort_field: s.sort_field,
            sort_direction: s.sort_direction,
            sort_case_sensitive: s.sort_case_sensitive,
            session_fraction: s.sidebar_session_fraction,
            preview_max_size_mb: s.preview_max_size_mb,
            local_preview_max_size_mb: s.local_preview_max_size_mb,
        }
    }
}

impl BrowserPreferences {
    pub fn capture(settings: &PersistedSettings, keybindings: Map<String, Value>) -> Self {
        Self {
            language: settings.general.language,
            onboarding_completed: settings.onboarding_completed,
            disclaimer_accepted: settings.onboarding_disclaimer_accepted,
            ai_enabled: settings.ai.enabled,
            ai_confirmed: settings.ai.enabled_confirmed,
            ai_show_conversation_outline: Some(settings.ai.show_conversation_outline),
            ai_font_size: settings.ai.font_size,
            appearance: Appearance {
                theme: settings.appearance.theme.clone(),
                manual_scheme: settings.appearance.manual_scheme,
                follow_system_appearance: settings.appearance.follow_system_appearance,
                system_themes: settings.appearance.system_themes.clone(),
                ui_style: settings.appearance.ui_style,
                ui_density: settings.appearance.ui_density,
                ui_font_family: settings.appearance.ui_font_family.clone(),
                ui_font_size: settings.appearance.ui_font_size,
                border_radius: settings.appearance.border_radius,
                corner_style: settings.appearance.corner_style,
                animation_speed: settings.appearance.animation_speed,
                app_icon: settings.appearance.app_icon,
                zen_mode_keep_tabbar: settings.appearance.zen_mode_keep_tabbar,
                dim_inactive_panes: settings.appearance.dim_inactive_panes,
            },
            wallpaper: WallpaperSettings::capture(&settings.terminal),
            terminal: Terminal {
                theme: settings.terminal.theme.clone(),
                system_themes: settings.terminal.system_themes.clone(),
                font_family: settings.terminal.font_family,
                custom_font_family: settings.terminal.custom_font_family.clone(),
                cjk_font_family: settings.terminal.cjk_font_family.clone(),
                font_ligatures: settings.terminal.font_ligatures,
                font_weight: settings.terminal.font_weight,
                font_size: settings.terminal.font_size,
                line_height: settings.terminal.line_height,
                character_spacing: settings.terminal.character_spacing,
                cursor_style: settings.terminal.cursor_style,
                cursor_blink: settings.terminal.cursor_blink,
                confirm_before_closing_ssh: settings.terminal.confirm_before_closing_ssh,
                unicode_width_mode: settings.terminal.unicode.width_mode,
                semantic_coloring: Some(settings.terminal.semantic_coloring),
                selection_highlighting: Some(settings.terminal.selection_highlighting),
                optical_bloom: Some(settings.terminal.optical_bloom),
                crt_effect: Some(settings.terminal.crt_effect),
                right_click_paste: Some(settings.terminal.right_click_paste),
                right_click_paste_respects_mouse_tracking: Some(
                    settings.terminal.right_click_paste_respects_mouse_tracking,
                ),
                semantic_scheme: Some(settings.terminal.semantic_scheme),
                rule_enabled: settings
                    .terminal
                    .effective_highlight_rules()
                    .iter()
                    .map(|r| (r.id.clone(), r.enabled))
                    .collect(),
                command_bar: CommandBar::from(&settings.terminal.command_bar),
            },
            sidebar_ui: Rails {
                hidden_toolbar_items: settings.sidebar_ui.hidden_toolbar_items.clone(),
                group_host_tools: Some(settings.sidebar_ui.group_host_tools),
                pinned_host_tools: settings.sidebar_ui.pinned_host_tools.clone(),
                host_tools_layout: settings.sidebar_ui.host_tools_layout.clone(),
                navigation_hidden: settings.sidebar_ui.navigation_hidden,
                tools_hidden: settings.sidebar_ui.tools_hidden,
                navigation_floating: settings.sidebar_ui.navigation_floating,
                tools_floating: settings.sidebar_ui.tools_floating,
                context_panel: settings.sidebar_ui.context_panel.clone(),
                host_tool: settings.sidebar_ui.host_tool.clone(),
                active_section: settings.sidebar_ui.active_section.clone(),
                width: settings.sidebar_ui.width,
                ai_sidebar_width: settings.sidebar_ui.ai_sidebar_width,
                collapsed: settings.sidebar_ui.collapsed,
                ai_sidebar_collapsed: settings.sidebar_ui.ai_sidebar_collapsed,
                zen_mode: settings.sidebar_ui.zen_mode,
                session_sort_order: settings.sidebar_ui.session_sort_order,
                show_connection_type_badges: Some(settings.sidebar_ui.show_connection_type_badges),
            },
            custom_themes: display_palettes(&settings.custom_themes),
            sftp: FileBrowser::from(&settings.sftp),
            keybindings,
            shortcut_priority: settings.keybindings.priority,
            terminal_actions: settings.keybindings.terminal_actions.clone(),
        }
    }

    pub fn apply(self, settings: &mut PersistedSettings) {
        settings.general.language = self.language;
        settings.onboarding_completed = self.onboarding_completed && self.disclaimer_accepted;
        settings.onboarding_disclaimer_accepted = self.disclaimer_accepted;
        settings.ai.enabled = self.ai_enabled;
        settings.ai.enabled_confirmed = self.ai_confirmed;
        if let Some(show_outline) = self.ai_show_conversation_outline {
            settings.ai.show_conversation_outline = show_outline;
        }
        settings.ai.font_size = self.ai_font_size.map(|size| {
            size.clamp(
                oxideterm_settings::MIN_AI_FONT_SIZE,
                oxideterm_settings::MAX_AI_FONT_SIZE,
            )
        });
        settings.appearance.theme = self.appearance.theme;
        settings.appearance.manual_scheme = self.appearance.manual_scheme;
        settings.appearance.follow_system_appearance = self.appearance.follow_system_appearance;
        settings.appearance.system_themes = self.appearance.system_themes;
        settings.appearance.ui_style = self.appearance.ui_style;
        settings.appearance.ui_density = self.appearance.ui_density;
        settings.appearance.ui_font_family = self.appearance.ui_font_family;
        settings.appearance.ui_font_size = self.appearance.ui_font_size;
        settings.appearance.border_radius = self.appearance.border_radius;
        settings.appearance.corner_style = self.appearance.corner_style;
        settings.appearance.animation_speed = self.appearance.animation_speed;
        settings.appearance.app_icon = self.appearance.app_icon;
        settings.appearance.zen_mode_keep_tabbar = self.appearance.zen_mode_keep_tabbar;
        settings.appearance.dim_inactive_panes = self.appearance.dim_inactive_panes;
        if let Some(wallpaper) = &self.wallpaper {
            settings.terminal.background_image = Some(wallpaper.image.key());
            settings.terminal.background_scope = wallpaper.scope;
            settings.terminal.background_enabled_tabs = wallpaper.enabled_tabs.clone();
            settings.terminal.background_enabled = wallpaper.enabled;
            settings.terminal.background_opacity = wallpaper.opacity.clamp(
                MIN_TERMINAL_BACKGROUND_OPACITY,
                MAX_TERMINAL_BACKGROUND_OPACITY,
            );
        }
        settings.terminal.theme = self.terminal.theme;
        settings.terminal.system_themes = self.terminal.system_themes;
        settings.terminal.font_family = self.terminal.font_family;
        settings.terminal.custom_font_family = self.terminal.custom_font_family;
        settings.terminal.cjk_font_family = self.terminal.cjk_font_family;
        settings.terminal.font_ligatures = self.terminal.font_ligatures;
        settings.terminal.font_weight = self.terminal.font_weight;
        settings.terminal.font_size = self.terminal.font_size;
        settings.terminal.line_height = self.terminal.line_height;
        settings.terminal.character_spacing = self.terminal.character_spacing;
        settings.terminal.cursor_style = self.terminal.cursor_style;
        settings.terminal.cursor_blink = self.terminal.cursor_blink;
        settings.terminal.confirm_before_closing_ssh = self.terminal.confirm_before_closing_ssh;
        settings.terminal.unicode.width_mode = self.terminal.unicode_width_mode;
        if let Some(value) = self.terminal.semantic_coloring {
            settings.terminal.semantic_coloring = value;
        }
        if let Some(value) = self.terminal.selection_highlighting {
            settings.terminal.selection_highlighting = value;
        }
        if let Some(value) = self.terminal.optical_bloom {
            settings.terminal.optical_bloom = value;
        }
        if let Some(value) = self.terminal.crt_effect {
            settings.terminal.crt_effect = value;
        }
        if let Some(value) = self.terminal.right_click_paste {
            settings.terminal.right_click_paste = value;
        }
        if let Some(value) = self.terminal.right_click_paste_respects_mouse_tracking {
            settings.terminal.right_click_paste_respects_mouse_tracking = value;
        }
        if let Some(value) = self.terminal.semantic_scheme {
            settings.terminal.semantic_scheme = value;
        }
        for rule in settings.terminal.effective_highlight_rules_mut() {
            if let Some(enabled) = self.terminal.rule_enabled.get(&rule.id) {
                rule.enabled = *enabled;
            }
        }
        let bar = &mut settings.terminal.command_bar;
        let saved = self.terminal.command_bar;
        bar.enabled = saved.enabled;
        bar.show_command_sender = saved.show_command_sender;
        bar.current_directory_awareness = saved.current_directory_awareness;
        bar.show_current_directory = saved.show_current_directory;
        bar.quick_commands_enabled = saved.quick_commands_enabled;
        bar.quick_bar_enabled = saved.quick_bar_enabled;
        bar.quick_bar_category = saved.quick_bar_category;
        bar.quick_commands_confirm_before_run = saved.quick_commands_confirm_before_run;
        bar.quick_commands_show_toast = saved.quick_commands_show_toast;
        settings.sidebar_ui.hidden_toolbar_items = self.sidebar_ui.hidden_toolbar_items;
        if let Some(grouped) = self.sidebar_ui.group_host_tools {
            settings.sidebar_ui.group_host_tools = grouped;
        }
        settings.sidebar_ui.pinned_host_tools = self.sidebar_ui.pinned_host_tools;
        settings.sidebar_ui.host_tools_layout = self.sidebar_ui.host_tools_layout;
        settings.sidebar_ui.navigation_hidden = self.sidebar_ui.navigation_hidden;
        settings.sidebar_ui.tools_hidden = self.sidebar_ui.tools_hidden;
        settings.sidebar_ui.navigation_floating = self.sidebar_ui.navigation_floating;
        settings.sidebar_ui.tools_floating = self.sidebar_ui.tools_floating;
        settings.sidebar_ui.context_panel = self.sidebar_ui.context_panel;
        settings.sidebar_ui.host_tool = self.sidebar_ui.host_tool;
        settings.sidebar_ui.active_section = self.sidebar_ui.active_section;
        settings.sidebar_ui.width = self.sidebar_ui.width;
        settings.sidebar_ui.ai_sidebar_width = self.sidebar_ui.ai_sidebar_width;
        settings.sidebar_ui.collapsed = self.sidebar_ui.collapsed;
        settings.sidebar_ui.ai_sidebar_collapsed = self.sidebar_ui.ai_sidebar_collapsed;
        settings.sidebar_ui.zen_mode = self.sidebar_ui.zen_mode;
        settings.sidebar_ui.session_sort_order = self.sidebar_ui.session_sort_order;
        if let Some(show) = self.sidebar_ui.show_connection_type_badges {
            settings.sidebar_ui.show_connection_type_badges = show;
        }
        settings.custom_themes = display_palettes(&self.custom_themes);
        settings.keybindings.overrides = self.keybindings;
        settings.keybindings.priority = self.shortcut_priority;
        settings.keybindings.terminal_actions = self.terminal_actions;
        settings.sftp.presentation = self.sftp.presentation;
        settings.sftp.conflict_action = self.sftp.conflict_action;
        settings.sftp.sidebar_view_mode = self.sftp.view_mode;
        settings.sftp.sort_field = self.sftp.sort_field;
        settings.sftp.sort_direction = self.sftp.sort_direction;
        settings.sftp.sort_case_sensitive = self.sftp.sort_case_sensitive;
        settings.sftp.sidebar_session_fraction = self.sftp.session_fraction.clamp(0.2, 0.75);
        settings.sftp.preview_max_size_mb = self
            .sftp
            .preview_max_size_mb
            .clamp(MIN_PREVIEW_MAX_SIZE_MB, MAX_PREVIEW_MAX_SIZE_MB);
        settings.sftp.local_preview_max_size_mb = self
            .sftp
            .local_preview_max_size_mb
            .clamp(MIN_PREVIEW_MAX_SIZE_MB, MAX_PREVIEW_MAX_SIZE_MB);
    }

    pub fn complete_onboarding(&mut self, enable_ai: bool) {
        self.onboarding_completed = true;
        self.disclaimer_accepted = true;
        self.ai_enabled = enable_ai;
        self.ai_confirmed = enable_ai;
    }
}

fn display_palettes(themes: &Map<String, Value>) -> Map<String, Value> {
    // Background paths and other host-specific metadata do not belong in browser storage.
    fn colors(theme: &Value, key: &str, fields: &[crate::ThemeColorField]) -> Option<Value> {
        let source = theme.get(key)?;
        let palette: Option<Map<String, Value>> = fields
            .iter()
            .map(|field| {
                let value = source.get(field.json_key)?.as_str()?;
                crate::parse_color_hex(value)?;
                Some((field.json_key.to_owned(), Value::String(value.to_owned())))
            })
            .collect();
        palette.map(Value::Object)
    }
    themes.iter().filter_map(|(id, theme)| {
        Some((id.clone(), serde_json::json!({
            "version": crate::theme::CUSTOM_THEME_IMPORT_VERSION,
            "name": theme.get("name")?.as_str()?,
            "terminalColors": colors(theme, "terminalColors", crate::TERMINAL_THEME_COLOR_FIELDS)?,
            "uiColors": colors(theme, "uiColors", crate::UI_THEME_COLOR_FIELDS)?,
        })))
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_theme::{ThemeTokens, theme_by_id};

    #[test]
    fn browser_display_restores_the_selected_palette_without_storing_private_settings() {
        let mut settings = PersistedSettings::default();
        settings.general.language = Language::ZhCn;
        settings.appearance.theme = "custom:night".into();
        settings.terminal.font_size = 19;
        settings.sidebar_ui.collapsed = true;
        settings.sidebar_ui.navigation_hidden = true;
        settings.sidebar_ui.tools_floating = true;
        settings.sidebar_ui.zen_mode = true;
        settings.sidebar_ui.context_panel = "host_tools".into();
        settings.sidebar_ui.host_tool = "logs".into();
        settings.sidebar_ui.active_section = "session_manager".into();
        settings.sftp.presentation = SftpPresentationPreference::Sidebar;
        settings.sftp.sidebar_view_mode = SftpSidebarViewMode::Tree;
        settings.sftp.sort_field = SftpSortFieldPreference::Modified;
        settings.sftp.sort_direction = SftpSortDirectionPreference::Desc;
        settings.sftp.sort_case_sensitive = true;
        settings.sftp.sidebar_session_fraction = 0.6;
        settings.sftp.conflict_action = ConflictAction::Rename;
        let secret = "synthetic-private-marker";
        settings.terminal.background_image = Some(format!("/home/{secret}/oxide-ambient-v1.png"));
        let unbundled =
            serde_json::to_string(&BrowserPreferences::capture(&settings, Map::new())).unwrap();
        assert!(!unbundled.contains(secret));
        let key = "browser-wallpaper:1bf392e8-9241-4eb0-8fa3-e19e02dac012";
        settings.terminal.background_image = Some(key.into());
        let imported =
            serde_json::to_value(BrowserPreferences::capture(&settings, Map::new())).unwrap();
        assert_eq!(
            imported["wallpaper"]["image"],
            "1bf392e8-9241-4eb0-8fa3-e19e02dac012"
        );
        let mut reloaded = PersistedSettings::default();
        serde_json::from_value::<BrowserPreferences>(imported)
            .unwrap()
            .apply(&mut reloaded);
        assert_eq!(reloaded.terminal.background_image.as_deref(), Some(key));
        settings.terminal.background_image = Some("oxide-verdant-v1.webp".into());
        settings.terminal.background_enabled = false;
        settings.terminal.background_opacity = 0.41;
        settings.terminal.command_bar.show_command_sender = false;
        settings.terminal.background_scope = BackgroundScope::Content;
        settings.terminal.background_enabled_tabs = vec!["settings".into(), secret.into()];
        settings
            .ai
            .extra
            .insert("apiKey".into(), Value::from(secret));
        settings
            .appearance
            .extra
            .insert("extension".into(), Value::from(secret));
        let built_in = theme_by_id("azurite");
        let mut theme = crate::custom_theme_json(
            "Night",
            built_in.terminal,
            ThemeTokens::from_builtin(built_in).ui,
        );
        theme["background"] = serde_json::json!({"image": secret});
        settings.custom_themes.insert("custom:night".into(), theme);

        let keys = serde_json::json!({"terminal.scrollTop": {"mac": null, "other": {"key": "f6"}}});
        let mut browser = BrowserPreferences::capture(&settings, keys.as_object().unwrap().clone());
        browser.complete_onboarding(true);
        let json = serde_json::to_string(&browser).unwrap();
        assert!(!json.contains(secret));
        let mut restored = PersistedSettings::default();
        serde_json::from_str::<BrowserPreferences>(&json)
            .unwrap()
            .apply(&mut restored);
        assert!(restored.onboarding_completed && restored.onboarding_disclaimer_accepted);
        assert!(restored.ai.enabled && restored.ai.enabled_confirmed);
        assert_eq!(restored.general.language, Language::ZhCn);
        assert_eq!(restored.appearance.theme, "custom:night");
        assert_eq!(restored.terminal.font_size, 19);
        assert_eq!(
            restored.terminal.background_image.as_deref(),
            Some("oxide-verdant-v1.webp")
        );
        assert!(!restored.terminal.background_enabled);
        assert!(!restored.terminal.command_bar.show_command_sender);
        assert_eq!(restored.terminal.background_opacity, 0.41);
        assert_eq!(restored.terminal.background_scope, BackgroundScope::Content);
        assert_eq!(restored.terminal.background_enabled_tabs, ["settings"]);
        assert_eq!(
            restored.keybindings.overrides["terminal.scrollTop"],
            serde_json::json!({"mac":null,"other":{"key":"f6"}})
        );
        assert!(restored.sidebar_ui.collapsed);
        assert!(restored.sidebar_ui.navigation_hidden && !restored.sidebar_ui.tools_hidden);
        assert!(restored.sidebar_ui.tools_floating && !restored.sidebar_ui.navigation_floating);
        assert!(restored.sidebar_ui.zen_mode);
        assert_eq!(restored.sidebar_ui.active_section, "session_manager");
        assert_eq!(restored.sidebar_ui.context_panel, "host_tools");
        assert_eq!(restored.sidebar_ui.host_tool, "logs");
        assert_eq!(
            restored.sftp.presentation,
            SftpPresentationPreference::Sidebar
        );
        assert_eq!(restored.sftp.sidebar_view_mode, SftpSidebarViewMode::Tree);
        assert_eq!(restored.sftp.sort_field, SftpSortFieldPreference::Modified);
        assert_eq!(
            restored.sftp.sort_direction,
            SftpSortDirectionPreference::Desc
        );
        assert!(restored.sftp.sort_case_sensitive);
        assert_eq!(restored.sftp.sidebar_session_fraction, 0.6);
        assert_eq!(restored.sftp.conflict_action, ConflictAction::Rename);
        assert_eq!(restored.custom_themes["custom:night"]["name"], "Night");
        assert_eq!(
            restored.custom_themes["custom:night"]["uiColors"]["bg"],
            settings.custom_themes["custom:night"]["uiColors"]["bg"]
        );
    }
}
