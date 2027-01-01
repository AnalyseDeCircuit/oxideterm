// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Custom theme editor model and serialization helpers.
//!
//! Theme parsing and editor color conversion are settings-domain behavior, not
//! GPUI rendering. The app keeps the modal layout while this module owns the
//! JSON shape, color normalization, and editor value conversion.

use oxideterm_settings::{AppearanceScheme, PersistedSettings, SystemThemeSettings};
use oxideterm_theme::{AppUiColors, BUILT_IN_THEMES, TerminalTheme, ThemeTokens, theme_by_id};

pub const CUSTOM_THEME_PREFIX: &str = "custom:";
pub(crate) const CUSTOM_THEME_IMPORT_VERSION: u64 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeTarget {
    Application,
    Terminal,
}

impl ThemeTarget {
    pub fn system_themes(
        self,
        settings: &PersistedSettings,
    ) -> &oxideterm_settings::SystemThemeSettings {
        match self {
            Self::Application => &settings.appearance.system_themes,
            Self::Terminal => &settings.terminal.system_themes,
        }
    }

    pub fn system_themes_mut(
        self,
        settings: &mut PersistedSettings,
    ) -> &mut oxideterm_settings::SystemThemeSettings {
        match self {
            Self::Application => &mut settings.appearance.system_themes,
            Self::Terminal => &mut settings.terminal.system_themes,
        }
    }

    pub fn resolved_id(self, settings: &PersistedSettings, dark: bool) -> &str {
        match settings.appearance.active_scheme(dark) {
            Some(scheme) => self.scheme_id(settings, scheme.is_dark()),
            None => self.selected_id(settings),
        }
    }

    pub fn scheme_id(self, settings: &PersistedSettings, dark: bool) -> &str {
        if dark {
            &self.system_themes(settings).dark
        } else {
            &self.system_themes(settings).light
        }
    }

    pub fn apply_for_scheme(
        self,
        settings: &mut PersistedSettings,
        dark: Option<bool>,
        id: String,
    ) {
        match dark {
            Some(true) => self.system_themes_mut(settings).dark = id,
            Some(false) => self.system_themes_mut(settings).light = id,
            None => self.apply(settings, id),
        }
    }
    pub fn selected_id(self, settings: &PersistedSettings) -> &str {
        match self {
            Self::Application => &settings.appearance.theme,
            Self::Terminal => &settings.terminal.theme,
        }
    }

