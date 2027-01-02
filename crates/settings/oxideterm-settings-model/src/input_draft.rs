// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Settings input draft conversion for persisted settings.
//!
//! GPUI owns focus, caret, and IME state. This module owns the settings-domain
//! mapping between an input identity, its displayed value, and the validated
//! mutation applied to `PersistedSettings`.

use std::path::Path;

use oxideterm_settings::{
    DEFAULT_AI_TOOL_MAX_CALLS_PER_ROUND, DEFAULT_AI_TOOL_MAX_ROUNDS,
    MAX_AI_TOOL_MAX_CALLS_PER_ROUND, MAX_AI_TOOL_MAX_ROUNDS, MAX_PREVIEW_MAX_SIZE_MB,
    MAX_TERMINAL_CHARACTER_SPACING, MAX_TERMINAL_FONT_WEIGHT, MAX_TERMINAL_PADDING,
    MIN_AI_TOOL_MAX_CALLS_PER_ROUND, MIN_AI_TOOL_MAX_ROUNDS, MIN_PREVIEW_MAX_SIZE_MB,
    MIN_TERMINAL_CHARACTER_SPACING, MIN_TERMINAL_FONT_WEIGHT, MIN_TERMINAL_LINE_HEIGHT,
    PersistedSettings, RECOMMENDED_FOCUS_HANDOFF_COMMANDS, SettingsUpstreamProxyAuth,
    TERMINAL_SCROLLBACK_MAX, TERMINAL_SCROLLBACK_MIN, UpdateProxyMode,
    parse_terminal_session_log_content_template, parse_terminal_session_log_directory_template,
    parse_terminal_session_log_file_name_template, reindex_highlight_rules,
};
use oxideterm_terminal_semantic::SEMANTIC_CLASSES;

