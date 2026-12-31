#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct BufferSettings {
    pub max_lines: i64,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for BufferSettings {
    fn default() -> Self {
        Self {
            max_lines: DEFAULT_BACKEND_HOT_BUFFER_LINES,
            extra: ExtraFields::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AppIconVariant {
    #[default]
    Default,
    WhiteBlue,
    WhiteGraphite,
    WhiteGreen,
    WhitePurple,
    WhiteRed,
    #[serde(alias = "orange")]
    FilledOrange,
    #[serde(alias = "blue")]
    FilledBlue,
    #[serde(alias = "graphite")]
    FilledGraphite,
    #[serde(alias = "green")]
    FilledGreen,
    #[serde(alias = "purple")]
    FilledPurple,
    #[serde(alias = "red")]
    FilledRed,
    ObsidianOxide,
    StealthMono,
    DarkVerdigris,
    BrushedTitanium,
    CrtPhosphor,
    AmberCrt,
    CyberSynth,
    PixelRetro,
    TerminalWindow,
    SolarEclipse,
    Keycap,
    DotMatrix,
    NeonTube,
    Aperture,
    PcbVia,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum AppearanceScheme {
    Light,
    Dark,
}

impl AppearanceScheme {
    pub fn is_dark(self) -> bool {
        self == Self::Dark
    }

    pub fn from_dark(dark: bool) -> Self {
        if dark { Self::Dark } else { Self::Light }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CornerStyle {
    #[default]
    Circular,
    Continuous,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum UiStyle {
    Classic,
    #[default]
    Modern,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub enum GpuBackendPreference {
    #[default]
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "vulkan")]
    Vulkan,
    #[serde(rename = "opengl")]
    OpenGl,
    #[serde(rename = "software")]
    Software,
}

impl GpuBackendPreference {
    pub fn as_env_value(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Vulkan => "vulkan",
            Self::OpenGl => "opengl",
            Self::Software => "software",
        }
    }

    pub fn parse_token(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "vulkan" => Some(Self::Vulkan),
            "opengl" => Some(Self::OpenGl),
            "software" => Some(Self::Software),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum DisplayProtocolPreference {
    #[default]
    Auto,
    Wayland,
    X11,
}

impl DisplayProtocolPreference {
    pub fn as_env_value(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Wayland => "wayland",
            Self::X11 => "x11",
        }
    }

    pub fn parse_token(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "wayland" => Some(Self::Wayland),
            "x11" => Some(Self::X11),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppearanceSettings {
    pub theme: String,
    #[serde(default)]
    pub follow_system_appearance: bool,
    #[serde(default)]
    pub manual_scheme: Option<AppearanceScheme>,
    #[serde(default)]
    pub system_themes: SystemThemeSettings,
    #[serde(default)]
    pub app_icon: AppIconVariant,
    pub sidebar_collapsed_default: bool,
    #[serde(default)]
    pub ui_style: UiStyle,
    pub ui_density: UiDensity,
    pub border_radius: i64,
    #[serde(default)]
    pub corner_style: CornerStyle,
    #[serde(default = "default_ui_font_size")]
    pub ui_font_size: i64,
    pub ui_font_family: String,
    #[serde(default = "default_show_window_titlebar")]
    pub show_window_titlebar: bool,
    #[serde(default)]
    pub use_system_titlebar: bool,
    #[serde(default)]
    pub zen_mode_keep_tabbar: bool,
    #[serde(default)]
    pub dim_inactive_panes: bool,
    #[serde(default = "default_window_opacity")]
    pub window_opacity: f64,
    pub animation_speed: AnimationSpeed,
    pub frosted_glass: FrostedGlassMode,
    #[serde(default)]
    pub in_app_frosted_glass: bool,
    #[serde(default = "default_in_app_frosted_glass_opacity")]
    pub in_app_frosted_glass_opacity: f64,
    #[serde(default = "default_in_app_frosted_glass_blur_strength")]
    pub in_app_frosted_glass_blur_strength: f64,
    pub render_profile: RenderProfile,
    #[serde(default)]
    pub gpu_backend: GpuBackendPreference,
    #[serde(default)]
    pub display_protocol: DisplayProtocolPreference,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            theme: DEFAULT_COLOR_THEME.to_string(),
            follow_system_appearance: false,
            manual_scheme: None,
            system_themes: SystemThemeSettings::default(),
            app_icon: AppIconVariant::default(),
            sidebar_collapsed_default: false,
            ui_style: UiStyle::default(),
            ui_density: UiDensity::Comfortable,
            border_radius: 6,
            corner_style: CornerStyle::default(),
            ui_font_size: default_ui_font_size(),
            ui_font_family: String::new(),
            show_window_titlebar: true,
            use_system_titlebar: false,
            zen_mode_keep_tabbar: false,
            dim_inactive_panes: false,
            window_opacity: DEFAULT_WINDOW_OPACITY,
            animation_speed: AnimationSpeed::Normal,
            frosted_glass: FrostedGlassMode::Off,
            in_app_frosted_glass: false,
            in_app_frosted_glass_opacity: DEFAULT_IN_APP_FROSTED_GLASS_OPACITY,
            in_app_frosted_glass_blur_strength: DEFAULT_IN_APP_FROSTED_GLASS_BLUR_STRENGTH,
            render_profile: RenderProfile::Auto,
            gpu_backend: GpuBackendPreference::Auto,
            display_protocol: DisplayProtocolPreference::Auto,
            extra: ExtraFields::new(),
        }
    }
}

impl AppearanceSettings {
    pub fn active_scheme(&self, system_dark: bool) -> Option<AppearanceScheme> {
        if self.follow_system_appearance {
            Some(AppearanceScheme::from_dark(system_dark))
        } else {
            self.manual_scheme
        }
    }
}

pub const DEFAULT_UI_FONT_SIZE: i64 = 14;
pub const DEFAULT_WINDOW_OPACITY: f64 = 1.0;
pub const MIN_WINDOW_OPACITY: f64 = 0.5;
pub const MAX_WINDOW_OPACITY: f64 = 1.0;
pub const DEFAULT_IN_APP_FROSTED_GLASS_OPACITY: f64 = 0.78;
pub const MIN_IN_APP_FROSTED_GLASS_OPACITY: f64 = 0.0;
pub const MAX_IN_APP_FROSTED_GLASS_OPACITY: f64 = 1.0;
/// The midpoint preserves the original per-surface blur radii.
pub const DEFAULT_IN_APP_FROSTED_GLASS_BLUR_STRENGTH: f64 = 0.5;

fn default_ui_font_size() -> i64 {
    DEFAULT_UI_FONT_SIZE
}

fn default_show_window_titlebar() -> bool {
    true
}

fn default_window_opacity() -> f64 {
    DEFAULT_WINDOW_OPACITY
}

fn default_in_app_frosted_glass_opacity() -> f64 {
    DEFAULT_IN_APP_FROSTED_GLASS_OPACITY
}

fn default_in_app_frosted_glass_blur_strength() -> f64 {
    DEFAULT_IN_APP_FROSTED_GLASS_BLUR_STRENGTH
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionDefaults {
    #[serde(default)]
    pub video_decode: oxideterm_remote_desktop::VideoDecodePreference,
    pub username: String,
    pub port: i64,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for ConnectionDefaults {
    fn default() -> Self {
        Self {
            video_decode: Default::default(),
            username: "root".to_string(),
            port: 22,
            extra: ExtraFields::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TreeUiState {
    pub expanded_ids: Vec<String>,
    pub focused_node_id: Option<String>,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

pub const AI_SIDEBAR_ABSOLUTE_MIN_WIDTH: f32 = 280.0;
// The GPUI shell combines this Tauri-compatible baseline with a viewport ratio
// so wide windows can allocate more space without weakening the compact fallback.
pub const AI_SIDEBAR_ABSOLUTE_MAX_WIDTH: f32 = 500.0;
pub const AI_SIDEBAR_DEFAULT_WIDTH: i64 = 340;

pub const FILE_MANAGER_SIDEBAR_DEFAULT_WIDTH: i64 = 184;
pub const FILE_MANAGER_SIDEBAR_MIN_WIDTH: i64 = 160;
pub const FILE_MANAGER_SIDEBAR_MAX_WIDTH: i64 = 480;

fn default_closed_session_retention_secs() -> i64 {
    NO_TIMEOUT_SECS
}

fn default_file_manager_sidebar_width() -> i64 {
    FILE_MANAGER_SIDEBAR_DEFAULT_WIDTH
}

fn default_show_app_lock_icon() -> bool {
    true
}

fn default_show_connection_type_badges() -> bool {
    true
}

fn default_group_host_tools() -> bool {
    true
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionSortOrder {
    #[default]
    Default,
    NameAscending,
    NameDescending,
    ConnectedFirst,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogSortField {
    Custom,
    Name,
    Host,
    Port,
    Username,
    AuthType,
    Group,
    #[default]
    LastUsed,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogSortDirection {
    Asc,
    #[default]
    Desc,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginMarketplaceSort {
    #[default]
    Name,
    RecentUpdates,
    NewestListings,
}

/// Only user-hidden entries are stored, so new tools appear by default.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct HiddenToolbarItems {
    pub navigation: std::collections::BTreeSet<String>,
    pub tools: std::collections::BTreeSet<String>,
    pub terminal: std::collections::BTreeSet<String>,
}

/// Built-in default grouping of the 12 Host Tools (Monitoring / Operations / Tools).
pub const DEFAULT_HOST_TOOL_GROUPS: [&[&str]; 3] = [
    &["monitor", "processes", "gpu", "container"],
    &["services", "logs", "ports", "tmux"],
    &["filesystems", "schedules", "packages", "redis"],
];

/// User-defined grouping and visibility for Host Tools in the right rail and panel switcher.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HostToolsLayoutState {
    /// Custom ordered groups of `HostToolId` keys. Empty uses `DEFAULT_HOST_TOOL_GROUPS`.
    #[serde(default)]
    pub groups: Vec<Vec<String>>,
    /// Tools completely hidden from the right rail, overflow menu, and panel switcher.
    #[serde(default)]
    pub hidden: std::collections::BTreeSet<String>,
}

impl HostToolsLayoutState {
    pub fn is_default(&self) -> bool {
        self.groups.is_empty() && self.hidden.is_empty()
    }

    pub fn is_hidden(&self, tool_key: &str) -> bool {
        self.hidden.contains(tool_key)
    }

    /// Returns normalized visible groups (excluding hidden tools and empty groups),
    /// appending any known non-hidden tool not yet present so future tools appear automatically.
    pub fn effective_visible_groups(&self) -> Vec<Vec<String>> {
        let mut seen = std::collections::BTreeSet::new();
        let mut result: Vec<Vec<String>> = Vec::new();
        let source: Vec<Vec<String>> = if self.groups.is_empty() {
            DEFAULT_HOST_TOOL_GROUPS
                .iter()
                .map(|g| g.iter().map(|s| (*s).to_string()).collect())
                .collect()
        } else {
            self.groups.clone()
        };
        for group in source {
            let mut items = Vec::new();
            for key in group {
                if !self.hidden.contains(&key)
                    && Self::is_known_tool(&key)
                    && seen.insert(key.clone())
                {
                    items.push(key);
                }
            }
            if !items.is_empty() {
                result.push(items);
            }
        }
        // Append any newly added built-in tool that is neither hidden nor yet placed.
        let mut missing = Vec::new();
        for group in DEFAULT_HOST_TOOL_GROUPS {
            for &key in group {
                if !self.hidden.contains(key) && seen.insert(key.to_string()) {
                    missing.push(key.to_string());
                }
            }
        }
        if !missing.is_empty() {
            if let Some(last) = result.last_mut() {
                last.extend(missing);
            } else {
                result.push(missing);
            }
        }
        result
    }

    /// Materializes `self.groups` from defaults before mutating so edits preserve current order.
    fn materialize_groups(&mut self) {
        if self.groups.is_empty() {
            self.groups = self.effective_visible_groups();
        } else {
            // Keep explicit empty groups during editing, but normalize tool membership.
            let mut seen = std::collections::BTreeSet::new();
            for group in &mut self.groups {
                group.retain(|key| {
                    !self.hidden.contains(key)
                        && Self::is_known_tool(key)
                        && seen.insert(key.clone())
                });
            }
            let mut missing = Vec::new();
            for group in DEFAULT_HOST_TOOL_GROUPS {
                for &key in group {
                    if !self.hidden.contains(key) && seen.insert(key.to_string()) {
                        missing.push(key.to_string());
                    }
                }
            }
            if !missing.is_empty() {
                if let Some(last) = self.groups.last_mut() {
                    last.extend(missing);
                } else {
                    self.groups.push(missing);
                }
            }
        }
    }

    /// Returns groups for the settings editor (may include a freshly added empty group).
    pub fn editable_groups(&self) -> Vec<Vec<String>> {
        if self.groups.is_empty() {
            self.effective_visible_groups()
        } else {
            let mut copy = self.clone();
            copy.materialize_groups();
            copy.groups
        }
    }

    pub fn hide_tool(&mut self, tool_key: &str) {
        if !Self::is_known_tool(tool_key) {
            return;
        }
        self.hidden.insert(tool_key.to_string());
        for group in &mut self.groups {
            group.retain(|key| key != tool_key);
        }
        self.groups.retain(|group| !group.is_empty());
    }

    pub fn show_tool(&mut self, tool_key: &str) {
        if !self.hidden.remove(tool_key) {
            return;
        }
        if !self.groups.is_empty() {
            let already = self
                .groups
                .iter()
                .any(|group| group.iter().any(|key| key == tool_key));
            if !already {
                if let Some(last) = self.groups.last_mut() {
                    last.push(tool_key.to_string());
                } else {
                    self.groups.push(vec![tool_key.to_string()]);
                }
            }
        }
    }

    pub fn move_tool_in_group(&mut self, group_index: usize, tool_key: &str, delta: isize) {
        self.materialize_groups();
        let Some(group) = self.groups.get_mut(group_index) else {
            return;
        };
        let Some(pos) = group.iter().position(|key| key == tool_key) else {
            return;
        };
        let target = (pos as isize + delta).clamp(0, group.len().saturating_sub(1) as isize) as usize;
        if target != pos {
            let item = group.remove(pos);
            group.insert(target, item);
        }
    }

    pub fn move_tool_to_group(&mut self, tool_key: &str, target_group: usize) {
        self.materialize_groups();
        if target_group >= self.groups.len() {
            return;
        }
        let mut removed = false;
        for group in &mut self.groups {
            if let Some(pos) = group.iter().position(|key| key == tool_key) {
                group.remove(pos);
                removed = true;
                break;
            }
        }
        if removed {
            self.groups[target_group].push(tool_key.to_string());
        }
    }

    pub fn add_group(&mut self) {
        self.materialize_groups();
        self.groups.push(Vec::new());
    }

    pub fn remove_group(&mut self, group_index: usize) {
        self.materialize_groups();
        if group_index >= self.groups.len() || self.groups.len() <= 1 {
            return;
        }
        let displaced = self.groups.remove(group_index);
        if !displaced.is_empty() {
            let fallback = group_index.saturating_sub(1).min(self.groups.len() - 1);
            self.groups[fallback].extend(displaced);
        }
    }

    pub fn move_group(&mut self, group_index: usize, delta: isize) {
        self.materialize_groups();
        if group_index >= self.groups.len() {
            return;
        }
        let target = (group_index as isize + delta)
            .clamp(0, self.groups.len().saturating_sub(1) as isize) as usize;
        if target != group_index {
            let group = self.groups.remove(group_index);
            self.groups.insert(target, group);
        }
    }

    pub fn reset(&mut self) {
        self.groups.clear();
        self.hidden.clear();
    }

    fn is_known_tool(key: &str) -> bool {
        DEFAULT_HOST_TOOL_GROUPS
            .iter()
            .any(|group| group.contains(&key))
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SidebarUiState {
    #[serde(default)]
    pub hidden_toolbar_items: HiddenToolbarItems,
    #[serde(default = "default_group_host_tools")]
    pub group_host_tools: bool,
    #[serde(default)]
    pub pinned_host_tools: Vec<String>,
    #[serde(default)]
    pub host_tools_layout: HostToolsLayoutState,
    #[serde(default)]
    pub swap_sidebars: bool,
    #[serde(default)]
    pub session_sort_order: SessionSortOrder,
    #[serde(default = "default_closed_session_retention_secs")]
    pub closed_session_retention_secs: i64,
    #[serde(default)]
    pub session_manual_order: Vec<String>,
    #[serde(default)]
    pub catalog_sort_field: CatalogSortField,
    #[serde(default)]
    pub catalog_sort_direction: CatalogSortDirection,
    #[serde(default)]
    pub catalog_manual_order: Vec<String>,
    #[serde(default)]
    pub catalog_group_manual_order: Vec<String>,
    #[serde(default)]
    pub hidden_local_terminal_profile_ids: Vec<String>,
    #[serde(default)]
    pub navigation_hidden: bool,
    #[serde(default)]
    pub tools_hidden: bool,
    #[serde(default)]
    pub navigation_floating: bool,
    #[serde(default)]
    pub tools_floating: bool,
    #[serde(default)]
    pub context_panel: String,
    #[serde(default)]
    pub host_tool: String,
    pub collapsed: bool,
    pub active_section: String,
    pub width: i64,
    pub ai_sidebar_collapsed: bool,
    pub ai_sidebar_width: i64,
    #[serde(default = "default_file_manager_sidebar_width")]
    pub file_manager_sidebar_width: i64,
    pub zen_mode: bool,
    #[serde(default = "default_show_app_lock_icon")]
    pub show_app_lock_icon: bool,
    #[serde(default)]
    pub expand_groups_by_default: bool,
    #[serde(default = "default_show_connection_type_badges")]
    pub show_connection_type_badges: bool,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

impl Default for SidebarUiState {
    fn default() -> Self {
        Self {
            hidden_toolbar_items: Default::default(),
            group_host_tools: default_group_host_tools(),
            pinned_host_tools: Vec::new(),
            host_tools_layout: HostToolsLayoutState::default(),
            swap_sidebars: false,
            navigation_hidden: Default::default(),
            tools_hidden: Default::default(),
            navigation_floating: Default::default(),
            tools_floating: Default::default(),
            context_panel: Default::default(),
            host_tool: Default::default(),
            collapsed: false,
            active_section: "sessions".to_string(),
            session_sort_order: SessionSortOrder::Default,
            closed_session_retention_secs: NO_TIMEOUT_SECS,
            session_manual_order: Vec::new(),
            catalog_sort_field: CatalogSortField::LastUsed,
            catalog_sort_direction: CatalogSortDirection::Desc,
            catalog_manual_order: Vec::new(),
            catalog_group_manual_order: Vec::new(),
            hidden_local_terminal_profile_ids: Vec::new(),
            width: 300,
            ai_sidebar_collapsed: true,
            ai_sidebar_width: AI_SIDEBAR_DEFAULT_WIDTH,
            file_manager_sidebar_width: FILE_MANAGER_SIDEBAR_DEFAULT_WIDTH,
            zen_mode: false,
            show_app_lock_icon: true,
            expand_groups_by_default: false,
            show_connection_type_badges: true,
            extra: ExtraFields::new(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsNavigationSettings {
    #[serde(default)]
    pub groups: Vec<Vec<String>>,
    #[serde(flatten)]
    pub extra: ExtraFields,
}

#[cfg(test)]
mod sidebar_ui_state_tests {
    use super::SidebarUiState;

    #[test]
    fn sidebar_rail_placement_defaults_to_original_and_persists_swaps() {
        let mut settings = SidebarUiState::default();
        assert!(!settings.swap_sidebars);

        settings.swap_sidebars = true;
        let value = serde_json::to_value(settings).expect("serialize sidebar settings");
        assert_eq!(value["swapSidebars"], serde_json::json!(true));

        let restored: SidebarUiState = serde_json::from_value(value.clone()).unwrap();
        assert!(restored.swap_sidebars);

        let mut legacy = value;
        legacy.as_object_mut().unwrap().remove("swapSidebars");
        let legacy: SidebarUiState = serde_json::from_value(legacy).unwrap();
        assert!(!legacy.swap_sidebars);
    }
}