    pub fn apply(self, settings: &mut PersistedSettings, id: String) {
        match self {
            Self::Application => settings.appearance.theme = id,
            Self::Terminal => settings.terminal.theme = id,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppearanceSchemeError {
    Unassigned,
    Unavailable(AppearanceScheme),
    Identical,
}

pub fn validate_appearance_scheme(
    settings: &PersistedSettings,
    scheme: AppearanceScheme,
) -> Result<(), AppearanceSchemeError> {
    for target in [ThemeTarget::Application, ThemeTarget::Terminal] {
        let id = target.scheme_id(settings, scheme.is_dark());
        let valid = BUILT_IN_THEMES.iter().any(|theme| theme.id == id)
            || settings
                .custom_themes
                .get(id)
                .is_some_and(|theme| match target {
                    ThemeTarget::Application => theme
                        .get("uiColors")
                        .and_then(app_ui_colors_from_value)
                        .is_some(),
                    ThemeTarget::Terminal => theme.get("terminalColors").is_some_and(|colors| {
                        TERMINAL_THEME_COLOR_FIELDS
                            .iter()
                            .all(|field| color_value(colors, field.json_key).is_some())
                    }),
                });
        if !valid {
            return Err(AppearanceSchemeError::Unavailable(scheme));
        }
    }
    Ok(())
}

pub fn next_appearance_scheme(
    settings: &PersistedSettings,
    system_dark: bool,
) -> Result<AppearanceScheme, AppearanceSchemeError> {
    let current = settings
        .appearance
        .active_scheme(system_dark)
        .ok_or(AppearanceSchemeError::Unassigned)?;
    let next = AppearanceScheme::from_dark(!current.is_dark());
    validate_appearance_scheme(settings, next)?;
    if [ThemeTarget::Application, ThemeTarget::Terminal]
        .into_iter()
        .all(|target| target.scheme_id(settings, false) == target.scheme_id(settings, true))
        && settings.terminal.background_for_scheme(Some(false))
            == settings.terminal.background_for_scheme(Some(true))
    {
        return Err(AppearanceSchemeError::Identical);
    }
    Ok(next)
}

pub fn apply_appearance_mode(settings: &mut PersistedSettings, scheme: Option<AppearanceScheme>) {
    settings.appearance.follow_system_appearance = scheme.is_none();
    if let Some(scheme) = scheme {
        settings.appearance.manual_scheme = Some(scheme);
        // Keep the fixed-theme fields usable by released clients and plugin APIs.
        for target in [ThemeTarget::Application, ThemeTarget::Terminal] {
            let id = target.scheme_id(settings, scheme.is_dark()).to_owned();
            target.apply(settings, id);
        }
        let background = settings
            .terminal
            .background_for_scheme(Some(scheme.is_dark()));
        settings.terminal.apply_background_style(background);
    }
}

pub fn assign_current_appearance(
    settings: &mut PersistedSettings,
    scheme: AppearanceScheme,
    system_dark: bool,
) {
    let background = settings.resolved_background(system_dark);
    for target in [ThemeTarget::Application, ThemeTarget::Terminal] {
        let id = target.resolved_id(settings, system_dark).to_owned();
        target.apply_for_scheme(settings, Some(scheme.is_dark()), id);
    }
    settings
        .terminal
        .set_background_for_scheme(Some(scheme.is_dark()), background);
    apply_appearance_mode(settings, Some(scheme));
}

#[derive(Clone, Copy)]
pub struct ThemeColorField {
    pub json_key: &'static str,
    pub label_key: &'static str,
}

pub const TERMINAL_THEME_COLOR_FIELDS: &[ThemeColorField] = &[
    ThemeColorField {
        json_key: "background",
        label_key: "bg",
    },
    ThemeColorField {
        json_key: "foreground",
        label_key: "fg",
    },
    ThemeColorField {
        json_key: "cursor",
        label_key: "cursor",
    },
    ThemeColorField {
        json_key: "selectionBackground",
        label_key: "selection",
    },
    ThemeColorField {
        json_key: "black",
        label_key: "black",
    },
    ThemeColorField {
        json_key: "red",
        label_key: "red",
    },
    ThemeColorField {
        json_key: "green",
        label_key: "green",
    },
    ThemeColorField {
        json_key: "yellow",
        label_key: "yellow",
    },
    ThemeColorField {
        json_key: "blue",
        label_key: "blue",
    },
    ThemeColorField {
        json_key: "magenta",
        label_key: "magenta",
    },
    ThemeColorField {
        json_key: "cyan",
        label_key: "cyan",
    },
    ThemeColorField {
        json_key: "white",
        label_key: "white",
    },
    ThemeColorField {
        json_key: "brightBlack",
        label_key: "bright_black",
    },
    ThemeColorField {
        json_key: "brightRed",
        label_key: "bright_red",
    },
    ThemeColorField {
        json_key: "brightGreen",
        label_key: "bright_green",
    },
    ThemeColorField {
        json_key: "brightYellow",
        label_key: "bright_yellow",
    },
    ThemeColorField {
        json_key: "brightBlue",
        label_key: "bright_blue",
    },
    ThemeColorField {
        json_key: "brightMagenta",
        label_key: "bright_magenta",
    },
    ThemeColorField {
        json_key: "brightCyan",
        label_key: "bright_cyan",
    },
    ThemeColorField {
        json_key: "brightWhite",
        label_key: "bright_white",
    },
];

pub const UI_THEME_COLOR_FIELDS: &[ThemeColorField] = &[
    ThemeColorField {
        json_key: "bg",
        label_key: "ui_bg",
    },
    ThemeColorField {
        json_key: "bgPanel",
        label_key: "ui_panel",
    },
    ThemeColorField {
        json_key: "bgCard",
        label_key: "ui_bg_card",
    },
    ThemeColorField {
        json_key: "bgHover",
        label_key: "ui_hover",
    },
    ThemeColorField {
        json_key: "bgActive",
        label_key: "ui_active",
    },
    ThemeColorField {
        json_key: "bgSecondary",
        label_key: "ui_bg_secondary",
    },
    ThemeColorField {
        json_key: "bgElevated",
        label_key: "ui_bg_elevated",
    },
    ThemeColorField {
        json_key: "bgSunken",
        label_key: "ui_bg_sunken",
    },
    ThemeColorField {
        json_key: "text",
        label_key: "ui_text",
    },
    ThemeColorField {
        json_key: "textMuted",
        label_key: "ui_text_muted",
    },
    ThemeColorField {
        json_key: "textSecondary",
        label_key: "ui_text_secondary",
    },
    ThemeColorField {
        json_key: "textHeading",
        label_key: "ui_text",
    },
    ThemeColorField {
        json_key: "border",
        label_key: "ui_border",
    },
    ThemeColorField {
        json_key: "borderStrong",
        label_key: "ui_border_strong",
    },
    ThemeColorField {
        json_key: "divider",
        label_key: "ui_divider",
    },
    ThemeColorField {
        json_key: "accent",
        label_key: "ui_accent",
    },
    ThemeColorField {
        json_key: "accentHover",
        label_key: "ui_accent_hover",
    },
    ThemeColorField {
        json_key: "accentText",
        label_key: "ui_accent_text",
    },
    ThemeColorField {
        json_key: "accentSecondary",
        label_key: "ui_accent_secondary",
    },
    ThemeColorField {
        json_key: "success",
        label_key: "ui_success",
    },
    ThemeColorField {
        json_key: "warning",
        label_key: "ui_warning",
    },
    ThemeColorField {
        json_key: "error",
        label_key: "ui_error",
    },
    ThemeColorField {
        json_key: "info",
        label_key: "ui_info",
    },
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ThemeEditorSection {
    Terminal,
    Ui,
    Background,
}

#[derive(Clone, Debug)]
pub struct ThemeEditorState {
    pub target: ThemeTarget,
    pub system_dark: Option<bool>,
    pub background: oxideterm_settings::BackgroundStyle,
    pub edit_theme_id: Option<String>,
    pub name: String,
    pub duplicate_theme: String,
    pub duplicate_theme_touched: bool,
    pub terminal_colors: Vec<String>,
    pub ui_colors: Vec<String>,
    pub active_section: ThemeEditorSection,
}

pub fn theme_editor_from_settings(
    settings: &PersistedSettings,
    target: ThemeTarget,
    edit_theme_id: Option<String>,
    default_name: String,
) -> ThemeEditorState {
    let fallback_id = valid_builtin_theme_id(target.selected_id(settings))
        .unwrap_or("azurite")
        .to_string();
    let (name, duplicate_theme, terminal, ui) = edit_theme_id
        .as_deref()
        .and_then(|theme_id| {
            let (terminal, ui) = custom_theme_terminal_and_ui(settings, theme_id)?;
            Some((
                custom_theme_name(settings, theme_id).unwrap_or_else(|| default_name.clone()),
                fallback_id.clone(),
                terminal,
                ui,
            ))
        })
        .unwrap_or_else(|| {
            let duplicate_theme = fallback_id.clone();
            let terminal = theme_by_id(&duplicate_theme).terminal;
            // Built-in duplication must preserve the same calibrated UI
            // palette that the running application renders.
            let ui = ThemeTokens::from_builtin(theme_by_id(&duplicate_theme)).ui;
            (default_name, duplicate_theme, terminal, ui)
        });

    ThemeEditorState {
        target,
        system_dark: None,
        background: settings.terminal.background_style(),
        edit_theme_id,
        name,
        duplicate_theme,
        duplicate_theme_touched: false,
        terminal_colors: terminal_theme_to_colors(terminal),
        ui_colors: app_ui_colors_to_colors(ui),
        active_section: match target {
            ThemeTarget::Application => ThemeEditorSection::Ui,
            ThemeTarget::Terminal => ThemeEditorSection::Terminal,
        },
    }
}

pub fn save_theme_editor_to_settings(
    settings: &mut PersistedSettings,
    editor: ThemeEditorState,
) -> Option<String> {
    save_theme_editor_snapshot_to_settings(settings, &editor)
}

/// Persists an immutable editor snapshot without requiring a deep draft clone.
pub fn save_theme_editor_snapshot_to_settings(
    settings: &mut PersistedSettings,
    editor: &ThemeEditorState,
) -> Option<String> {
    let name = editor.name.trim().to_string();
    if name.is_empty() {
        return None;
    }
    let theme_id = editor.edit_theme_id.clone().unwrap_or_else(|| {
        format!(
            "{}{}",
            CUSTOM_THEME_PREFIX,
            slugify_custom_theme_name(&name)
        )
    });
    let terminal = editor_terminal_theme(&editor.terminal_colors);
    let ui = editor_ui_colors(&editor.ui_colors);
    let mut value = custom_theme_json(&name, terminal, ui);
    value["background"] = serde_json::to_value(&editor.background).ok()?;
    settings.custom_themes.insert(theme_id.clone(), value);
    editor
        .target
        .apply_for_scheme(settings, editor.system_dark, theme_id);
    settings
        .terminal
        .set_background_for_scheme(editor.system_dark, editor.background.clone());
    Some(name)
}

pub fn delete_custom_theme_from_settings(
    settings: &mut PersistedSettings,
    theme_id: &str,
    fallback_theme_id: &str,
) {
    settings.custom_themes.remove(theme_id);
    let defaults = SystemThemeSettings::default();
    for target in [ThemeTarget::Application, ThemeTarget::Terminal] {
        if target.selected_id(settings) == theme_id {
            target.apply(
                settings,
                valid_builtin_theme_id(fallback_theme_id)
                    .unwrap_or("azurite")
                    .to_string(),
            );
        }
        let system = target.system_themes_mut(settings);
        if system.light == theme_id {
            system.light = defaults.light.clone();
        }
        if system.dark == theme_id {
            system.dark = defaults.dark.clone();
        }
    }
}

fn valid_builtin_theme_id(id: &str) -> Option<&str> {
    // Keep custom theme editor fallback policy with theme metadata instead of
    // duplicating the same built-in existence check in the GPUI app.
    BUILT_IN_THEMES
        .iter()
        .any(|theme| theme.id == id)
        .then_some(id)
}

pub fn is_custom_theme_id(id: &str) -> bool {
    id.starts_with(CUSTOM_THEME_PREFIX)
}

pub fn custom_theme_display_name(settings: &PersistedSettings, id: &str) -> String {
    custom_theme_name(settings, id).unwrap_or_else(|| theme_display_name(id))
}

pub fn theme_tokens_from_settings(settings: &PersistedSettings) -> ThemeTokens {
    theme_tokens_for_system(settings, false)
}

pub fn theme_tokens_for_system(settings: &PersistedSettings, dark: bool) -> ThemeTokens {
    let application_id = ThemeTarget::Application.resolved_id(settings, dark);
    let terminal_id = ThemeTarget::Terminal.resolved_id(settings, dark);
    let mut tokens = ThemeTokens::from_builtin(theme_by_id(application_id));
    tokens.ui = theme_ui_colors(settings, application_id);
    tokens.terminal = settings
        .custom_themes
        .get(terminal_id)
        .and_then(|theme| theme.get("terminalColors"))
        .and_then(terminal_theme_from_value)
        .unwrap_or_else(|| theme_by_id(terminal_id).terminal);
    // Mixed palettes need separate surface and terminal contrast profiles.
    tokens.refresh_palette_metrics();
    tokens.shell_style = match settings.appearance.ui_style {
        oxideterm_settings::UiStyle::Classic => oxideterm_theme::UiShellStyle::Classic,
        oxideterm_settings::UiStyle::Modern => oxideterm_theme::UiShellStyle::Modern,
    };
    if let Some(surface_opacity) = settings.resolved_background(dark).surface_opacity {
        tokens.apply_surface_opacity(surface_opacity);
    }
    tokens
}

pub fn theme_ui_colors(settings: &PersistedSettings, id: &str) -> AppUiColors {
    settings
        .custom_themes
        .get(id)
        .and_then(|theme| theme.get("uiColors"))
        .and_then(app_ui_colors_from_value)
        .unwrap_or_else(|| ThemeTokens::from_builtin(theme_by_id(id)).ui)
}

pub fn custom_theme_terminal_and_ui(
    settings: &PersistedSettings,
    id: &str,
) -> Option<(TerminalTheme, AppUiColors)> {
    if !is_custom_theme_id(id) {
        return None;
    }
    let value = settings.custom_themes.get(id)?;
    let terminal_value = value.get("terminalColors")?;
    let ui_value = value.get("uiColors")?;
    Some((
        terminal_theme_from_value(terminal_value)?,
        app_ui_colors_from_value(ui_value)?,
    ))
}

pub fn terminal_theme_from_value(value: &serde_json::Value) -> Option<TerminalTheme> {
    Some(TerminalTheme {
        background: color_value(value, "background")?,
        foreground: color_value(value, "foreground")?,
        cursor: color_value(value, "cursor")?,
        selection_background: leak_static_hex(color_string_value(value, "selectionBackground")?),
        black: color_value(value, "black")?,
        red: color_value(value, "red")?,
        green: color_value(value, "green")?,
        yellow: color_value(value, "yellow")?,
        blue: color_value(value, "blue")?,
        magenta: color_value(value, "magenta")?,
        cyan: color_value(value, "cyan")?,
        white: color_value(value, "white")?,
        bright_black: color_value(value, "brightBlack")?,
        bright_red: color_value(value, "brightRed")?,
        bright_green: color_value(value, "brightGreen")?,
        bright_yellow: color_value(value, "brightYellow")?,
        bright_blue: color_value(value, "brightBlue")?,
        bright_magenta: color_value(value, "brightMagenta")?,
        bright_cyan: color_value(value, "brightCyan")?,
        bright_white: color_value(value, "brightWhite")?,
    })
}

pub fn app_ui_colors_from_value(value: &serde_json::Value) -> Option<AppUiColors> {
    Some(AppUiColors {
        bg: color_value(value, "bg")?,
        bg_panel: color_value(value, "bgPanel")?,
        bg_card: color_value(value, "bgCard")?,
        bg_hover: color_value(value, "bgHover")?,
        bg_active: color_value(value, "bgActive")?,
        bg_secondary: color_value(value, "bgSecondary")?,
        bg_elevated: color_value(value, "bgElevated")?,
        bg_sunken: color_value(value, "bgSunken")?,
        text: color_value(value, "text")?,
        text_muted: color_value(value, "textMuted")?,
        text_secondary: color_value(value, "textSecondary")?,
        text_heading: color_value(value, "textHeading")
            .or_else(|| color_value(value, "text"))
            .unwrap_or(0xdbeafe),
        border: color_value(value, "border")?,
        border_strong: color_value(value, "borderStrong")?,
        divider: color_value(value, "divider")?,
        accent: color_value(value, "accent")?,
        accent_hover: color_value(value, "accentHover")?,
        accent_text: color_value(value, "accentText")?,
        accent_secondary: color_value(value, "accentSecondary")?,
        success: color_value(value, "success")?,
        warning: color_value(value, "warning")?,
        error: color_value(value, "error")?,
        info: color_value(value, "info")?,
    })
}

pub fn parse_color_hex(value: &str) -> Option<u32> {
    let trimmed = value.trim();
    if let Some(hex) = trimmed.strip_prefix('#') {
        return match hex.len() {
            3 => {
                let mut expanded = String::with_capacity(6);
                for ch in hex.chars() {
                    expanded.push(ch);
                    expanded.push(ch);
                }
                u32::from_str_radix(&expanded, 16).ok()
            }
            6 => u32::from_str_radix(hex, 16).ok(),
            8 => u32::from_str_radix(hex.get(..6)?, 16).ok(),
            _ => None,
        };
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("rgb(") || lower.starts_with("rgba(") {
        let start = trimmed.find('(')?;
        let end = trimmed.rfind(')')?;
        let mut parts = trimmed[start + 1..end]
            .split(',')
            .map(|part| part.trim().parse::<f32>().ok());
        let red = parts.next()??.round().clamp(0.0, 255.0) as u32;
        let green = parts.next()??.round().clamp(0.0, 255.0) as u32;
        let blue = parts.next()??.round().clamp(0.0, 255.0) as u32;
        return Some((red << 16) | (green << 8) | blue);
    }

    None
}

/// Parses the strict six-digit color form used by editable color fields.
pub fn parse_rgb24_hex(value: &str) -> Option<u32> {
    let hex = value.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}

pub fn format_hex_color(color: u32) -> String {
    format!("#{:06x}", color & 0x00ff_ffff)
}

pub fn terminal_theme_to_colors(theme: TerminalTheme) -> Vec<String> {
    vec![
        format_hex_color(theme.background),
        format_hex_color(theme.foreground),
        format_hex_color(theme.cursor),
        theme.selection_background.to_string(),
        format_hex_color(theme.black),
        format_hex_color(theme.red),
        format_hex_color(theme.green),
        format_hex_color(theme.yellow),
        format_hex_color(theme.blue),
        format_hex_color(theme.magenta),
        format_hex_color(theme.cyan),
        format_hex_color(theme.white),
        format_hex_color(theme.bright_black),
        format_hex_color(theme.bright_red),
        format_hex_color(theme.bright_green),
        format_hex_color(theme.bright_yellow),
        format_hex_color(theme.bright_blue),
        format_hex_color(theme.bright_magenta),
        format_hex_color(theme.bright_cyan),
        format_hex_color(theme.bright_white),
    ]
}

pub fn app_ui_colors_to_colors(ui: AppUiColors) -> Vec<String> {
    vec![
        format_hex_color(ui.bg),
        format_hex_color(ui.bg_panel),
        format_hex_color(ui.bg_card),
        format_hex_color(ui.bg_hover),
        format_hex_color(ui.bg_active),
        format_hex_color(ui.bg_secondary),
        format_hex_color(ui.bg_elevated),
        format_hex_color(ui.bg_sunken),
        format_hex_color(ui.text),
        format_hex_color(ui.text_muted),
        format_hex_color(ui.text_secondary),
        format_hex_color(ui.text_heading),
        format_hex_color(ui.border),
        format_hex_color(ui.border_strong),
        format_hex_color(ui.divider),
        format_hex_color(ui.accent),
        format_hex_color(ui.accent_hover),
        format_hex_color(ui.accent_text),
        format_hex_color(ui.accent_secondary),
        format_hex_color(ui.success),
        format_hex_color(ui.warning),
        format_hex_color(ui.error),
        format_hex_color(ui.info),
    ]
}

pub fn editor_terminal_theme(colors: &[String]) -> TerminalTheme {
    let fallback = theme_by_id("azurite").terminal;
    let color = |index: usize, fallback: u32| {
        colors
            .get(index)
            .and_then(|value| parse_color_hex(value))
            .unwrap_or(fallback)
    };
    TerminalTheme {
        background: color(0, fallback.background),
        foreground: color(1, fallback.foreground),
        cursor: color(2, fallback.cursor),
        selection_background: leak_static_hex(
            colors
                .get(3)
                .filter(|value| parse_color_hex(value).is_some())
                .map(|value| value.trim().to_string())
                .unwrap_or_else(|| fallback.selection_background.to_string()),
        ),
        black: color(4, fallback.black),
        red: color(5, fallback.red),
        green: color(6, fallback.green),
        yellow: color(7, fallback.yellow),
        blue: color(8, fallback.blue),
        magenta: color(9, fallback.magenta),
        cyan: color(10, fallback.cyan),
        white: color(11, fallback.white),
        bright_black: color(12, fallback.bright_black),
        bright_red: color(13, fallback.bright_red),
        bright_green: color(14, fallback.bright_green),
        bright_yellow: color(15, fallback.bright_yellow),
        bright_blue: color(16, fallback.bright_blue),
        bright_magenta: color(17, fallback.bright_magenta),
        bright_cyan: color(18, fallback.bright_cyan),
        bright_white: color(19, fallback.bright_white),
    }
}

pub fn editor_ui_colors(colors: &[String]) -> AppUiColors {
    // Invalid editor fields fall back to the visible built-in Azurite palette,
    // including its explicit UI overrides rather than a mechanical derivation.
    let fallback = ThemeTokens::from_builtin(theme_by_id("azurite")).ui;
    let color = |index: usize, fallback: u32| {
        colors
            .get(index)
            .and_then(|value| parse_color_hex(value))
            .unwrap_or(fallback)
    };
    AppUiColors {
        bg: color(0, fallback.bg),
        bg_panel: color(1, fallback.bg_panel),
        bg_card: color(2, fallback.bg_card),
        bg_hover: color(3, fallback.bg_hover),
        bg_active: color(4, fallback.bg_active),
        bg_secondary: color(5, fallback.bg_secondary),
        bg_elevated: color(6, fallback.bg_elevated),
        bg_sunken: color(7, fallback.bg_sunken),
        text: color(8, fallback.text),
        text_muted: color(9, fallback.text_muted),
        text_secondary: color(10, fallback.text_secondary),
        text_heading: color(11, fallback.text_heading),
        border: color(12, fallback.border),
        border_strong: color(13, fallback.border_strong),
        divider: color(14, fallback.divider),
        accent: color(15, fallback.accent),
        accent_hover: color(16, fallback.accent_hover),
        accent_text: color(17, fallback.accent_text),
        accent_secondary: color(18, fallback.accent_secondary),
        success: color(19, fallback.success),
        warning: color(20, fallback.warning),
        error: color(21, fallback.error),
        info: color(22, fallback.info),
    }
}

pub fn custom_theme_json(
    name: &str,
    terminal: TerminalTheme,
    ui: AppUiColors,
) -> serde_json::Value {
    let terminal_colors = terminal_theme_to_colors(terminal);
    let ui_colors = app_ui_colors_to_colors(ui);
    serde_json::json!({
        "version": CUSTOM_THEME_IMPORT_VERSION,
        "name": name,
        "terminalColors": color_object(TERMINAL_THEME_COLOR_FIELDS, &terminal_colors),
        "uiColors": color_object(UI_THEME_COLOR_FIELDS, &ui_colors),
    })
}

pub fn import_custom_theme(
    json_string: &str,
) -> Result<(String, String, serde_json::Value), String> {
    let mut value = serde_json::from_str::<serde_json::Value>(json_string)
        .map_err(|_| "Invalid JSON".to_string())?;
    let name = value
        .get("name")
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "Invalid theme format".to_string())?
        .to_string();
    let terminal = terminal_theme_from_value(
        value
            .get("terminalColors")
            .ok_or_else(|| "Invalid theme format".to_string())?,
    )
    .ok_or_else(|| "Invalid theme colors".to_string())?;
    let ui = app_ui_colors_from_value(
        value
            .get("uiColors")
            .ok_or_else(|| "Invalid theme format".to_string())?,
    )
    .ok_or_else(|| "Invalid UI colors".to_string())?;
    value = custom_theme_json(&name, terminal, ui);
    let id = format!(
        "{}{}-{}",
        CUSTOM_THEME_PREFIX,
        slugify_import_theme_name(&name),
        current_millis()
    );
    Ok((id, name, value))
}

/// Exports a palette in the same format accepted by the custom theme importer.
pub fn export_theme(settings: &PersistedSettings, id: &str) -> Result<(String, String), String> {
    let (name, value) = if let Some(theme) = settings.custom_themes.get(id) {
        let name = custom_theme_name(settings, id)
            .filter(|name| !name.trim().is_empty())
            .ok_or("Invalid theme format")?;
        if !theme.get("terminalColors").is_some_and(|colors| {
            TERMINAL_THEME_COLOR_FIELDS
                .iter()
                .all(|field| color_value(colors, field.json_key).is_some())
        }) {
            return Err("Invalid theme colors".into());
        }
        if theme
            .get("uiColors")
            .and_then(app_ui_colors_from_value)
            .is_none()
        {
            return Err("Invalid UI colors".into());
        }
        (name, theme.clone())
    } else {
        let theme = BUILT_IN_THEMES
            .iter()
            .copied()
            .find(|theme| theme.id == id)
            .ok_or_else(|| format!("Unknown theme: {id}"))?;
        let name = theme_display_name(id);
        let value = custom_theme_json(&name, theme.terminal, ThemeTokens::from_builtin(theme).ui);
        (name, value)
    };

    let mut slug = slugify_custom_theme_name(&name);
    // Exported filenames must fit a path component and avoid Windows device names.
    slug.truncate(slug.floor_char_boundary(240));
    if matches!(slug.as_str(), "con" | "prn" | "aux" | "nul")
        || slug
            .strip_prefix("com")
            .or_else(|| slug.strip_prefix("lpt"))
            .is_some_and(|suffix| matches!(suffix.as_bytes(), [b'0'..=b'9']))
    {
        slug.insert_str(0, "theme-");
    }
    let json = serde_json::to_string_pretty(&value).map_err(|error| error.to_string())?;
    Ok((format!("{slug}.json"), json))
}

pub fn slugify_custom_theme_name(name: &str) -> String {
    let mut slug = String::new();
    let mut previous_dash = false;
    for ch in name.to_lowercase().chars() {
        let valid = ch.is_ascii_alphanumeric() || ('\u{4e00}'..='\u{9fff}').contains(&ch);
        if valid {
            slug.push(ch);
            previous_dash = false;
        } else if !previous_dash {
            slug.push('-');
            previous_dash = true;
        }
    }
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "untitled".to_string()
    } else {
        slug
    }
}

pub fn custom_theme_name(settings: &PersistedSettings, id: &str) -> Option<String> {
    settings
        .custom_themes
        .get(id)?
        .get("name")?
        .as_str()
        .map(ToOwned::to_owned)
}

fn color_value(value: &serde_json::Value, key: &str) -> Option<u32> {
    parse_color_hex(value.get(key)?.as_str()?)
}

fn color_string_value(value: &serde_json::Value, key: &str) -> Option<String> {
    let color = value.get(key)?.as_str()?.trim();
    parse_color_hex(color)?;
    // Selection colors retain alpha; normalizing to RGB makes translucent themes opaque.
    Some(color.to_string())
}

fn leak_static_hex(value: String) -> &'static str {
    Box::leak(value.into_boxed_str())
}

fn color_object(fields: &[ThemeColorField], colors: &[String]) -> serde_json::Value {
    let mut object = serde_json::Map::new();
    for (index, field) in fields.iter().enumerate() {
        object.insert(
            field.json_key.to_string(),
            serde_json::Value::String(
                colors
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| "#000000".to_string()),
            ),
        );
    }
    serde_json::Value::Object(object)
}

fn slugify_import_theme_name(name: &str) -> String {
    let slug = name
        .to_ascii_lowercase()
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    if slug.is_empty() {
        "theme".to_string()
    } else {
        slug
    }
}

pub fn theme_display_name(id: &str) -> String {
    // Preserve product capitalization and curated theme titles that title-casing
    // a persisted slug cannot express.
    if let Some(display_name) = match id {
        "github-dark" => Some("GitHub Dark"),
        "github-light" => Some("GitHub Light"),
        "shrine-vermilion" => Some("Hakurei Vermilion"),
        "nether-cherry" => Some("Perfect Blossom"),
        "moon-bamboo" => Some("Imperishable Bamboo"),
        "scarlet-mist" => Some("Scarlet Mansion"),
        "starlight-forest" => Some("Ordinary Spark"),
        "lotus-night" => Some("Ghostly Lotus"),
        "retro-future" => Some("Strange Century"),
        "celestial-deck" => Some("Celestial Magic"),
        "old-tavern" => Some("Old Adam"),
        "autumn-shrine" => Some("Faith Mountain"),
        "sunflower-garden" => Some("Flower Phantasm"),
        "cloud-pagoda" => Some("Lotus Ark"),
        "lunar-sea" => Some("Lunatic Sea"),
        "jade-mausoleum" => Some("Desire Mausoleum"),
        "four-seasons" => Some("Hidden Seasons"),
        "rainbow-cavern" => Some("Rainbow Market"),
        "brocade-capital" => Some("Brocade Wonder"),
        "inverted-castle" => Some("Shining Needle"),
        "obsidian-beast" => Some("Beast Realm"),
        "baka" => Some("Baka ⑨"),
        _ => None,
    } {
        return display_name.to_string();
    }

    id.split(['-', '_'])
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn current_millis() -> u128 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_scheme_switches_both_themes_and_background_together() {
        let mut settings = PersistedSettings::default();
        settings.appearance.theme = "github-dark".into();
        settings.terminal.theme = "monokai".into();
        settings.appearance.system_themes.light = "code-light".into();
        settings.appearance.system_themes.dark = "dracula".into();
        settings.terminal.system_themes.light = "solarized-light".into();
        settings.terminal.system_themes.dark = "tokyo-night".into();
        settings.terminal.background_image = Some("fixed.png".into());
        for (dark, image) in [(false, "day.png"), (true, "night.png")] {
            settings.terminal.set_background_for_scheme(
                Some(dark),
                oxideterm_settings::BackgroundStyle {
                    image: Some(image.into()),
                    ..Default::default()
                },
            );
        }
        for (follow, dark, ui, terminal, image) in [
            (false, false, 0x0d1117, 0x272822, "fixed.png"),
            (false, true, 0x0d1117, 0x272822, "fixed.png"),
            (true, false, 0xf8f9fb, 0xfdf6e3, "day.png"),
            (true, true, 0x282a36, 0x1a1b26, "night.png"),
        ] {
            settings.appearance.follow_system_appearance = follow;
            let tokens = theme_tokens_for_system(&settings, dark);
            assert_eq!(
                (tokens.ui.bg, tokens.terminal.background),
                (ui, terminal),
                "follow={follow} dark={dark}"
            );
            assert_eq!(
                settings.resolved_background(dark).image.as_deref(),
                Some(image)
            );
        }
        assert_eq!(settings.appearance.theme, "github-dark");
        assert_eq!(settings.terminal.theme, "monokai");

        for (ui, terminal, image) in [
            ("code-light", "solarized-light", "day.png"),
            ("dracula", "tokyo-night", "night.png"),
        ] {
            let scheme = next_appearance_scheme(&settings, true).unwrap();
            apply_appearance_mode(&mut settings, Some(scheme));
            assert_eq!(settings.appearance.theme, ui);
            assert_eq!(settings.terminal.theme, terminal);
            assert!(!settings.appearance.follow_system_appearance);
            assert_eq!(ThemeTarget::Application.resolved_id(&settings, false), ui);
            assert_eq!(ThemeTarget::Terminal.resolved_id(&settings, true), terminal);
            assert_eq!(
                settings.resolved_background(true).image.as_deref(),
                Some(image)
            );
        }
    }

    #[test]
    fn scheme_switch_uses_explicit_modes_and_preserves_unassigned_themes() {
        let mut settings = oxideterm_settings::sanitize_settings_value(serde_json::json!({
            "appearance": {"theme": "azurite"},
            "terminal": {"theme": "paper-oxide", "backgroundImage": "current.png"}
        }))
        .unwrap()
        .settings;
        assert_eq!(
            next_appearance_scheme(&settings, false),
            Err(AppearanceSchemeError::Unassigned)
        );
        assert_eq!(
            ThemeTarget::Application.resolved_id(&settings, true),
            "azurite"
        );
        assert_eq!(settings.appearance.manual_scheme, None);

        assign_current_appearance(&mut settings, AppearanceScheme::Dark, false);
        assert_eq!(
            settings.appearance.manual_scheme,
            Some(AppearanceScheme::Dark)
        );
        assert_eq!(settings.appearance.system_themes.dark, "azurite");
        assert_eq!(settings.terminal.system_themes.dark, "paper-oxide");
        assert_eq!(
            settings.resolved_background(false).image.as_deref(),
            Some("current.png")
        );

        // A user may intentionally choose dark-colored palettes for the light mode.
        settings.appearance.system_themes.light = "dracula".into();
        settings.terminal.system_themes.light = "monokai".into();
        let next = next_appearance_scheme(&settings, false).unwrap();
        assert_eq!(next, AppearanceScheme::Light);
        apply_appearance_mode(&mut settings, Some(next));
        assert_eq!(settings.to_value()["appearance"]["manualScheme"], "light");
        for system_dark in [false, true] {
            assert_eq!(
                ThemeTarget::Application.resolved_id(&settings, system_dark),
                "dracula"
            );
            assert_eq!(
                ThemeTarget::Terminal.resolved_id(&settings, system_dark),
                "monokai"
            );
            assert_eq!(
                next_appearance_scheme(&settings, system_dark),
                Ok(AppearanceScheme::Dark)
            );
        }
    }

    #[test]
    fn scheme_switch_reports_missing_and_identical_profiles_without_replacement() {
        let mut settings = PersistedSettings::default();
        settings.appearance.manual_scheme = Some(AppearanceScheme::Dark);
        settings.appearance.system_themes.dark = "azurite".into();
        settings.terminal.system_themes.light = "paper-oxide".into();
        settings.terminal.system_themes.dark = "paper-oxide".into();
        for id in ["", "custom:removed"] {
            settings.appearance.system_themes.light = id.into();
            assert_eq!(
                next_appearance_scheme(&settings, false),
                Err(AppearanceSchemeError::Unavailable(AppearanceScheme::Light))
            );
            assert_eq!(settings.appearance.system_themes.light, id);
            assert_eq!(
                settings.appearance.manual_scheme,
                Some(AppearanceScheme::Dark)
            );
        }
        settings.appearance.system_themes.light = "azurite".into();
        assert_eq!(
            next_appearance_scheme(&settings, false),
            Err(AppearanceSchemeError::Identical)
        );
        assert_eq!(settings.appearance.system_themes.light, "azurite");
        settings.terminal.set_background_for_scheme(
            Some(false),
            oxideterm_settings::BackgroundStyle {
                image: Some("day.png".into()),
                ..Default::default()
            },
        );
        assert_eq!(
            next_appearance_scheme(&settings, false),
            Ok(AppearanceScheme::Light)
        );
    }

    #[test]
    fn saving_a_dark_theme_draft_preserves_the_light_and_fixed_selections() {
        let mut settings = PersistedSettings::default();
        settings.terminal.theme = "monokai".into();
        settings.terminal.system_themes.light = "paper-oxide".into();
        settings.appearance.follow_system_appearance = true;
        let mut editor =
            theme_editor_from_settings(&settings, ThemeTarget::Terminal, None, "Night".into());
        editor.system_dark = Some(true);
        editor.background.image = Some("night.png".into());
        editor.background.opacity = 0.42;
        editor.background.alignment = oxideterm_settings::BackgroundAlignment::BottomRight;
        editor.background.pause_on_input = true;
        editor.background.parallax = true;
        editor.background.day_cycle = true;
        editor.background.camera = Some(oxideterm_settings::BackgroundCameraSettings {
            motion: oxideterm_settings::BackgroundCameraMotion::ZoomOut,
            amount: 0.75,
            speed: 0.5,
        });
        save_theme_editor_snapshot_to_settings(&mut settings, &editor).unwrap();
        assert_eq!(settings.terminal.theme, "monokai");
        assert_eq!(settings.terminal.system_themes.light, "paper-oxide");
        assert_eq!(settings.terminal.system_themes.dark, "custom:night");
        assert!(settings.appearance.follow_system_appearance);
        let background = settings.terminal.background_for_scheme(Some(true));
        assert_eq!(background.image.as_deref(), Some("night.png"));
        assert_eq!(background.opacity, 0.42);
        assert!(background.pause_on_input && background.parallax && background.day_cycle);
        let light = settings.terminal.background_for_scheme(Some(false));
        assert!(!light.pause_on_input && !light.parallax && !light.day_cycle);
        assert_eq!(light.camera, None);
        assert_eq!(
            background.camera.unwrap().motion,
            oxideterm_settings::BackgroundCameraMotion::ZoomOut
        );
        assert_eq!(
            background.alignment,
            oxideterm_settings::BackgroundAlignment::BottomRight
        );
        assert_eq!(
            settings.custom_themes["custom:night"]["background"]["image"],
            "night.png"
        );
        for key in ["pauseOnInput", "parallax", "dayCycle"] {
            assert_eq!(
                settings.custom_themes["custom:night"]["background"][key],
                true
            );
        }
        assert_eq!(
            settings.custom_themes["custom:night"]["background"]["camera"],
            serde_json::json!({"motion": "zoomOut", "amount": 0.75, "speed": 0.5})
        );
    }

    #[test]
    fn custom_theme_selection_opacity_survives_saving_and_loading() {
        for color in ["rgba(143, 98, 81, 0.20)", "#8f625133"] {
            let mut settings = PersistedSettings::default();
            settings.terminal.theme = "paper-oxide".into();
            let mut editor =
                theme_editor_from_settings(&settings, ThemeTarget::Terminal, None, "Paper".into());
            editor.terminal_colors[3] = color.into();
            save_theme_editor_snapshot_to_settings(&mut settings, &editor).unwrap();
            assert_eq!(
                settings.custom_themes["custom:paper"]["terminalColors"]["selectionBackground"],
                color
            );
            assert_eq!(
                theme_tokens_from_settings(&settings)
                    .terminal
                    .selection_background,
                color
            );
        }
    }

    #[test]
    fn parse_color_hex_accepts_hex_and_rgb_forms() {
        assert_eq!(parse_color_hex("#0f0"), Some(0x00ff00));
        assert_eq!(parse_color_hex("#112233aa"), Some(0x112233));
        assert_eq!(parse_color_hex("rgb(1, 2, 3)"), Some(0x010203));
    }

    #[test]
    fn parse_rgb24_hex_requires_exactly_six_digits() {
        assert_eq!(parse_rgb24_hex(" #112233 "), Some(0x112233));
        assert_eq!(parse_rgb24_hex("112233"), Some(0x112233));
        assert_eq!(parse_rgb24_hex("#123"), None);
        assert_eq!(parse_rgb24_hex("rgb(1, 2, 3)"), None);
    }

    #[test]
    fn custom_theme_slug_keeps_cjk_and_collapses_separators() {
        assert_eq!(slugify_custom_theme_name("My 主题!!"), "my-主题");
        assert_eq!(slugify_custom_theme_name("!!!"), "untitled");
    }

    #[test]
    fn theme_export_round_trips_custom_and_builtin_palettes() {
        let mut settings = PersistedSettings::default();
        let builtin = theme_by_id("github-dark");
        let mut custom = custom_theme_json(
            "My / 主题",
            builtin.terminal,
            ThemeTokens::from_builtin(builtin).ui,
        );
        custom["terminalColors"]["selectionBackground"] = "#11223344".into();
        custom["uiColors"]["accent"] = "#789abc".into();
        settings
            .custom_themes
            .insert("custom:my-theme".into(), custom.clone());

        for (id, filename, display_name, terminal_background, accent) in [
            (
                "custom:my-theme",
                "my-主题.json",
                "My / 主题",
                "#0d1117",
                "#789abc",
            ),
            (
                "github-dark",
                "github-dark.json",
                "GitHub Dark",
                "#0d1117",
                "#58a6ff",
            ),
        ] {
            let (suggested_filename, json) = export_theme(&settings, id).unwrap();
            assert_eq!(suggested_filename, filename);
            let (_, name, imported) = import_custom_theme(&json).unwrap();
            assert_eq!(name, display_name);
            assert_eq!(
                imported["terminalColors"]["background"],
                terminal_background
            );
            assert_eq!(imported["uiColors"]["accent"], accent);
            if id == "custom:my-theme" {
                assert_eq!(imported, custom);
            }
        }
    }

    #[test]
    fn theme_export_rejects_unknown_ids_without_using_the_default_palette() {
        assert_eq!(
            export_theme(&PersistedSettings::default(), "unknown").unwrap_err(),
            "Unknown theme: unknown"
        );
    }

    #[test]
    fn application_and_terminal_theme_changes_resolve_independently() {
        let mut settings = PersistedSettings::default();
        for (target, id, expected_ui, expected_terminal) in [
            (ThemeTarget::Application, "github-dark", 0x58a6ff, 0x09090b),
            (ThemeTarget::Terminal, "monokai", 0x58a6ff, 0x272822),
            (ThemeTarget::Application, "code-light", 0x007acc, 0x272822),
            (ThemeTarget::Terminal, "dracula", 0x007acc, 0x282a36),
        ] {
            target.apply(&mut settings, id.into());
            let tokens = theme_tokens_from_settings(&settings);
            assert_eq!(tokens.ui.accent, expected_ui, "{target:?} {id}");
            assert_eq!(
                tokens.terminal.background, expected_terminal,
                "{target:?} {id}"
            );
        }
        let tokens = theme_tokens_from_settings(&settings);
        assert_eq!(tokens.ui.bg, 0xf8f9fb);
        assert_eq!(tokens.metrics.window_vibrancy_tint_alpha, 0.82);
        assert_eq!(tokens.metrics.terminal_vibrancy_alpha, 0.94);

        settings.terminal.background_surface_opacity = Some(0.80);
        let overridden = theme_tokens_from_settings(&settings);
        assert!((overridden.metrics.sidebar_vibrancy_alpha - 0.80).abs() < 0.001);
        assert!(
            overridden.metrics.panel_vibrancy_alpha > overridden.metrics.sidebar_vibrancy_alpha
        );
        assert!((overridden.metrics.panel_vibrancy_alpha - 0.884).abs() < 0.001);

        settings.terminal.background_surface_opacity = Some(0.0);
        let transparent = theme_tokens_from_settings(&settings);
        assert_eq!(transparent.metrics.sidebar_vibrancy_alpha, 0.0);
        assert_eq!(transparent.metrics.panel_vibrancy_alpha, 0.0);

        settings.terminal.background_surface_opacity = Some(0.10);
        let low_opacity = theme_tokens_from_settings(&settings);
        assert!((low_opacity.metrics.sidebar_vibrancy_alpha - 0.10).abs() < 0.001);
        assert!(low_opacity.metrics.panel_vibrancy_alpha > 0.10);
        assert!(low_opacity.metrics.panel_vibrancy_alpha < 0.16);
    }

    #[test]
    fn custom_theme_editor_save_and_delete_preserve_the_other_theme_selection() {
        for target in [ThemeTarget::Application, ThemeTarget::Terminal] {
            let mut settings = PersistedSettings::default();
            settings.appearance.theme = "github-dark".into();
            settings.terminal.theme = "monokai".into();
            let mut editor = theme_editor_from_settings(&settings, target, None, "Mine".into());
            editor.terminal_colors[0] = "#102030".into();
            editor.ui_colors[0] = "#203040".into();
            assert_eq!(
                save_theme_editor_to_settings(&mut settings, editor).as_deref(),
                Some("Mine")
            );
            assert_eq!(target.selected_id(&settings), "custom:mine");
            let saved = &settings.custom_themes["custom:mine"];
            assert_eq!(saved["name"], "Mine");
            assert_eq!(saved["terminalColors"]["background"], "#102030");
            assert_eq!(saved["uiColors"]["bg"], "#203040");
            let tokens = theme_tokens_from_settings(&settings);
            match target {
                ThemeTarget::Application => {
                    assert_eq!(settings.terminal.theme, "monokai");
                    assert_eq!(tokens.ui.bg, 0x203040);
                    assert_eq!(tokens.terminal.background, 0x272822);
                }
                ThemeTarget::Terminal => {
                    assert_eq!(settings.appearance.theme, "github-dark");
                    assert_eq!(tokens.ui.bg, 0x0d1117);
                    assert_eq!(tokens.terminal.background, 0x102030);
                }
            }
            delete_custom_theme_from_settings(&mut settings, "custom:mine", "dracula");
            assert_eq!(target.selected_id(&settings), "dracula");
            assert!(!settings.custom_themes.contains_key("custom:mine"));
            match target {
                ThemeTarget::Application => assert_eq!(settings.terminal.theme, "monokai"),
                ThemeTarget::Terminal => assert_eq!(settings.appearance.theme, "github-dark"),
            }
        }
    }

    #[test]
    fn deleting_a_custom_theme_used_by_both_targets_updates_both_references() {
        let mut settings = PersistedSettings::default();
        let editor =
            theme_editor_from_settings(&settings, ThemeTarget::Application, None, "Shared".into());
        save_theme_editor_to_settings(&mut settings, editor);
        settings.terminal.theme = "custom:shared".into();
        delete_custom_theme_from_settings(&mut settings, "custom:shared", "github-dark");
        assert_eq!(settings.appearance.theme, "github-dark");
        assert_eq!(settings.terminal.theme, "github-dark");
        assert!(!settings.custom_themes.contains_key("custom:shared"));
    }
}