use crate::{
    SettingsInput, ai_update_provider, edit_custom_semantic_scheme, format_ai_context_window_input,
    parse_ai_context_window_input, parse_focus_handoff_command_list, set_ai_user_context_window,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SettingsInputDraftApply {
    Applied,
    Invalid,
    Unhandled,
}

pub fn persisted_settings_input_value(
    settings: &PersistedSettings,
    input: SettingsInput,
) -> Option<String> {
    let value = match input {
        SettingsInput::TerminalCustomFontFamily => settings.terminal.custom_font_family.clone(),
        SettingsInput::TerminalCjkFontFamily => settings.terminal.cjk_font_family.clone(),
        SettingsInput::TerminalFontSize => settings.terminal.font_size.to_string(),
        SettingsInput::TerminalFontWeight => settings.terminal.font_weight.to_string(),
        SettingsInput::TerminalScrollback => settings.terminal.scrollback.to_string(),
        SettingsInput::CommandHistoryRetention => settings
            .terminal
            .autosuggest
            .history_retention_days
            .to_string(),
        SettingsInput::TerminalCharacterSpacing => {
            compact_decimal(settings.terminal.character_spacing)
        }
        SettingsInput::TerminalLineHeight => compact_decimal(settings.terminal.line_height),
        SettingsInput::TerminalPaddingHorizontal => {
            settings.terminal.padding_horizontal.to_string()
        }
        SettingsInput::TerminalPaddingVertical => settings.terminal.padding_vertical.to_string(),
        SettingsInput::TerminalCursorTrailColor => settings.terminal.cursor_trail.color.clone(),
        SettingsInput::TerminalCursorTrailOpacity => {
            compact_decimal(settings.terminal.cursor_trail.opacity)
        }
        SettingsInput::TerminalCursorTrailFastDecayMs => {
            settings.terminal.cursor_trail.fast_decay_ms.to_string()
        }
        SettingsInput::TerminalCursorTrailSlowDecayMs => {
            settings.terminal.cursor_trail.slow_decay_ms.to_string()
        }
        SettingsInput::TerminalCursorTrailStartThreshold => {
            settings.terminal.cursor_trail.start_threshold.to_string()
        }
        SettingsInput::IdeCustomFontFamily => settings.ide.custom_font_family.clone(),
        SettingsInput::IdeCjkFontFamily => settings.ide.cjk_font_family.clone().unwrap_or_default(),
        SettingsInput::IdeFontWeight => settings
            .ide
            .font_weight
            .map(|value| value.to_string())
            .unwrap_or_default(),
        SettingsInput::IdeFontSize => settings
            .ide
            .font_size
            .map(|value| value.to_string())
            .unwrap_or_default(),
        SettingsInput::IdeLineHeight => settings
            .ide
            .line_height
            .map(compact_decimal)
            .unwrap_or_default(),
        SettingsInput::AppearanceUiFont => settings.appearance.ui_font_family.clone(),
        SettingsInput::BackgroundMaxWidth => settings
            .terminal
            .background_max_width
            .map(|n| n.to_string())
            .unwrap_or_default(),
        SettingsInput::BackgroundMaxHeight => settings
            .terminal
            .background_max_height
            .map(|n| n.to_string())
            .unwrap_or_default(),
        SettingsInput::BackgroundMaxFps => settings
            .terminal
            .background_max_fps
            .map(|n| n.to_string())
            .unwrap_or_default(),
        SettingsInput::BackgroundEffectColor(index) => settings
            .terminal
            .background_effect
            .as_ref()
            .and_then(|effect| effect.colors)
            .and_then(|colors| colors.get(index).copied())
            .map(|color| format!("#{color:06x}"))
            .unwrap_or_default(),
        SettingsInput::BackgroundEffectMaxFps => settings
            .terminal
            .background_effect
            .as_ref()
            .and_then(|effect| effect.max_fps)
            .map(|value| value.to_string())
            .unwrap_or_default(),
        SettingsInput::LocalDefaultCwd => settings
            .local_terminal
            .default_cwd
            .clone()
            .unwrap_or_default(),
        SettingsInput::LocalShellPath(_) => return None,
        SettingsInput::LocalOhMyPoshTheme => settings
            .local_terminal
            .oh_my_posh_theme
            .clone()
            .unwrap_or_default(),
        SettingsInput::ConnectionDefaultUsername => settings.connection_defaults.username.clone(),
        SettingsInput::ConnectionDefaultPort => settings.connection_defaults.port.to_string(),
        SettingsInput::ConnectionImportTargetGroup
        | SettingsInput::ConnectionImportMasterPassword
        | SettingsInput::ConnectionImportAiText
        | SettingsInput::ConnectionImportAiDocUrl
        | SettingsInput::ConnectionImportAiDocText
        | SettingsInput::KnownHostsSearch => {
            return None;
        }
        SettingsInput::NetworkProxyHost => settings
            .network
            .upstream_proxy
            .as_ref()
            .map(|proxy| proxy.host.clone())
            .unwrap_or_default(),
        SettingsInput::NetworkProxyPort => settings
            .network
            .upstream_proxy
            .as_ref()
            .map(|proxy| proxy.port.to_string())
            .unwrap_or_else(|| "1080".to_string()),
        SettingsInput::NetworkProxyNoProxy => settings
            .network
            .upstream_proxy
            .as_ref()
            .map(|proxy| proxy.no_proxy.clone())
            .unwrap_or_default(),
        SettingsInput::NetworkProxyUsername => settings
            .network
            .upstream_proxy
            .as_ref()
            .and_then(|proxy| match &proxy.auth {
                SettingsUpstreamProxyAuth::Password { username, .. } => Some(username.clone()),
                SettingsUpstreamProxyAuth::None => None,
            })
            .unwrap_or_default(),
        SettingsInput::NetworkProxyPassword => String::new(),
        SettingsInput::NetworkProxyTestHost
        | SettingsInput::NetworkProxyTestPort
        | SettingsInput::PublicMcpPort
        | SettingsInput::PublicMcpNewName
        | SettingsInput::PublicMcpEditName => return None,
        SettingsInput::UpdateProxyHost => settings.general.update_proxy.host.clone(),
        SettingsInput::UpdateProxyPort => settings.general.update_proxy.port.to_string(),
        SettingsInput::UpdateProxyNoProxy => settings.general.update_proxy.no_proxy.clone(),
        SettingsInput::SftpSpeedLimitKbps => settings.sftp.speed_limit_kbps.to_string(),
        SettingsInput::SftpPreviewMaxSizeMb => settings.sftp.preview_max_size_mb.to_string(),
        SettingsInput::LocalPreviewMaxSizeMb => settings.sftp.local_preview_max_size_mb.to_string(),
        SettingsInput::InBandTransferMaxChunkBytes => settings
            .terminal
            .in_band_transfer
            .max_chunk_bytes
            .to_string(),
        SettingsInput::InBandTransferMaxFileCount => settings
            .terminal
            .in_band_transfer
            .max_file_count
            .to_string(),
        SettingsInput::InBandTransferMaxTotalBytes => settings
            .terminal
            .in_band_transfer
            .max_total_bytes
            .to_string(),
        SettingsInput::TerminalSessionLogRetentionDays => {
            settings.terminal.session_log.retention_days.to_string()
        }
        SettingsInput::TerminalSessionLogMaxFileSizeMib => {
            settings.terminal.session_log.max_file_size_mib.to_string()
        }
        SettingsInput::TerminalSessionLogDirectory => settings
            .terminal
            .session_log
            .directory
            .clone()
            .unwrap_or_default(),
        SettingsInput::TerminalSessionLogDirectoryTemplate => {
            settings.terminal.session_log.directory_template.clone()
        }
        SettingsInput::TerminalSessionLogFileNameTemplate => {
            settings.terminal.session_log.file_name_template.clone()
        }
        SettingsInput::TerminalSessionLogContentTemplate => {
            settings.terminal.session_log.content_template.clone()
        }
        SettingsInput::TerminalCommandBarFocusHandoff => settings
            .terminal
            .command_bar
            .focus_handoff_commands
            .iter()
            .filter(|command| !RECOMMENDED_FOCUS_HANDOFF_COMMANDS.contains(&command.as_str()))
            .cloned()
            .collect::<Vec<_>>()
            .join(", "),
        SettingsInput::SemanticSchemeName => settings
            .terminal
            .active_custom_semantic_scheme()
            .map(|scheme| scheme.name.clone())
            .unwrap_or_default(),
        SettingsInput::SemanticSchemeRulePattern(index) => settings
            .terminal
            .active_custom_semantic_scheme()
            .and_then(|scheme| scheme.rules.get(index))
            .map(|rule| rule.pattern.clone())
            .unwrap_or_default(),
        SettingsInput::SemanticSchemeRuleCapture(index) => settings
            .terminal
            .active_custom_semantic_scheme()
            .and_then(|scheme| scheme.rules.get(index))
            .map(|rule| rule.capture.to_string())
            .unwrap_or_default(),
        SettingsInput::SemanticSchemeColor(index) => SEMANTIC_CLASSES
            .get(index)
            .and_then(|class| {
                settings
                    .terminal
                    .active_custom_semantic_scheme()?
                    .colors
                    .get(class)
                    .cloned()
            })
            .unwrap_or_default(),
        SettingsInput::HighlightRuleSetName => settings
            .terminal
            .default_highlight_rule_set
            .as_deref()
            .and_then(|id| settings.terminal.highlight_rule_set(id))
            .map(|rule_set| rule_set.name.clone())
            .unwrap_or_default(),
        SettingsInput::HighlightLabel(index) => settings
            .terminal
            .effective_highlight_rules()
            .get(index)
            .map(|rule| rule.label.clone())
            .unwrap_or_default(),
        SettingsInput::HighlightPattern(index) => settings
            .terminal
            .effective_highlight_rules()
            .get(index)
            .map(|rule| rule.pattern.clone())
            .unwrap_or_default(),
        SettingsInput::HighlightForeground(index) => settings
            .terminal
            .effective_highlight_rules()
            .get(index)
            .and_then(|rule| rule.foreground.clone())
            .unwrap_or_default(),
        SettingsInput::HighlightBackground(index) => settings
            .terminal
            .effective_highlight_rules()
            .get(index)
            .and_then(|rule| rule.background.clone())
            .unwrap_or_default(),
        SettingsInput::AiProviderName(index) => settings
            .ai
            .providers
            .get(index)
            .and_then(|provider| provider.get("name")?.as_str())
            .map(str::to_owned)
            .unwrap_or_default(),
        SettingsInput::AiProviderBaseUrl(index) => settings
            .ai
            .providers
            .get(index)
            .and_then(|provider| provider.get("baseUrl")?.as_str())
            .map(str::to_owned)
            .unwrap_or_default(),
        SettingsInput::AiProxyHost(index) => settings
            .ai
            .providers
            .get(index)
            .map(|p| oxideterm_ai::provider_proxy::ProviderProxy::read(p).host)
            .unwrap_or_default(),
        SettingsInput::AiProxyPort(index) => settings
            .ai
            .providers
            .get(index)
            .map(|p| oxideterm_ai::provider_proxy::ProviderProxy::read(p).port)
            .unwrap_or_default(),
        SettingsInput::AiProxyUsername(index) => settings
            .ai
            .providers
            .get(index)
            .map(|p| oxideterm_ai::provider_proxy::ProviderProxy::read(p).username)
            .unwrap_or_default(),
        SettingsInput::AiProxyNoProxy(index) => settings
            .ai
            .providers
            .get(index)
            .map(|p| oxideterm_ai::provider_proxy::ProviderProxy::read(p).no_proxy)
            .unwrap_or_default(),
        SettingsInput::AiProxyPassword(_) | SettingsInput::AiProviderNewModel(_) => String::new(),
        SettingsInput::AiProviderApiKey(_)
        | SettingsInput::AiProviderNewHeaderKey(_)
        | SettingsInput::AiProviderNewHeaderValue(_) => String::new(),
        SettingsInput::AiAcpAgentDisplayName(index) => settings
            .ai
            .acp_agents
            .get(index)
            .map(|agent| agent.display_name.clone())
            .unwrap_or_default(),
        SettingsInput::AiAcpAgentCommand(index) => settings
            .ai
            .acp_agents
            .get(index)
            .map(|agent| agent.command.clone())
            .unwrap_or_default(),
        SettingsInput::AiAcpAgentCwd(index) => settings
            .ai
            .acp_agents
            .get(index)
            .and_then(|agent| agent.cwd.clone())
            .unwrap_or_default(),
        SettingsInput::AiAcpAgentArgs(index) => settings
            .ai
            .acp_agents
            .get(index)
            .map(|agent| agent.args.join("\n"))
            .unwrap_or_default(),
        SettingsInput::AiAcpAgentEnv(index) => settings
            .ai
            .acp_agents
            .get(index)
            .map(|agent| {
                agent
                    .env
                    .iter()
                    .map(|(key, value)| format!("{key}={value}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default(),
        SettingsInput::AiSystemPrompt => settings.ai.custom_system_prompt.clone(),
        SettingsInput::AiMemoryContent => settings.ai.memory.content.clone(),
        SettingsInput::AiToolUseMaxRounds => settings
            .ai
            .tool_use
            .max_rounds
            .unwrap_or(DEFAULT_AI_TOOL_MAX_ROUNDS)
            .to_string(),
        SettingsInput::AiToolUseMaxCallsPerRound => settings
            .ai
            .tool_use
            .max_calls_per_round
            .unwrap_or(DEFAULT_AI_TOOL_MAX_CALLS_PER_ROUND)
            .to_string(),
        SettingsInput::AiModelContextWindow(provider_index, model_index) => {
            provider_model(settings, provider_index, model_index)
                .and_then(|(provider_id, model)| {
                    settings
                        .ai
                        .user_context_windows
                        .get(&provider_id)
                        .and_then(|windows| windows.get(&model))
                        .and_then(serde_json::Value::as_i64)
                })
                .map(format_ai_context_window_input)
                .unwrap_or_default()
        }
        SettingsInput::AiEmbeddingModel => settings
            .ai
            .embedding_config
            .as_ref()
            .and_then(|config| config.get("model"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string(),
        _ => return None,
    };
    Some(value)
}

pub fn apply_background_input_draft(
    style: &mut oxideterm_settings::BackgroundStyle,
    input: SettingsInput,
    draft: &str,
) -> SettingsInputDraftApply {
    match input {
        SettingsInput::BackgroundEffectColor(index) => {
            if index >= 2 {
                return SettingsInputDraftApply::Invalid;
            }
            let color = if draft.trim().is_empty() {
                None
            } else {
                let Some(color) = crate::parse_rgb24_hex(draft) else {
                    return SettingsInputDraftApply::Invalid;
                };
                Some(color)
            };
            let effect = style.effect.get_or_insert_with(Default::default);
            if let Some(color) = color {
                let colors = effect.colors.get_or_insert([0x6fa8dc, 0x75c9bb]);
                colors[index] = color;
            } else {
                effect.colors = None;
            }
            SettingsInputDraftApply::Applied
        }
        SettingsInput::BackgroundMaxWidth
        | SettingsInput::BackgroundMaxHeight
        | SettingsInput::BackgroundMaxFps
        | SettingsInput::BackgroundEffectMaxFps => {
            let max = match input {
                SettingsInput::BackgroundMaxFps => 240,
                SettingsInput::BackgroundEffectMaxFps => 30,
                _ => 8192,
            };
            let value = if draft.trim().is_empty() {
                None
            } else {
                let Ok(value) = draft.trim().parse::<u32>() else {
                    return SettingsInputDraftApply::Invalid;
                };
                if !(1..=max).contains(&value) {
                    return SettingsInputDraftApply::Invalid;
                }
                Some(value)
            };
            match input {
                SettingsInput::BackgroundMaxWidth => style.max_width = value,
                SettingsInput::BackgroundMaxHeight => style.max_height = value,
                SettingsInput::BackgroundEffectMaxFps => {
                    style.effect.get_or_insert_with(Default::default).max_fps = value;
                }
                _ => style.max_fps = value,
            }
            SettingsInputDraftApply::Applied
        }
        _ => SettingsInputDraftApply::Unhandled,
    }
}

pub fn apply_persisted_settings_input_draft(
    settings: &mut PersistedSettings,
    input: SettingsInput,
    draft: &str,
) -> SettingsInputDraftApply {
    match input {
        input if input.is_background() => {
            let mut style = settings.terminal.background_style();
            let result = apply_background_input_draft(&mut style, input, draft);
            if matches!(result, SettingsInputDraftApply::Applied) {
                settings.terminal.apply_background_style(style);
            }
            result
        }
        SettingsInput::TerminalCustomFontFamily => {
            settings.terminal.custom_font_family = draft.trim().to_string();
            SettingsInputDraftApply::Applied
        }
        SettingsInput::TerminalCjkFontFamily => {
            settings.terminal.cjk_font_family = draft.trim().to_string();
            SettingsInputDraftApply::Applied
        }
        SettingsInput::TerminalFontSize => parse_i64(draft)
            .map(|value| settings.terminal.font_size = value.clamp(8, 32))
            .into(),
        SettingsInput::TerminalFontWeight => parse_i64(draft)
            .map(|value| {
                settings.terminal.font_weight =
                    value.clamp(MIN_TERMINAL_FONT_WEIGHT, MAX_TERMINAL_FONT_WEIGHT)
            })
            .into(),
        SettingsInput::TerminalScrollback => parse_i64(draft)
            .map(|value| {
                settings.terminal.scrollback =
                    value.clamp(TERMINAL_SCROLLBACK_MIN, TERMINAL_SCROLLBACK_MAX)
            })
            .into(),
        SettingsInput::CommandHistoryRetention => parse_i64(draft)
            .map(|value| {
                settings.terminal.autosuggest.history_retention_days =
                    value.clamp(0, u32::MAX as i64) as u32
            })
            .into(),
        SettingsInput::TerminalCharacterSpacing => parse_f64(draft)
            .map(|value| {
                settings.terminal.character_spacing = value.clamp(
                    MIN_TERMINAL_CHARACTER_SPACING,
                    MAX_TERMINAL_CHARACTER_SPACING,
                )
            })
            .into(),
        SettingsInput::TerminalLineHeight => parse_f64(draft)
            .map(|value| settings.terminal.line_height = value.clamp(MIN_TERMINAL_LINE_HEIGHT, 2.0))
            .into(),
        SettingsInput::TerminalPaddingHorizontal => parse_i64(draft)
            .map(|value| {
                settings.terminal.padding_horizontal = value.clamp(0, MAX_TERMINAL_PADDING)
            })
            .into(),
        SettingsInput::TerminalPaddingVertical => parse_i64(draft)
            .map(|value| settings.terminal.padding_vertical = value.clamp(0, MAX_TERMINAL_PADDING))
            .into(),
        SettingsInput::TerminalCursorTrailColor => {
            if let Some(normalized) = oxideterm_settings::normalize_cursor_trail_color(draft) {
                settings.terminal.cursor_trail.color = normalized;
                SettingsInputDraftApply::Applied
            } else {
                SettingsInputDraftApply::Invalid
            }
        }
        SettingsInput::TerminalCursorTrailOpacity => parse_f64(draft)
            .map(|value| {
                settings.terminal.cursor_trail.opacity = value.clamp(
                    oxideterm_settings::MIN_CURSOR_TRAIL_OPACITY,
                    oxideterm_settings::MAX_CURSOR_TRAIL_OPACITY,
                );
            })
            .into(),
        SettingsInput::TerminalCursorTrailFastDecayMs => parse_i64(draft)
            .map(|value| {
                let fast = value.clamp(
                    oxideterm_settings::MIN_CURSOR_TRAIL_DECAY_MS,
                    oxideterm_settings::MAX_CURSOR_TRAIL_DECAY_MS,
                );
                settings.terminal.cursor_trail.fast_decay_ms = fast;
                if settings.terminal.cursor_trail.slow_decay_ms < fast {
                    settings.terminal.cursor_trail.slow_decay_ms = fast;
                }
            })
            .into(),
        SettingsInput::TerminalCursorTrailSlowDecayMs => parse_i64(draft)
            .map(|value| {
                let min_slow = settings
                    .terminal
                    .cursor_trail
                    .fast_decay_ms
                    .max(oxideterm_settings::MIN_CURSOR_TRAIL_DECAY_MS);
                settings.terminal.cursor_trail.slow_decay_ms =
                    value.clamp(min_slow, oxideterm_settings::MAX_CURSOR_TRAIL_DECAY_MS);
            })
            .into(),
        SettingsInput::TerminalCursorTrailStartThreshold => parse_i64(draft)
            .map(|value| {
                settings.terminal.cursor_trail.start_threshold =
                    value.clamp(0, oxideterm_settings::MAX_CURSOR_TRAIL_START_THRESHOLD);
            })
            .into(),
        SettingsInput::IdeCustomFontFamily => {
            settings.ide.custom_font_family = draft.trim().to_string();
            SettingsInputDraftApply::Applied
        }
        SettingsInput::IdeCjkFontFamily => {
            settings.ide.cjk_font_family = Some(draft.trim().to_string());
            SettingsInputDraftApply::Applied
        }
        SettingsInput::IdeFontWeight => {
            if draft.trim().is_empty() {
                settings.ide.font_weight = None;
                SettingsInputDraftApply::Applied
            } else {
                parse_i64(draft)
                    .map(|value| settings.ide.font_weight = Some(value.clamp(100, 900)))
                    .into()
            }
        }
        SettingsInput::IdeFontSize => {
            let value = draft.trim();
            if value.is_empty() {
                settings.ide.font_size = None;
                SettingsInputDraftApply::Applied
            } else {
                parse_i64(value)
                    .map(|value| settings.ide.font_size = Some(value.clamp(8, 32)))
                    .into()
            }
        }
        SettingsInput::IdeLineHeight => {
            let value = draft.trim();
            if value.is_empty() {
                settings.ide.line_height = None;
                SettingsInputDraftApply::Applied
            } else {
                parse_f64(value)
                    .map(|value| settings.ide.line_height = Some(value.clamp(0.8, 3.0)))
                    .into()
            }
        }
        SettingsInput::AppearanceUiFont => {
            settings.appearance.ui_font_family = draft.trim().to_string();
            SettingsInputDraftApply::Applied
        }
        SettingsInput::LocalDefaultCwd => {
            settings.local_terminal.default_cwd = non_empty_trimmed(draft);
            SettingsInputDraftApply::Applied
        }
        SettingsInput::LocalShellPath(_) => SettingsInputDraftApply::Unhandled,
        SettingsInput::LocalOhMyPoshTheme => {
            settings.local_terminal.oh_my_posh_theme = non_empty_trimmed(draft);
            SettingsInputDraftApply::Applied
        }
        SettingsInput::ConnectionDefaultUsername => {
            settings.connection_defaults.username = draft.trim().to_string();
            SettingsInputDraftApply::Applied
        }
        SettingsInput::ConnectionDefaultPort => parse_i64(draft)
            .map(|value| settings.connection_defaults.port = value.clamp(1, 65_535))
            .into(),
        SettingsInput::ConnectionImportTargetGroup
        | SettingsInput::ConnectionImportMasterPassword
        | SettingsInput::ConnectionImportAiText
        | SettingsInput::ConnectionImportAiDocUrl
        | SettingsInput::ConnectionImportAiDocText
        | SettingsInput::KnownHostsSearch => SettingsInputDraftApply::Unhandled,
        SettingsInput::NetworkProxyHost => {
            edit_upstream_proxy(settings, |proxy| proxy.host = draft.trim().to_string())
        }
        SettingsInput::NetworkProxyPort => parse_i64(draft)
            .map(|value| {
                edit_upstream_proxy(settings, |proxy| proxy.port = value.clamp(1, 65_535) as u16);
            })
            .into(),
        SettingsInput::NetworkProxyNoProxy => {
            edit_upstream_proxy(settings, |proxy| proxy.no_proxy = draft.trim().to_string())
        }
        SettingsInput::NetworkProxyUsername => edit_upstream_proxy(settings, |proxy| {
            proxy.auth = SettingsUpstreamProxyAuth::Password {
                username: draft.trim().to_string(),
                keychain_id: match &proxy.auth {
                    SettingsUpstreamProxyAuth::Password { keychain_id, .. } => keychain_id.clone(),
                    SettingsUpstreamProxyAuth::None => None,
                },
            };
        }),
        SettingsInput::NetworkProxyPassword => SettingsInputDraftApply::Unhandled,
        SettingsInput::NetworkProxyTestHost
        | SettingsInput::NetworkProxyTestPort
        | SettingsInput::PublicMcpPort
        | SettingsInput::PublicMcpNewName
        | SettingsInput::PublicMcpEditName => SettingsInputDraftApply::Unhandled,
        SettingsInput::UpdateProxyHost => {
            settings.general.update_proxy.host = draft.trim().to_string();
            SettingsInputDraftApply::Applied
        }
        SettingsInput::UpdateProxyPort => parse_i64(draft)
            .map(|value| {
                settings.general.update_proxy.port = value.clamp(1, 65_535) as u16;
                settings.general.update_proxy.mode = UpdateProxyMode::Custom;
            })
            .into(),
        SettingsInput::UpdateProxyNoProxy => {
            settings.general.update_proxy.no_proxy = draft.trim().to_string();
            SettingsInputDraftApply::Applied
        }
        SettingsInput::SftpSpeedLimitKbps => parse_i64(draft)
            .map(|value| settings.sftp.speed_limit_kbps = value.max(0))
            .into(),
        SettingsInput::SftpPreviewMaxSizeMb => parse_i64(draft)
            .map(|value| {
                settings.sftp.preview_max_size_mb =
                    value.clamp(MIN_PREVIEW_MAX_SIZE_MB, MAX_PREVIEW_MAX_SIZE_MB)
            })
            .into(),
        SettingsInput::LocalPreviewMaxSizeMb => parse_i64(draft)
            .map(|value| {
                settings.sftp.local_preview_max_size_mb =
                    value.clamp(MIN_PREVIEW_MAX_SIZE_MB, MAX_PREVIEW_MAX_SIZE_MB)
            })
            .into(),
        SettingsInput::InBandTransferMaxChunkBytes => parse_i64(draft)
            .map(|value| settings.terminal.in_band_transfer.max_chunk_bytes = value.max(1024))
            .into(),
        SettingsInput::InBandTransferMaxFileCount => parse_i64(draft)
            .map(|value| settings.terminal.in_band_transfer.max_file_count = value.max(1))
            .into(),
        SettingsInput::InBandTransferMaxTotalBytes => parse_i64(draft)
            .map(|value| settings.terminal.in_band_transfer.max_total_bytes = value.max(1024))
            .into(),
        SettingsInput::TerminalSessionLogRetentionDays => parse_i64(draft)
            .map(|value| settings.terminal.session_log.retention_days = value.clamp(0, 3650))
            .into(),
        SettingsInput::TerminalSessionLogMaxFileSizeMib => parse_i64(draft)
            .map(|value| settings.terminal.session_log.max_file_size_mib = value.clamp(0, 4096))
            .into(),
        SettingsInput::TerminalSessionLogDirectory => {
            let directory = draft.trim();
            if directory.is_empty() {
                settings.terminal.session_log.directory = None;
                settings.terminal.session_log.directory_cleanup_safe = true;
                SettingsInputDraftApply::Applied
            } else if Path::new(directory).is_absolute() {
                if settings.terminal.session_log.directory.as_deref() != Some(directory) {
                    settings.terminal.session_log.directory_cleanup_safe = false;
                }
                settings.terminal.session_log.directory = Some(directory.to_string());
                SettingsInputDraftApply::Applied
            } else {
                SettingsInputDraftApply::Invalid
            }
        }
        SettingsInput::TerminalSessionLogDirectoryTemplate => {
            if parse_terminal_session_log_directory_template(draft).is_err() {
                SettingsInputDraftApply::Invalid
            } else {
                settings.terminal.session_log.directory_template = draft.to_string();
                SettingsInputDraftApply::Applied
            }
        }
        SettingsInput::TerminalSessionLogFileNameTemplate => {
            if parse_terminal_session_log_file_name_template(draft).is_err() {
                SettingsInputDraftApply::Invalid
            } else {
                settings.terminal.session_log.file_name_template = draft.to_string();
                SettingsInputDraftApply::Applied
            }
        }
        SettingsInput::TerminalSessionLogContentTemplate => {
            if parse_terminal_session_log_content_template(draft).is_err() {
                SettingsInputDraftApply::Invalid
            } else {
                settings.terminal.session_log.content_template = draft.to_string();
                SettingsInputDraftApply::Applied
            }
        }
        SettingsInput::TerminalCommandBarFocusHandoff => {
            let mut commands = settings
                .terminal
                .command_bar
                .focus_handoff_commands
                .iter()
                .filter(|command| RECOMMENDED_FOCUS_HANDOFF_COMMANDS.contains(&command.as_str()))
                .cloned()
                .collect::<Vec<_>>();
            for command in parse_focus_handoff_command_list(draft) {
                if !RECOMMENDED_FOCUS_HANDOFF_COMMANDS.contains(&command.as_str()) {
                    commands.push(command);
                }
            }
            settings.terminal.command_bar.focus_handoff_commands = commands;
            SettingsInputDraftApply::Applied
        }
        SettingsInput::SemanticSchemeName => edit_custom_semantic_scheme(settings, |scheme| {
            scheme.name = draft.trim().to_string();
        })
        .map(|()| SettingsInputDraftApply::Applied)
        .unwrap_or(SettingsInputDraftApply::Invalid),
        SettingsInput::SemanticSchemeRulePattern(index) => {
            edit_custom_semantic_scheme(settings, |scheme| {
                if let Some(rule) = scheme.rules.get_mut(index) {
                    rule.pattern = draft.trim().to_string();
                }
            })
            .map(|()| SettingsInputDraftApply::Applied)
            .unwrap_or(SettingsInputDraftApply::Invalid)
        }
        SettingsInput::SemanticSchemeRuleCapture(index) => {
            let Ok(capture) = draft.trim().parse::<usize>() else {
                return SettingsInputDraftApply::Invalid;
            };
            edit_custom_semantic_scheme(settings, |scheme| {
                if let Some(rule) = scheme.rules.get_mut(index) {
                    rule.capture = capture;
                }
            })
            .map(|()| SettingsInputDraftApply::Applied)
            .unwrap_or(SettingsInputDraftApply::Invalid)
        }
        SettingsInput::SemanticSchemeColor(index) => {
            let Some(&class) = SEMANTIC_CLASSES.get(index) else {
                return SettingsInputDraftApply::Invalid;
            };
            edit_custom_semantic_scheme(settings, |scheme| {
                let color = draft.trim();
                if color.is_empty() {
                    scheme.colors.remove(&class);
                } else {
                    scheme.colors.insert(class, color.to_string());
                }
            })
            .map(|()| SettingsInputDraftApply::Applied)
            .unwrap_or(SettingsInputDraftApply::Invalid)
        }
        SettingsInput::HighlightRuleSetName => {
            let name = draft.trim();
            if name.is_empty() {
                return SettingsInputDraftApply::Invalid;
            }
            let Some(id) = settings.terminal.default_highlight_rule_set.clone() else {
                return SettingsInputDraftApply::Applied;
            };
            if let Some(rule_set) = settings
                .terminal
                .highlight_rule_sets
                .iter_mut()
                .find(|rule_set| rule_set.id == id)
            {
                rule_set.name = name.to_string();
            }
            SettingsInputDraftApply::Applied
        }
        SettingsInput::HighlightLabel(index) => edit_highlight_rule(settings, index, |rule| {
            rule.label = draft.trim().to_string()
        }),
        SettingsInput::HighlightPattern(index) => edit_highlight_rule(settings, index, |rule| {
            rule.pattern = draft.trim().to_string()
        }),
        SettingsInput::HighlightForeground(index) => edit_highlight_rule(settings, index, |rule| {
            rule.foreground = non_empty_trimmed(draft);
        }),
        SettingsInput::HighlightBackground(index) => edit_highlight_rule(settings, index, |rule| {
            rule.background = non_empty_trimmed(draft);
        }),
        SettingsInput::AiProxyHost(index)
        | SettingsInput::AiProxyPort(index)
        | SettingsInput::AiProxyUsername(index)
        | SettingsInput::AiProxyNoProxy(index) => {
            use oxideterm_ai::provider_proxy::ProviderProxy;
            let Some(provider) = settings.ai.providers.get_mut(index) else {
                return SettingsInputDraftApply::Invalid;
            };
            let value = draft.trim();
            if !value.is_empty()
                && match input {
                    SettingsInput::AiProxyHost(_) => !ProviderProxy::valid_host(value),
                    SettingsInput::AiProxyPort(_) => !value.parse::<u16>().is_ok_and(|p| p > 0),
                    SettingsInput::AiProxyNoProxy(_) => value.contains(['@', '/']),
                    _ => value.chars().any(char::is_control),
                }
            {
                return SettingsInputDraftApply::Invalid;
            }
            ProviderProxy::edit(provider, |proxy| match input {
                SettingsInput::AiProxyHost(_) => proxy.host = value.into(),
                SettingsInput::AiProxyPort(_) => proxy.port = value.into(),
                SettingsInput::AiProxyUsername(_) => proxy.username = value.into(),
                _ => proxy.no_proxy = value.into(),
            });
            SettingsInputDraftApply::Applied
        }
        SettingsInput::AiProviderName(index) => {
            set_ai_provider_string(settings, index, "name", draft.trim())
        }
        SettingsInput::AiProviderBaseUrl(index) => {
            set_ai_provider_string(settings, index, "baseUrl", draft.trim())
        }
        SettingsInput::AiAcpAgentDisplayName(index) => {
            if let Some(agent) = settings.ai.acp_agents.get_mut(index) {
                agent.display_name = draft.trim().to_string();
            }
            SettingsInputDraftApply::Applied
        }
        SettingsInput::AiAcpAgentCommand(index) => {
            if let Some(agent) = settings.ai.acp_agents.get_mut(index) {
                agent.command = draft.trim().to_string();
            }
            SettingsInputDraftApply::Applied
        }
        SettingsInput::AiAcpAgentCwd(index) => {
            if let Some(agent) = settings.ai.acp_agents.get_mut(index) {
                let cwd = draft.trim();
                agent.cwd = if cwd.is_empty() {
                    None
                } else {
                    Some(cwd.to_string())
                };
            }
            SettingsInputDraftApply::Applied
        }
        SettingsInput::AiAcpAgentArgs(index) => {
            if let Some(agent) = settings.ai.acp_agents.get_mut(index) {
                agent.args = draft
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            SettingsInputDraftApply::Applied
        }
        SettingsInput::AiAcpAgentEnv(index) => {
            if let Some(agent) = settings.ai.acp_agents.get_mut(index) {
                agent.env = draft
                    .lines()
                    .filter_map(|line| {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            return None;
                        }
                        let (key, value) = trimmed.split_once('=').unwrap_or((trimmed, ""));
                        let key = key.trim();
                        if key.is_empty() {
                            None
                        } else {
                            Some((key.to_string(), value.to_string()))
                        }
                    })
                    .collect();
            }
            SettingsInputDraftApply::Applied
        }
        SettingsInput::AiSystemPrompt => {
            settings.ai.custom_system_prompt = draft.to_string();
            SettingsInputDraftApply::Applied
        }
        SettingsInput::AiMemoryContent => {
            settings.ai.memory.content = draft.to_string();
            SettingsInputDraftApply::Applied
        }
        SettingsInput::AiToolUseMaxRounds => parse_i64(draft.trim())
            .map(|value| {
                settings.ai.tool_use.max_rounds =
                    Some(value.clamp(MIN_AI_TOOL_MAX_ROUNDS, MAX_AI_TOOL_MAX_ROUNDS));
            })
            .into(),
        SettingsInput::AiToolUseMaxCallsPerRound => parse_i64(draft.trim())
            .map(|value| {
                settings.ai.tool_use.max_calls_per_round = Some(value.clamp(
                    MIN_AI_TOOL_MAX_CALLS_PER_ROUND,
                    MAX_AI_TOOL_MAX_CALLS_PER_ROUND,
                ));
            })
            .into(),
        SettingsInput::AiModelContextWindow(provider_index, model_index) => {
            let Some((provider_id, model)) = provider_model(settings, provider_index, model_index)
            else {
                return SettingsInputDraftApply::Applied;
            };
            match parse_ai_context_window_input(draft) {
                Ok(value) => {
                    set_ai_user_context_window(settings, &provider_id, &model, value);
                    SettingsInputDraftApply::Applied
                }
                Err(()) => SettingsInputDraftApply::Invalid,
            }
        }
        SettingsInput::AiEmbeddingModel => {
            let value = draft.trim().to_string();
            let mut config = settings
                .ai
                .embedding_config
                .take()
                .unwrap_or_else(|| serde_json::json!({ "providerId": null, "model": "" }));
            if let Some(object) = config.as_object_mut() {
                object.insert("model".to_string(), serde_json::json!(value));
            }
            settings.ai.embedding_config = Some(config);
            SettingsInputDraftApply::Applied
        }
        _ => SettingsInputDraftApply::Unhandled,
    }
}

fn provider_model(
    settings: &PersistedSettings,
    provider_index: usize,
    model_index: usize,
) -> Option<(String, String)> {
    let provider = settings.ai.providers.get(provider_index)?;
    let id = provider.get("id")?.as_str()?;
    let model = provider
        .get("models")?
        .as_array()?
        .get(model_index)?
        .as_str()?;
    Some((id.to_owned(), model.to_owned()))
}

fn set_ai_provider_string(
    settings: &mut PersistedSettings,
    index: usize,
    key: &'static str,
    value: &str,
) -> SettingsInputDraftApply {
    ai_update_provider(settings, index, |provider| {
        provider.insert(key.to_string(), serde_json::json!(value));
    });
    SettingsInputDraftApply::Applied
}

fn edit_highlight_rule(
    settings: &mut PersistedSettings,
    index: usize,
    edit: impl FnOnce(&mut oxideterm_settings::HighlightRule),
) -> SettingsInputDraftApply {
    let rules = settings.terminal.effective_highlight_rules_mut();
    let Some(rule) = rules.get_mut(index) else {
        return SettingsInputDraftApply::Applied;
    };
    edit(rule);
    *rules = reindex_highlight_rules(rules.clone());
    SettingsInputDraftApply::Applied
}

fn edit_upstream_proxy(
    settings: &mut PersistedSettings,
    edit: impl FnOnce(&mut oxideterm_settings::SettingsUpstreamProxyConfig),
) -> SettingsInputDraftApply {
    if let Some(proxy) = settings.network.upstream_proxy.as_mut() {
        edit(proxy);
    }
    SettingsInputDraftApply::Applied
}

fn non_empty_trimmed(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_string())
}

fn parse_i64(value: &str) -> Option<i64> {
    value.parse::<i64>().ok()
}

fn parse_f64(value: &str) -> Option<f64> {
    value.parse::<f64>().ok()
}

fn compact_decimal(value: f64) -> String {
    let mut text = format!("{value:.2}");
    while text.contains('.') && text.ends_with('0') {
        text.pop();
    }
    if text.ends_with('.') {
        text.pop();
    }
    text
}

impl From<Option<()>> for SettingsInputDraftApply {
    fn from(value: Option<()>) -> Self {
        if value.is_some() {
            Self::Applied
        } else {
            Self::Invalid
        }
    }
}

/// Splits a settings multiline input into visual lines with UTF-16 ranges.
///
/// GPUI IME selections are tracked in UTF-16 code units to match browser input
/// semantics, so the model layer owns this conversion instead of each view.
/// Visual lines may contain private-key material, so every owned line buffer is
/// zeroized when the render frame releases it.
pub fn settings_multiline_line_ranges(
    value: &str,
) -> Vec<(std::ops::Range<usize>, zeroize::Zeroizing<String>)> {
    let mut ranges = Vec::new();
    let mut utf16_start = 0usize;
    let mut utf16_offset = 0usize;
    let mut byte_start = 0usize;

    for (byte_index, ch) in value.char_indices() {
        if ch == '\n' {
            ranges.push((
                utf16_start..utf16_offset,
                zeroize::Zeroizing::new(value[byte_start..byte_index].to_string()),
            ));
            utf16_offset += ch.len_utf16();
            utf16_start = utf16_offset;
            byte_start = byte_index + ch.len_utf8();
        } else {
            utf16_offset += ch.len_utf16();
        }
    }

    ranges.push((
        utf16_start..utf16_offset,
        zeroize::Zeroizing::new(value[byte_start..].to_string()),
    ));
    ranges
}

/// Maps a global UTF-16 selection into a single rendered settings text line.
///
/// The returned caret offset is separated from the selection range because an
/// empty browser selection renders as a caret, while a non-empty range renders
/// highlighted segments.
pub fn settings_multiline_line_selection(
    selection: Option<&std::ops::Range<usize>>,
    line_range: &std::ops::Range<usize>,
) -> (Option<std::ops::Range<usize>>, Option<usize>) {
    let Some(selection) = selection else {
        return (None, None);
    };

    if selection.start == selection.end {
        let caret = selection.start;
        if caret >= line_range.start && caret <= line_range.end {
            return (None, Some(caret.saturating_sub(line_range.start)));
        }
        return (None, None);
    }

    let start = selection.start.max(line_range.start);
    let end = selection.end.min(line_range.end);
    if start < end {
        (
            Some(start.saturating_sub(line_range.start)..end.saturating_sub(line_range.start)),
            None,
        )
    } else {
        (None, None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ide_font_preferences_persist_and_legacy_settings_inherit() {
        let old = serde_json::json!({"autoSave":false,"fontSize":14,"lineHeight":1.2,"agentMode":"ask","wordWrap":false});
        let inherited: oxideterm_settings::IdeSettings = serde_json::from_value(old).unwrap();
        assert_eq!(
            (
                inherited.font_family,
                inherited.cjk_font_family,
                inherited.font_weight
            ),
            (None, None, None)
        );
        let settings = oxideterm_settings::IdeSettings {
            font_family: Some(oxideterm_settings::FontFamily::Maple),
            cjk_font_family: Some("PingFang SC".into()),
            font_weight: Some(600),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_value(settings).unwrap(),
            serde_json::json!({
                "autoSave":false,"fontFamily":"maple","customFontFamily":"","cjkFontFamily":"PingFang SC","fontWeight":600,
                "fontSize":null,"lineHeight":null,"agentMode":"ask","wordWrap":false
            })
        );
        let mut settings = PersistedSettings::default();
        apply_persisted_settings_input_draft(
            &mut settings,
            SettingsInput::TerminalCjkFontFamily,
            "  Custom Terminal CJK  ",
        );
        apply_persisted_settings_input_draft(
            &mut settings,
            SettingsInput::IdeCjkFontFamily,
            "  自定义编辑器字体  ",
        );
        assert_eq!(settings.terminal.cjk_font_family, "Custom Terminal CJK");
        assert_eq!(
            settings.ide.cjk_font_family.as_deref(),
            Some("自定义编辑器字体")
        );
        assert_eq!(
            persisted_settings_input_value(&settings, SettingsInput::IdeCjkFontFamily).as_deref(),
            Some("自定义编辑器字体")
        );
        apply_persisted_settings_input_draft(&mut settings, SettingsInput::IdeCjkFontFamily, " ");
        assert_eq!(settings.ide.cjk_font_family, Some(String::new()));
        assert_eq!(settings.terminal.cjk_font_family, "Custom Terminal CJK");
    }

    #[test]
    fn ide_font_weight_supports_independent_values_and_inheritance() {
        let mut settings = PersistedSettings::default();
        settings.terminal.font_weight = 400;
        for (draft, expected) in [
            ("650", Some(650)),
            ("950", Some(900)),
            ("50", Some(100)),
            ("", None),
        ] {
            assert_eq!(
                apply_persisted_settings_input_draft(
                    &mut settings,
                    SettingsInput::IdeFontWeight,
                    draft
                ),
                SettingsInputDraftApply::Applied
            );
            assert_eq!(settings.ide.font_weight, expected);
            assert_eq!(settings.terminal.font_weight, 400);
        }
        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::IdeFontWeight,
                "invalid"
            ),
            SettingsInputDraftApply::Invalid
        );
        assert_eq!(settings.ide.font_weight, None);
    }

    #[test]
    fn terminal_padding_inputs_preserve_the_other_axis_and_reject_invalid_text() {
        let mut settings = PersistedSettings::default();
        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalPaddingHorizontal,
                "0"
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalPaddingVertical,
                "12"
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(
            (
                settings.terminal.padding_horizontal,
                settings.terminal.padding_vertical
            ),
            (0, 12)
        );
        assert_eq!(
            persisted_settings_input_value(&settings, SettingsInput::TerminalPaddingVertical)
                .as_deref(),
            Some("12")
        );
        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalPaddingVertical,
                "abc"
            ),
            SettingsInputDraftApply::Invalid
        );
        assert_eq!(settings.terminal.padding_vertical, 12);
    }

    #[test]
    fn persisted_number_drafts_clamp_valid_values_and_reject_invalid_text() {
        let mut settings = PersistedSettings::default();

        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalFontSize,
                "200",
            ),
            SettingsInputDraftApply::Applied
        );

        assert_eq!(settings.terminal.font_size, 32);

        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalFontWeight,
                "950",
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(settings.terminal.font_weight, MAX_TERMINAL_FONT_WEIGHT);

        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalCharacterSpacing,
                "1.08",
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(settings.terminal.character_spacing, 1.08);
        assert_eq!(
            persisted_settings_input_value(&settings, SettingsInput::TerminalCharacterSpacing)
                .as_deref(),
            Some("1.08")
        );

        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalScrollback,
                "99999",
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(settings.terminal.scrollback, 99_999);
        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalScrollback,
                "50",
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(settings.terminal.scrollback, TERMINAL_SCROLLBACK_MIN);
        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalScrollback,
                "999999999",
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(settings.terminal.scrollback, TERMINAL_SCROLLBACK_MAX);
        let original_port = settings.connection_defaults.port;
        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::ConnectionDefaultPort,
                "not-a-port",
            ),
            SettingsInputDraftApply::Invalid
        );
        assert_eq!(settings.connection_defaults.port, original_port);

        settings.terminal.background_max_fps = Some(60);
        for (draft, result, expected) in [
            ("24", SettingsInputDraftApply::Applied, Some(24)),
            ("31", SettingsInputDraftApply::Invalid, Some(24)),
            ("", SettingsInputDraftApply::Applied, None),
        ] {
            assert_eq!(
                apply_persisted_settings_input_draft(
                    &mut settings,
                    SettingsInput::BackgroundEffectMaxFps,
                    draft,
                ),
                result
            );
            assert_eq!(
                settings
                    .terminal
                    .background_effect
                    .as_ref()
                    .unwrap()
                    .max_fps,
                expected
            );
            assert_eq!(
                settings.terminal.background_max_fps,
                Some(60),
                "effect limits must leave video playback limits unchanged"
            );
        }
    }

    #[test]
    fn session_log_limits_accept_unlimited_retention_and_file_size() {
        let mut settings = PersistedSettings::default();

        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalSessionLogRetentionDays,
                "-1",
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(settings.terminal.session_log.retention_days, 0);

        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalSessionLogMaxFileSizeMib,
                "99999",
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(settings.terminal.session_log.max_file_size_mib, 4096);

        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalSessionLogMaxFileSizeMib,
                "0",
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(settings.terminal.session_log.max_file_size_mib, 0);
    }

    #[test]
    fn sftp_preview_max_size_drafts_clamp_within_bounds_and_reject_invalid_text() {
        let mut settings = PersistedSettings::default();

        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::SftpPreviewMaxSizeMb,
                "0",
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(settings.sftp.preview_max_size_mb, MIN_PREVIEW_MAX_SIZE_MB);

        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::SftpPreviewMaxSizeMb,
                "9999",
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(settings.sftp.preview_max_size_mb, MAX_PREVIEW_MAX_SIZE_MB);
        assert_eq!(
            persisted_settings_input_value(&settings, SettingsInput::SftpPreviewMaxSizeMb),
            Some(MAX_PREVIEW_MAX_SIZE_MB.to_string())
        );

        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::LocalPreviewMaxSizeMb,
                "64",
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(settings.sftp.local_preview_max_size_mb, 64);

        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::LocalPreviewMaxSizeMb,
                "not-a-number",
            ),
            SettingsInputDraftApply::Invalid
        );
        assert_eq!(settings.sftp.local_preview_max_size_mb, 64);
    }

    #[test]
    fn focus_handoff_custom_draft_preserves_selected_presets() {
        let mut settings = PersistedSettings::default();
        settings
            .terminal
            .command_bar
            .focus_handoff_commands
            .retain(|command| command == "codex" || command == "vim");
        settings
            .terminal
            .command_bar
            .focus_handoff_commands
            .push("custom-old".to_string());

        assert_eq!(
            persisted_settings_input_value(
                &settings,
                SettingsInput::TerminalCommandBarFocusHandoff,
            )
            .as_deref(),
            Some("custom-old")
        );
        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalCommandBarFocusHandoff,
                "custom-new, codex",
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(
            settings.terminal.command_bar.focus_handoff_commands,
            ["codex", "vim", "custom-new"]
        );
    }

    #[test]
    fn semantic_scheme_drafts_validate_before_mutating_the_active_document() {
        let mut settings = PersistedSettings::default();
        crate::create_custom_semantic_scheme(
            &mut settings,
            "Operations".to_string(),
            oxideterm_settings::TerminalSemanticScheme::Balanced,
        )
        .expect("create semantic scheme");
        let original_pattern = settings
            .terminal
            .active_custom_semantic_scheme()
            .unwrap()
            .rules[0]
            .pattern
            .clone();

        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::SemanticSchemeRulePattern(0),
                "(",
            ),
            SettingsInputDraftApply::Invalid
        );
        assert_eq!(
            settings
                .terminal
                .active_custom_semantic_scheme()
                .unwrap()
                .rules[0]
                .pattern,
            original_pattern
        );
        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::SemanticSchemeColor(0),
                "#123456",
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::SemanticSchemeRuleCapture(0),
                "99",
            ),
            SettingsInputDraftApply::Invalid
        );
        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::SemanticSchemeRuleCapture(0),
                "0",
            ),
            SettingsInputDraftApply::Applied
        );
    }

    #[test]
    fn highlight_drafts_edit_the_selected_rule_set_without_changing_global_base() {
        let mut settings = PersistedSettings::default();
        settings
            .terminal
            .highlight_rules
            .push(oxideterm_settings::HighlightRule {
                id: "base".to_string(),
                label: "Base".to_string(),
                ..oxideterm_settings::HighlightRule::default()
            });
        settings
            .terminal
            .highlight_rule_sets
            .push(oxideterm_settings::HighlightRuleSet {
                id: "operations".to_string(),
                name: "Operations".to_string(),
                rules: vec![oxideterm_settings::HighlightRule {
                    id: "override".to_string(),
                    label: "Override".to_string(),
                    ..oxideterm_settings::HighlightRule::default()
                }],
            });
        settings.terminal.default_highlight_rule_set = Some("operations".to_string());

        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::HighlightLabel(0),
                "Edited",
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(settings.terminal.highlight_rules[0].label, "Base");
        assert_eq!(
            settings.terminal.highlight_rule_sets[0].rules[0].label,
            "Edited"
        );
    }

    #[test]
    fn multiline_textarea_ranges_keep_trailing_empty_line() {
        let ranges = settings_multiline_line_ranges("vim\n");
        let _: &zeroize::Zeroizing<String> = &ranges[0].1;

        assert_eq!(ranges.len(), 2);
        assert_eq!(ranges[0].0, 0..3);
        assert_eq!(ranges[0].1.as_str(), "vim");
        assert_eq!(ranges[1].0, 4..4);
        assert!(ranges[1].1.is_empty());
    }

    #[test]
    fn session_log_template_drafts_validate_before_mutating_settings() {
        let mut settings = PersistedSettings::default();
        let original_directory = settings.terminal.session_log.directory.clone();
        let original_directory_template = settings.terminal.session_log.directory_template.clone();
        let original_file_name = settings.terminal.session_log.file_name_template.clone();
        let original_content = settings.terminal.session_log.content_template.clone();

        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalSessionLogDirectory,
                "relative/logs",
            ),
            SettingsInputDraftApply::Invalid
        );
        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalSessionLogDirectoryTemplate,
                "../outside",
            ),
            SettingsInputDraftApply::Invalid
        );
        assert_eq!(settings.terminal.session_log.directory, original_directory);
        let selected_directory = std::env::temp_dir().join("session-log-directory");
        let selected_directory = selected_directory.to_str().unwrap();
        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalSessionLogDirectory,
                selected_directory,
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(
            settings.terminal.session_log.directory.as_deref(),
            Some(selected_directory)
        );
        assert!(!settings.terminal.session_log.directory_cleanup_safe);
        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalSessionLogDirectory,
                "",
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(settings.terminal.session_log.directory, None);
        assert!(settings.terminal.session_log.directory_cleanup_safe);
        assert_eq!(
            settings.terminal.session_log.directory_template,
            original_directory_template
        );
        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalSessionLogFileNameTemplate,
                "../outside.log",
            ),
            SettingsInputDraftApply::Invalid
        );
        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalSessionLogContentTemplate,
                "[{timestamp}]",
            ),
            SettingsInputDraftApply::Invalid
        );
        assert_eq!(
            settings.terminal.session_log.file_name_template,
            original_file_name
        );
        assert_eq!(
            settings.terminal.session_log.content_template,
            original_content
        );

        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::TerminalSessionLogContentTemplate,
                "{protocol}: {text}",
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(
            settings.terminal.session_log.content_template,
            "{protocol}: {text}"
        );
    }

    #[test]
    fn multiline_textarea_selection_maps_global_caret_to_line_offset() {
        let caret = 5..5;
        let (_selection, caret_offset) = settings_multiline_line_selection(Some(&caret), &(4..8));

        assert_eq!(caret_offset, Some(1));
    }

    #[test]
    fn ai_context_window_draft_formats_only_user_overrides_and_rejects_invalid_text() {
        let mut settings = PersistedSettings::default();
        settings.ai.providers.push(serde_json::json!({
            "id": "openai",
            "name": "OpenAI",
            "models": ["gpt-4o"]
        }));
        let input = SettingsInput::AiModelContextWindow(0, 0);

        // Unmodified models stay empty so the UI displays the automatic placeholder.
        assert_eq!(
            persisted_settings_input_value(&settings, input).as_deref(),
            Some("")
        );

        assert_eq!(
            apply_persisted_settings_input_draft(&mut settings, input, "200k"),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(
            settings
                .ai
                .user_context_windows
                .get("openai")
                .and_then(|entry| entry.get("gpt-4o"))
                .and_then(serde_json::Value::as_i64),
            Some(200_000)
        );
        assert_eq!(
            persisted_settings_input_value(&settings, input).as_deref(),
            Some("200K")
        );

        // Invalid text does not wipe an existing override.
        assert_eq!(
            apply_persisted_settings_input_draft(&mut settings, input, "not-a-size"),
            SettingsInputDraftApply::Invalid
        );
        assert_eq!(
            persisted_settings_input_value(&settings, input).as_deref(),
            Some("200K")
        );

        // Clearing the field removes the override.
        assert_eq!(
            apply_persisted_settings_input_draft(&mut settings, input, ""),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(
            persisted_settings_input_value(&settings, input).as_deref(),
            Some("")
        );
        assert!(!settings.ai.user_context_windows.contains_key("openai"));

        // Filtering and pinning must not redirect the editor to a different JSON slot.
        settings.ai.providers.insert(0, serde_json::Value::Null);
        settings.ai.providers[1]["models"] = serde_json::json!(["other", null, "gpt-4o", "gpt-5"]);
        settings.ai.active_provider_id = Some("openai".into());
        settings.ai.active_model = Some("gpt-5".into());
        let (panels, _) = crate::ai_model_context_window_panels(&settings, "gpt", false).unwrap();
        let panel = &panels[0];
        assert_eq!(
            panel.models,
            [(3, "gpt-5".to_owned()), (2, "gpt-4o".to_owned())]
        );
        let pinned = SettingsInput::AiModelContextWindow(panel.provider_index, panel.models[0].0);
        apply_persisted_settings_input_draft(&mut settings, pinned, "128k");
        assert_eq!(
            settings.ai.user_context_windows["openai"],
            serde_json::json!({"gpt-5":128000})
        );
    }

    #[test]
    fn ai_tool_use_max_rounds_draft_accepts_large_values_and_clamps_below_min() {
        let mut settings = PersistedSettings::default();
        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::AiToolUseMaxRounds,
                "250",
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(settings.ai.tool_use.max_rounds, Some(250));

        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::AiToolUseMaxRounds,
                "0",
            ),
            SettingsInputDraftApply::Applied
        );
        assert_eq!(
            settings.ai.tool_use.max_rounds,
            Some(MIN_AI_TOOL_MAX_ROUNDS)
        );

        assert_eq!(
            apply_persisted_settings_input_draft(
                &mut settings,
                SettingsInput::AiToolUseMaxRounds,
                "not-a-number",
            ),
            SettingsInputDraftApply::Invalid
        );
        assert_eq!(
            settings.ai.tool_use.max_rounds,
            Some(MIN_AI_TOOL_MAX_ROUNDS)
        );
    }
}
