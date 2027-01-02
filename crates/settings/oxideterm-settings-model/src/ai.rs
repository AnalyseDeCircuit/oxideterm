// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! AI settings page model helpers.

use std::{
    collections::{BTreeMap, HashSet, hash_map::DefaultHasher},
    fmt,
    hash::{Hash, Hasher},
};

#[cfg(not(target_family = "wasm"))]
use oxideterm_ai::ProviderModelRefresh;
use oxideterm_ai::{
    AiProviderView, McpAuthHeaderMode, McpTransport,
    provider_views as ai_provider_views_from_values,
};
use oxideterm_ai::{ContextWindowSource, model_context_window_info};
use oxideterm_settings::{
    AI_TOOL_CANCEL_BACKGROUND_TASK, AI_TOOL_CONFIGURE_CLOUD_SYNC, AI_TOOL_CONTROL_HOST_TOOL,
    AI_TOOL_CREATE_BACKGROUND_TASK, AI_TOOL_GET_BACKGROUND_TASK, AI_TOOL_GET_CLOUD_SYNC_STATE,
    AI_TOOL_GET_TRANSPORT_SESSION_STATE, AI_TOOL_INSPECT_HOST_TOOLS, AI_TOOL_LIST_BACKGROUND_TASKS,
    AI_TOOL_LIST_CREDENTIALS, AI_TOOL_LIST_FORWARDS, AI_TOOL_LIST_PLUGINS,
    AI_TOOL_LIST_REMOTE_DESKTOP_SESSIONS, AI_TOOL_LIST_TRANSPORT_PROFILES, AI_TOOL_LOAD_SKILL,
    AI_TOOL_MANAGE_CLOUD_SYNC, AI_TOOL_MANAGE_CREDENTIAL, AI_TOOL_MANAGE_FORWARD,
    AI_TOOL_MANAGE_PLUGIN, AI_TOOL_MANAGE_REMOTE_DESKTOP_SESSION, AI_TOOL_MANAGE_SERIAL_SESSION,
    AI_TOOL_MANAGE_TELNET_SESSION, AI_TOOL_OPEN_TRANSPORT_PROFILE, AI_TOOL_READ_SKILL_RESOURCE,
    AcpAgentAuthState, AcpAgentCapabilityPolicy, AcpAgentConfig, AcpAgentRuntimeStatus,
    PersistedSettings,
};
use zeroize::{Zeroize, ZeroizeOnDrop};

pub fn ai_provider_views(settings: &PersistedSettings) -> Vec<AiProviderView> {
    ai_provider_views_from_values(&settings.ai.providers)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AiToolPolicyItem {
    pub key: Option<&'static str>,
    pub label_key: &'static str,
    pub checked: bool,
    pub locked: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AiToolPolicyGroup {
    pub title_key: &'static str,
    pub description_key: &'static str,
    pub items: Vec<AiToolPolicyItem>,
}

/// Aggregate auto-approval state for one policy category.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AiToolPolicyGroupState {
    Locked,
    NoneApproved,
    PartiallyApproved,
    AllApproved,
}

impl AiToolPolicyGroup {
    /// Derives the aggregate state from mutable policy items only.
    pub fn state(&self) -> AiToolPolicyGroupState {
        let (mutable_count, approved_count) = self
            .items
            .iter()
            .filter(|item| !item.locked && item.key.is_some())
            .fold((0_usize, 0_usize), |(total, approved), item| {
                (total + 1, approved + usize::from(item.checked))
            });
        if mutable_count == 0 {
            return AiToolPolicyGroupState::Locked;
        }

        if approved_count == 0 {
            AiToolPolicyGroupState::NoneApproved
        } else if approved_count == mutable_count {
            AiToolPolicyGroupState::AllApproved
        } else {
            AiToolPolicyGroupState::PartiallyApproved
        }
    }

    /// Returns the value applied by the next category-level toggle.
    pub fn next_bulk_value(&self) -> Option<bool> {
        match self.state() {
            AiToolPolicyGroupState::Locked => None,
            AiToolPolicyGroupState::AllApproved => Some(false),
            AiToolPolicyGroupState::NoneApproved | AiToolPolicyGroupState::PartiallyApproved => {
                Some(true)
            }
        }
    }
}

/// Returns whether a toggleable AI tool key is currently enabled (not in `disabled_tools`).
pub fn ai_tool_is_enabled(settings: &PersistedSettings, key: &str) -> bool {
    let disabled = &settings.ai.tool_use.disabled_tools;
    if disabled.iter().any(|name| name == key) {
        return false;
    }
    if matches!(key, "write_resource:settings" | "write_resource:file")
        && disabled.iter().any(|name| name == "write_resource")
    {
        return false;
    }
    true
}

/// Enables or disables one AI tool key by updating `settings.ai.tool_use.disabled_tools`.
pub fn set_ai_tool_enabled(settings: &mut PersistedSettings, key: &str, enabled: bool) {
    let disabled = &mut settings.ai.tool_use.disabled_tools;
    if enabled {
        disabled.retain(|name| name != key);
        // If legacy whole-tool `write_resource` was disabled, expand it to only the
        // sibling scope so re-enabling one scope does not accidentally re-enable both.
        if matches!(key, "write_resource:settings" | "write_resource:file")
            && disabled.iter().any(|name| name == "write_resource")
        {
            disabled.retain(|name| name != "write_resource");
            let sibling = if key == "write_resource:settings" {
                "write_resource:file"
            } else {
                "write_resource:settings"
            };
            if !disabled.iter().any(|name| name == sibling) {
                disabled.push(sibling.to_string());
            }
        }
    } else if !disabled.iter().any(|name| name == key) {
        disabled.push(key.to_string());
    }
}

/// Applies one enabled/disabled value to every mutable item in a category.
pub fn set_ai_tool_policy_group_approval(
    settings: &mut PersistedSettings,
    group: &AiToolPolicyGroup,
    enabled: bool,
) {
    // Locked discovery tools are system policy and must never be changed by a
    // group-level convenience control.
    for item in group.items.iter().filter(|item| !item.locked) {
        if let Some(key) = item.key {
            set_ai_tool_enabled(settings, key, enabled);
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AiProviderModelPanel {
    pub provider_index: usize,
    pub provider_id: String,
    pub provider_name: String,
    pub is_active_provider: bool,
    pub override_count: usize,
    pub models: Vec<(usize, String)>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AiModelContextWindowRow {
    pub has_override: bool,
    pub override_value: Option<i64>,
    pub effective_value: i64,
    pub source: ContextWindowSource,
}

pub const MIN_AI_USER_CONTEXT_WINDOW: i64 = 1_024;
pub const MAX_AI_USER_CONTEXT_WINDOW: i64 = 10_485_760;

/// Parses a human-friendly context window override (`128k`, `200K`, `1m`,
/// `1.5m`, `128,000`, `131072`). An empty string clears the override (`Ok(None)`).
pub fn parse_ai_context_window_input(raw: &str) -> Result<Option<i64>, ()> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }

    let cleaned: String = trimmed
        .chars()
        .filter(|ch| !ch.is_ascii_whitespace() && *ch != ',' && *ch != '_')
        .collect();
    if cleaned.is_empty() {
        return Ok(None);
    }

    let (number_part, scale_digits): (&str, u32) =
        if let Some(prefix) = cleaned.strip_suffix(['k', 'K']) {
            (prefix, 3)
        } else if let Some(prefix) = cleaned.strip_suffix(['m', 'M']) {
            (prefix, 6)
        } else {
            (cleaned.as_str(), 0)
        };

    if number_part.is_empty() {
        return Err(());
    }

    let multiplier = 10_i128.pow(scale_digits);
    let tokens: i128 = match number_part.split_once('.') {
        None => {
            if !number_part.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(());
            }
            let whole: i128 = number_part.parse().map_err(|_| ())?;
            whole.checked_mul(multiplier).ok_or(())?
        }
        Some((whole_str, frac_str)) => {
            // Fractional token counts are only valid with K/M unit suffixes.
            if scale_digits == 0
                || whole_str.is_empty()
                || frac_str.is_empty()
                || !whole_str.bytes().all(|byte| byte.is_ascii_digit())
                || !frac_str.bytes().all(|byte| byte.is_ascii_digit())
            {
                return Err(());
            }
            let frac_trimmed = frac_str.trim_end_matches('0');
            if frac_trimmed.len() > scale_digits as usize {
                return Err(());
            }
            let whole: i128 = whole_str.parse().map_err(|_| ())?;
            let frac_value: i128 = if frac_trimmed.is_empty() {
                0
            } else {
                let frac_digits: i128 = frac_trimmed.parse().map_err(|_| ())?;
                let pad = scale_digits - frac_trimmed.len() as u32;
                frac_digits.checked_mul(10_i128.pow(pad)).ok_or(())?
            };
            whole
                .checked_mul(multiplier)
                .and_then(|value| value.checked_add(frac_value))
                .ok_or(())?
        }
    };

    let tokens = i64::try_from(tokens).map_err(|_| ())?;
    if !(MIN_AI_USER_CONTEXT_WINDOW..=MAX_AI_USER_CONTEXT_WINDOW).contains(&tokens) {
        return Err(());
    }
    Ok(Some(tokens))
}

/// Formats a persisted user override losslessly for the text input box.
pub fn format_ai_context_window_input(tokens: i64) -> String {
    if tokens >= 1_000_000 && tokens % 1_000_000 == 0 {
        format!("{}M", tokens / 1_000_000)
    } else if tokens >= 1_000_000 && tokens % 100_000 == 0 {
        format!("{}.{}M", tokens / 1_000_000, (tokens % 1_000_000) / 100_000)
    } else if tokens >= 1_000 && tokens % 1_000 == 0 {
        format!("{}K", tokens / 1_000)
    } else {
        tokens.to_string()
    }
}

/// Formats an automatic context window into a compact display label (`128K`, `1M`).
pub fn format_ai_context_window_label(tokens: i64) -> String {
    match tokens {
        2_097_152 => "2M".to_string(),
        1_048_576 => "1M".to_string(),
        524_288 => "512K".to_string(),
        262_144 => "256K".to_string(),
        131_072 => "128K".to_string(),
        65_536 => "64K".to_string(),
        32_768 => "32K".to_string(),
        16_384 => "16K".to_string(),
        8_192 => "8K".to_string(),
        4_096 => "4K".to_string(),
        _ if tokens >= 1_000_000 && tokens % 1_000_000 == 0 => {
            format!("{}M", tokens / 1_000_000)
        }
        _ if tokens >= 1_000_000 => {
            let formatted = format!("{:.1}", tokens as f64 / 1_000_000.0);
            format!("{}M", formatted.trim_end_matches(".0"))
        }
        _ if tokens >= 1_000 && tokens % 1_000 == 0 => {
            format!("{}K", tokens / 1_000)
        }
        _ if tokens >= 1_000 => format!("{}K", (tokens + 500) / 1_000),
        _ => tokens.to_string(),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AcpAgentPreset {
    ClaudeCode,
    Codex,
    GeminiCli,
    GithubCopilot,
    OpenCode,
}

struct AcpAgentPresetTemplate {
    base_id: &'static str,
    display_name: &'static str,
    command: &'static str,
    args: &'static [&'static str],
    plugin_id: Option<&'static str>,
}

impl AcpAgentPreset {
    pub fn display_name(self) -> &'static str {
        self.template().display_name
    }

    fn base_id(self) -> &'static str {
        self.template().base_id
    }

    fn template(self) -> AcpAgentPresetTemplate {
        match self {
            Self::ClaudeCode => AcpAgentPresetTemplate {
                base_id: "claude-code",
                display_name: "Claude Code",
                command: "",
                args: &[],
                plugin_id: Some("com.oxideterm.acp.claude-code"),
            },
            Self::Codex => AcpAgentPresetTemplate {
                base_id: "codex",
                display_name: "Codex",
                command: "",
                args: &[],
                plugin_id: Some("com.oxideterm.acp.codex"),
            },
            Self::GeminiCli => AcpAgentPresetTemplate {
                base_id: "gemini-cli",
                display_name: "Gemini CLI",
                command: "gemini",
                // Gemini CLI exposes its native ACP server over stdio.
                args: &["--acp"],
                plugin_id: None,
            },
            Self::GithubCopilot => AcpAgentPresetTemplate {
                base_id: "github-copilot",
                display_name: "GitHub Copilot",
                command: "copilot",
                // GitHub Copilot CLI exposes a native ACP stdio server.
                args: &["--acp", "--stdio"],
                plugin_id: None,
            },
            Self::OpenCode => AcpAgentPresetTemplate {
                base_id: "opencode",
                display_name: "OpenCode",
                command: "opencode",
                // OpenCode exposes its native ACP server over stdio.
                args: &["acp"],
                plugin_id: None,
            },
        }
    }
}

pub fn ai_tool_auto_approved_count(settings: &PersistedSettings) -> usize {
    ai_tool_policy_groups(settings)
        .into_iter()
        .flat_map(|group| group.items)
        .filter(|item| !item.locked && item.key.is_some() && item.checked)
        .count()
}

pub fn ai_tool_auto_approve_total_count(settings: &PersistedSettings) -> usize {
    ai_tool_policy_groups(settings)
        .into_iter()
        .flat_map(|group| group.items)
        .filter(|item| !item.locked && item.key.is_some())
        .count()
}

pub fn ai_tool_policy_groups(settings: &PersistedSettings) -> Vec<AiToolPolicyGroup> {
    let checked = |key: &str| ai_tool_is_enabled(settings, key);
    vec![
        AiToolPolicyGroup {
            title_key: "settings_view.ai.tool_policy_read_title",
            description_key: "settings_view.ai.tool_policy_read_desc",
            items: vec![
                AiToolPolicyItem {
                    key: None,
                    label_key: "settings_view.ai.tool_policy_read_auto",
                    checked: true,
                    locked: true,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_LIST_BACKGROUND_TASKS),
                    label_key: "settings_view.ai.tool_policy_read_background_tasks",
                    checked: true,
                    locked: true,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_GET_BACKGROUND_TASK),
                    label_key: "settings_view.ai.tool_policy_read_background_task_details",
                    checked: true,
                    locked: true,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_INSPECT_HOST_TOOLS),
                    label_key: "settings_view.ai.tool_policy_read_host_tools",
                    checked: true,
                    locked: true,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_LIST_FORWARDS),
                    label_key: "settings_view.ai.tool_policy_read_forwards",
                    checked: true,
                    locked: true,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_LIST_PLUGINS),
                    label_key: "settings_view.ai.tool_policy_read_plugins",
                    checked: true,
                    locked: true,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_LIST_TRANSPORT_PROFILES),
                    label_key: "settings_view.ai.tool_policy_read_transport_profiles",
                    checked: true,
                    locked: true,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_GET_TRANSPORT_SESSION_STATE),
                    label_key: "settings_view.ai.tool_policy_read_transport_session_state",
                    checked: true,
                    locked: true,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_LIST_REMOTE_DESKTOP_SESSIONS),
                    label_key: "settings_view.ai.tool_policy_read_remote_desktop_sessions",
                    checked: true,
                    locked: true,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_GET_CLOUD_SYNC_STATE),
                    label_key: "settings_view.ai.tool_policy_read_cloud_sync",
                    checked: true,
                    locked: true,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_LIST_CREDENTIALS),
                    label_key: "settings_view.ai.tool_policy_read_credentials",
                    checked: true,
                    locked: true,
                },
                AiToolPolicyItem {
                    key: Some("list_memory_entries"),
                    label_key: "settings_view.ai.tool_policy_read_memory_entries",
                    checked: true,
                    locked: true,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_LOAD_SKILL),
                    label_key: "settings_view.ai.tool_policy_read_load_skill",
                    checked: true,
                    locked: true,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_READ_SKILL_RESOURCE),
                    label_key: "settings_view.ai.tool_policy_read_skill_resource",
                    checked: true,
                    locked: true,
                },
                AiToolPolicyItem {
                    key: Some("read_conversation_transcript"),
                    label_key: "settings_view.ai.tool_policy_read_conversation_transcript",
                    checked: true,
                    locked: true,
                },
            ],
        },
        AiToolPolicyGroup {
            title_key: "settings_view.ai.tool_policy_execute_title",
            description_key: "settings_view.ai.tool_policy_execute_desc",
            items: vec![
                AiToolPolicyItem {
                    key: Some("run_command"),
                    label_key: "settings_view.ai.tool_policy_execute_run_command",
                    checked: checked("run_command"),
                    locked: false,
                },
                AiToolPolicyItem {
                    key: Some("send_terminal_input"),
                    label_key: "settings_view.ai.tool_policy_interactive_send_input",
                    checked: checked("send_terminal_input"),
                    locked: false,
                },
                AiToolPolicyItem {
                    key: Some("wait_terminal_output"),
                    label_key: "settings_view.ai.tool_policy_wait_terminal_output",
                    checked: true,
                    locked: true,
                },
                AiToolPolicyItem {
                    key: Some("get_terminal_command_status"),
                    label_key: "settings_view.ai.tool_policy_terminal_command_status",
                    checked: true,
                    locked: true,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_MANAGE_SERIAL_SESSION),
                    label_key: "settings_view.ai.tool_policy_manage_serial_session",
                    checked: checked(AI_TOOL_MANAGE_SERIAL_SESSION),
                    locked: false,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_MANAGE_TELNET_SESSION),
                    label_key: "settings_view.ai.tool_policy_manage_telnet_session",
                    checked: checked(AI_TOOL_MANAGE_TELNET_SESSION),
                    locked: false,
                },
            ],
        },
        AiToolPolicyGroup {
            title_key: "settings_view.ai.tool_policy_navigation_title",
            description_key: "settings_view.ai.tool_policy_navigation_desc",
            items: vec![
                AiToolPolicyItem {
                    key: Some("connect_target"),
                    label_key: "settings_view.ai.tool_policy_connect_target",
                    checked: checked("connect_target"),
                    locked: false,
                },
                AiToolPolicyItem {
                    key: Some("open_app_surface"),
                    label_key: "settings_view.ai.tool_policy_open_surface",
                    checked: checked("open_app_surface"),
                    locked: false,
                },
                AiToolPolicyItem {
                    key: Some("write_resource:settings"),
                    label_key: "settings_view.ai.tool_policy_write_settings",
                    checked: checked("write_resource:settings"),
                    locked: false,
                },
                AiToolPolicyItem {
                    key: Some("write_resource:file"),
                    label_key: "settings_view.ai.tool_policy_write_file",
                    checked: checked("write_resource:file"),
                    locked: false,
                },
                AiToolPolicyItem {
                    key: Some("transfer_resource"),
                    label_key: "settings_view.ai.tool_policy_transfer_resource",
                    checked: checked("transfer_resource"),
                    locked: false,
                },
                AiToolPolicyItem {
                    key: Some("remember_preference"),
                    label_key: "settings_view.ai.tool_policy_remember_preference",
                    checked: checked("remember_preference"),
                    locked: false,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_OPEN_TRANSPORT_PROFILE),
                    label_key: "settings_view.ai.tool_policy_open_transport_profile",
                    checked: checked(AI_TOOL_OPEN_TRANSPORT_PROFILE),
                    locked: false,
                },
                AiToolPolicyItem {
                    key: Some("manage_memory_entry"),
                    label_key: "settings_view.ai.tool_policy_manage_memory_entry",
                    checked: checked("manage_memory_entry"),
                    locked: false,
                },
                AiToolPolicyItem {
                    key: Some("read_other_conversation"),
                    label_key: "settings_view.ai.tool_policy_read_other_conversation",
                    checked: checked("read_other_conversation"),
                    locked: false,
                },
                AiToolPolicyItem {
                    key: Some("send_conversation_message"),
                    label_key: "settings_view.ai.tool_policy_send_conversation_message",
                    checked: checked("send_conversation_message"),
                    locked: false,
                },
            ],
        },
        AiToolPolicyGroup {
            title_key: "settings_view.ai.tool_policy_background_title",
            description_key: "settings_view.ai.tool_policy_background_desc",
            items: vec![
                AiToolPolicyItem {
                    key: Some(AI_TOOL_CREATE_BACKGROUND_TASK),
                    label_key: "settings_view.ai.tool_policy_create_background_task",
                    checked: checked(AI_TOOL_CREATE_BACKGROUND_TASK),
                    locked: false,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_CANCEL_BACKGROUND_TASK),
                    label_key: "settings_view.ai.tool_policy_cancel_background_task",
                    checked: checked(AI_TOOL_CANCEL_BACKGROUND_TASK),
                    locked: false,
                },
            ],
        },
        AiToolPolicyGroup {
            title_key: "settings_view.ai.tool_policy_operations_title",
            description_key: "settings_view.ai.tool_policy_operations_desc",
            items: vec![
                AiToolPolicyItem {
                    key: Some(AI_TOOL_CONTROL_HOST_TOOL),
                    label_key: "settings_view.ai.tool_policy_control_host_tool",
                    checked: checked(AI_TOOL_CONTROL_HOST_TOOL),
                    locked: false,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_MANAGE_FORWARD),
                    label_key: "settings_view.ai.tool_policy_manage_forward",
                    checked: checked(AI_TOOL_MANAGE_FORWARD),
                    locked: false,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_MANAGE_PLUGIN),
                    label_key: "settings_view.ai.tool_policy_manage_plugin",
                    checked: checked(AI_TOOL_MANAGE_PLUGIN),
                    locked: false,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_MANAGE_REMOTE_DESKTOP_SESSION),
                    label_key: "settings_view.ai.tool_policy_manage_remote_desktop",
                    checked: checked(AI_TOOL_MANAGE_REMOTE_DESKTOP_SESSION),
                    locked: false,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_MANAGE_CLOUD_SYNC),
                    label_key: "settings_view.ai.tool_policy_manage_cloud_sync",
                    checked: checked(AI_TOOL_MANAGE_CLOUD_SYNC),
                    locked: false,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_CONFIGURE_CLOUD_SYNC),
                    label_key: "settings_view.ai.tool_policy_configure_cloud_sync",
                    checked: checked(AI_TOOL_CONFIGURE_CLOUD_SYNC),
                    locked: false,
                },
                AiToolPolicyItem {
                    key: Some(AI_TOOL_MANAGE_CREDENTIAL),
                    label_key: "settings_view.ai.tool_policy_manage_credentials",
                    checked: checked(AI_TOOL_MANAGE_CREDENTIAL),
                    locked: false,
                },
            ],
        },
    ]
}

/// None means no configured models; an empty list means the filter hid them all.
pub fn ai_model_context_window_panels(
    settings: &PersistedSettings,
    query: &str,
    customized_only: bool,
) -> Option<(Vec<AiProviderModelPanel>, usize)> {
    let query = query.trim().to_ascii_lowercase();
    let mut panels = Vec::new();
    let mut total_overrides = 0;
    let mut has_models = false;
    for (provider_index, raw) in settings.ai.providers.iter().enumerate() {
        let Some(provider) = oxideterm_ai::provider_view(raw) else {
            continue;
        };
        if provider.models.is_empty() {
            continue;
        }
        has_models = true;
        let is_active_provider = settings.ai.active_provider_id.as_deref() == Some(&provider.id);
        let matches_provider =
            query.is_empty() || provider.name.to_ascii_lowercase().contains(&query);
        let overrides = settings
            .ai
            .user_context_windows
            .get(&provider.id)
            .and_then(serde_json::Value::as_object);
        let mut models = Vec::new();
        let mut override_count = 0;
        let mut active_index = None;
        // The public provider view skips non-string slots. Draft edits still address
        // the original JSON array, even after filtering or pinning the active model.
        let Some(slots) = raw["models"].as_array() else {
            continue;
        };
        let sparse = slots.len() != provider.models.len();
        let indices = (0..slots.len()).filter(|&i| !sparse || slots[i].is_string());
        for (model_index, model) in indices.zip(provider.models) {
            let customized = overrides.is_some_and(|entries| entries.contains_key(&model));
            total_overrides += usize::from(customized);
            if (customized_only && !customized)
                || (!matches_provider && !model.to_ascii_lowercase().contains(&query))
            {
                continue;
            }
            if is_active_provider
                && active_index.is_none()
                && settings.ai.active_model.as_deref() == Some(&model)
            {
                active_index = Some(models.len());
            }
            override_count += usize::from(customized);
            models.push((model_index, model));
        }
        if models.is_empty() {
            continue;
        }
        if let Some(index) = active_index {
            models[..=index].rotate_right(1);
        }
        panels.push(AiProviderModelPanel {
            provider_index,
            provider_id: provider.id,
            provider_name: provider.name,
            is_active_provider,
            override_count,
            models,
        });
    }
    panels.sort_by_key(|panel| !panel.is_active_provider);
    has_models.then_some((panels, total_overrides))
}

pub fn ai_model_context_window_row(
    settings: &PersistedSettings,
    provider_id: &str,
    model: &str,
) -> AiModelContextWindowRow {
    let override_value = settings
        .ai
        .user_context_windows
        .get(provider_id)
        .and_then(|windows| windows.get(model))
        .and_then(serde_json::Value::as_i64);
    let info = model_context_window_info(
        model,
        &settings.ai.model_context_windows,
        Some(provider_id),
        &settings.ai.user_context_windows,
    );
    AiModelContextWindowRow {
        has_override: override_value.is_some(),
        override_value,
        effective_value: info.value,
        source: info.source,
    }
}

pub fn ai_provider_model_row_signature(
    provider_id: &str,
    model: &str,
    override_value: Option<&serde_json::Value>,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    // Model override rows expose provider/model identity and the current
    // override cell, not hidden provider secrets or app-local view state.
    provider_id.hash(&mut hasher);
    model.hash(&mut hasher);
    override_value
        .map(serde_json::Value::to_string)
        .unwrap_or_default()
        .hash(&mut hasher);
    hasher.finish()
}

pub fn ai_provider_card_signature(
    provider: &AiProviderView,
    expanded: bool,
    models_expanded: bool,
    has_key: bool,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    // Provider cards expose public config, expansion state, model count, and
    // key-control visibility. Secret key material intentionally stays out.
    provider.id.hash(&mut hasher);
    provider.name.hash(&mut hasher);
    provider.provider_type.hash(&mut hasher);
    provider.enabled.hash(&mut hasher);
    provider.custom.hash(&mut hasher);
    provider.custom_header_names.hash(&mut hasher);
    provider.base_url.hash(&mut hasher);
    provider.models.len().hash(&mut hasher);
    expanded.hash(&mut hasher);
    models_expanded.hash(&mut hasher);
    has_key.hash(&mut hasher);
    hasher.finish()
}

pub fn ai_update_provider(
    settings: &mut PersistedSettings,
    index: usize,
    update: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>),
) {
    if let Some(provider) = settings
        .ai
        .providers
        .get_mut(index)
        .and_then(serde_json::Value::as_object_mut)
    {
        update(provider);
    }
}

pub fn toggle_string_set(set: &mut HashSet<String>, value: &str) {
    if !set.remove(value) {
        set.insert(value.to_string());
    }
}

pub fn current_time_millis() -> u128 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or_default()
}

pub fn ai_add_acp_agent(settings: &mut PersistedSettings) {
    let now = current_time_millis();
    settings.ai.acp_agents.push(AcpAgentConfig {
        id: format!("acp-agent-{now}"),
        display_name: String::new(),
        plugin_id: None,
        command: String::new(),
        args: Vec::new(),
        env: BTreeMap::new(),
        cwd: None,
        enabled: true,
        auth: AcpAgentAuthState::default(),
        capability_policy: AcpAgentCapabilityPolicy::default(),
        status: AcpAgentRuntimeStatus::default(),
    });
}

pub fn ai_add_acp_agent_preset(settings: &mut PersistedSettings, preset: AcpAgentPreset) {
    let id = ai_unique_acp_agent_id(settings, preset.base_id());
    let template = preset.template();
    // Presets seed editable agent entries; capabilities stay closed until users opt in.
    settings.ai.acp_agents.push(AcpAgentConfig {
        id,
        display_name: template.display_name.to_string(),
        plugin_id: template.plugin_id.map(str::to_string),
        command: template.command.to_string(),
        args: template.args.iter().map(|arg| (*arg).to_string()).collect(),
        env: BTreeMap::new(),
        cwd: None,
        enabled: true,
        auth: AcpAgentAuthState::default(),
        capability_policy: AcpAgentCapabilityPolicy::default(),
        status: AcpAgentRuntimeStatus::default(),
    });
}

fn ai_unique_acp_agent_id(settings: &PersistedSettings, base_id: &str) -> String {
    if !settings
        .ai
        .acp_agents
        .iter()
        .any(|agent| agent.id == base_id)
    {
        return base_id.to_string();
    }
    for suffix in 2usize.. {
        let candidate = format!("{base_id}-{suffix}");
        if !settings
            .ai
            .acp_agents
            .iter()
            .any(|agent| agent.id == candidate)
        {
            return candidate;
        }
    }
    unreachable!("unbounded suffix search should always find a free ACP agent id")
}

pub fn ai_add_acp_plugin_agent(settings: &mut PersistedSettings, plugin_id: &str, name: &str) {
    if settings
        .ai
        .acp_agents
        .iter()
        .any(|agent| agent.plugin_id.as_deref() == Some(plugin_id))
    {
        return;
    }
    // Preserve conversation identity when the built-in OpenCode preset becomes a plugin.
    if plugin_id == "com.oxideterm.acp.opencode" {
        let mut migrated = false;
        for agent in &mut settings.ai.acp_agents {
            if agent.plugin_id.is_none() && agent.command == "opencode" && agent.args == ["acp"] {
                agent.plugin_id = Some(plugin_id.into());
                agent.command.clear();
                agent.args.clear();
                migrated = true;
            }
        }
        if migrated {
            return;
        }
    }
    let id = ai_unique_acp_agent_id(settings, plugin_id);
    settings.ai.acp_agents.push(AcpAgentConfig {
        id,
        display_name: name.into(),
        plugin_id: Some(plugin_id.into()),
        command: String::new(),
        args: Vec::new(),
        env: Default::default(),
        cwd: None,
        enabled: true,
        auth: Default::default(),
        capability_policy: Default::default(),
        status: Default::default(),
    });
}

pub fn ai_delete_acp_agent(settings: &mut PersistedSettings, index: usize) {
    if index >= settings.ai.acp_agents.len() {
        return;
    }
    let removed_id = settings.ai.acp_agents.remove(index).id;
    if settings.ai.active_acp_agent_id.as_deref() == Some(removed_id.as_str()) {
        settings.ai.active_acp_agent_id =
            settings.ai.acp_agents.first().map(|agent| agent.id.clone());
    }
}

pub fn set_ai_model_reasoning_override(
    settings: &mut PersistedSettings,
    provider_id: &str,
    model: &str,
    value: Option<&'static str>,
) {
    let provider_entry = settings
        .ai
        .reasoning_model_overrides
        .entry(provider_id.to_string())
        .or_insert_with(|| serde_json::json!({}));
    let Some(provider_overrides) = provider_entry.as_object_mut() else {
        return;
    };
    match value {
        Some(value) => {
            provider_overrides.insert(model.to_string(), serde_json::json!(value));
        }
        None => {
            provider_overrides.remove(model);
        }
    }
    if provider_overrides.is_empty() {
        settings.ai.reasoning_model_overrides.remove(provider_id);
    }
}

pub fn set_ai_user_context_window(
    settings: &mut PersistedSettings,
    provider_id: &str,
    model: &str,
    value: Option<i64>,
) {
    let provider_entry = settings
        .ai
        .user_context_windows
        .entry(provider_id.to_string())
        .or_insert_with(|| serde_json::json!({}));
    let Some(provider_windows) = provider_entry.as_object_mut() else {
        return;
    };
    match value
        .filter(|value| (MIN_AI_USER_CONTEXT_WINDOW..=MAX_AI_USER_CONTEXT_WINDOW).contains(value))
    {
        Some(value) => {
            provider_windows.insert(model.to_string(), serde_json::json!(value));
        }
        None => {
            provider_windows.remove(model);
        }
    }
    if provider_windows.is_empty() {
        settings.ai.user_context_windows.remove(provider_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn ai_mcp_draft_validation_rejects_duplicates_and_invalid_names() {
        let mut settings = PersistedSettings::default();
        settings.ai.mcp_servers.push(serde_json::json!({
            "id": "existing",
            "name": "existing",
            "transport": "stdio",
            "command": "node",
            "enabled": true
        }));

        let mut draft = AiMcpServerDraft::default();
        draft.name = "new-server".to_string();
        assert!(ai_mcp_draft_valid(&draft, &settings));

        draft.name = "existing".to_string();
        assert!(!ai_mcp_draft_valid(&draft, &settings));

        draft.name = "not allowed".to_string();
        assert!(!ai_mcp_draft_valid(&draft, &settings));
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn ai_mcp_draft_debug_redacts_secret_values() {
        let mut draft = AiMcpServerDraft::default();
        draft.command = "command-secret".to_string();
        draft.args = "positional-secret --api-key=arg-secret".to_string();
        draft.env = vec![("API_KEY".to_string(), "env-secret".to_string())];
        draft.url = "https://url-secret@example.test?token=query-secret".to_string();
        draft.auth_token = "auth-secret".to_string();
        draft.headers = vec![("Authorization".to_string(), "header-secret".to_string())];

        let debug = format!("{draft:?}");

        assert!(debug.contains("<redacted>"));
        assert!(!debug.contains("command-secret"));
        assert!(!debug.contains("positional-secret"));
        assert!(!debug.contains("arg-secret"));
        assert!(!debug.contains("env-secret"));
        assert!(!debug.contains("url-secret"));
        assert!(!debug.contains("query-secret"));
        assert!(!debug.contains("auth-secret"));
        assert!(!debug.contains("header-secret"));
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn ai_mcp_draft_zeroize_clears_all_secret_capable_fields() {
        let mut draft = AiMcpServerDraft::default();
        draft.args = "--token arg-secret".to_string();
        draft.env = vec![("API_KEY".to_string(), "env-secret".to_string())];
        draft.auth_token = "auth-secret".to_string();
        draft.headers = vec![("Authorization".to_string(), "header-secret".to_string())];

        draft.zeroize();

        assert!(draft.args.is_empty());
        assert!(draft.env.is_empty());
        assert!(draft.auth_token.is_empty());
        assert!(draft.headers.is_empty());
    }

    #[test]
    fn ai_tool_policy_group_bulk_toggle_preserves_locked_policy() {
        let mut settings = PersistedSettings::default();
        set_ai_tool_enabled(&mut settings, "run_command", false);

        let groups = ai_tool_policy_groups(&settings);
        let locked_group = groups[0].clone();
        let terminal_group = groups[1].clone();
        assert_eq!(locked_group.state(), AiToolPolicyGroupState::Locked);
        assert_eq!(locked_group.next_bulk_value(), None);
        assert_eq!(
            terminal_group.state(),
            AiToolPolicyGroupState::PartiallyApproved
        );
        assert_eq!(terminal_group.next_bulk_value(), Some(true));

        let disabled_before = settings.ai.tool_use.disabled_tools.clone();
        set_ai_tool_policy_group_approval(&mut settings, &locked_group, false);
        assert_eq!(settings.ai.tool_use.disabled_tools, disabled_before);

        set_ai_tool_policy_group_approval(&mut settings, &terminal_group, true);
        let terminal_group = ai_tool_policy_groups(&settings)[1].clone();
        assert_eq!(terminal_group.state(), AiToolPolicyGroupState::AllApproved);
        assert_eq!(terminal_group.next_bulk_value(), Some(false));
        assert!(ai_tool_is_enabled(&settings, "run_command"));

        set_ai_tool_policy_group_approval(&mut settings, &terminal_group, false);
        assert_eq!(
            ai_tool_policy_groups(&settings)[1].state(),
            AiToolPolicyGroupState::NoneApproved
        );
        assert!(!ai_tool_is_enabled(&settings, "run_command"));
        assert!(!ai_tool_is_enabled(&settings, "send_terminal_input"));

        // Re-enabling one `write_resource` scope when legacy whole-tool `write_resource`
        // is disabled keeps the sibling scope disabled.
        settings
            .ai
            .tool_use
            .disabled_tools
            .push("write_resource".to_string());
        set_ai_tool_enabled(&mut settings, "write_resource:file", true);
        assert!(ai_tool_is_enabled(&settings, "write_resource:file"));
        assert!(!ai_tool_is_enabled(&settings, "write_resource:settings"));
    }

    #[cfg(not(target_family = "wasm"))]
    #[test]
    fn ai_signatures_ignore_mcp_auth_token() {
        let config = oxideterm_ai::McpServerConfig {
            id: "demo".to_string(),
            name: "demo".to_string(),
            transport: McpTransport::Stdio,
            url: None,
            command: Some("node".to_string()),
            args: Vec::new(),
            env: std::collections::HashMap::new(),
            auth_header_name: None,
            auth_header_mode: None,
            headers: std::collections::HashMap::new(),
            enabled: true,
            retry_on_disconnect: false,
            request_timeout_secs: None,
            auth_token: Some("secret-1".to_string()),
        };
        let mut changed_secret = config.clone();
        changed_secret.auth_token = Some("secret-2".to_string());

        assert_eq!(
            ai_mcp_server_signature(&config, None),
            ai_mcp_server_signature(&changed_secret, None)
        );
    }

    #[test]
    fn acp_agent_presets_create_editable_configs_with_unique_ids() {
        let mut settings = PersistedSettings::default();

        ai_add_acp_agent_preset(&mut settings, AcpAgentPreset::ClaudeCode);
        ai_add_acp_agent_preset(&mut settings, AcpAgentPreset::Codex);
        ai_add_acp_agent_preset(&mut settings, AcpAgentPreset::GeminiCli);
        ai_add_acp_agent_preset(&mut settings, AcpAgentPreset::GithubCopilot);
        ai_add_acp_agent_preset(&mut settings, AcpAgentPreset::OpenCode);
        ai_add_acp_agent_preset(&mut settings, AcpAgentPreset::Codex);

        let claude = &settings.ai.acp_agents[0];
        assert_eq!(claude.id, "claude-code");
        assert_eq!(
            claude.plugin_id.as_deref(),
            Some("com.oxideterm.acp.claude-code")
        );
        assert_eq!(claude.command, "");
        assert_eq!(claude.args, Vec::<String>::new());
        assert!(!claude.capability_policy.terminal);

        let codex = &settings.ai.acp_agents[1];
        assert_eq!(codex.id, "codex");
        assert_eq!(codex.plugin_id.as_deref(), Some("com.oxideterm.acp.codex"));
        assert_eq!(codex.command, "");
        assert_eq!(codex.args, Vec::<String>::new());

        let gemini = &settings.ai.acp_agents[2];
        assert_eq!(gemini.id, "gemini-cli");
        assert_eq!(gemini.display_name, "Gemini CLI");
        assert_eq!(gemini.command, "gemini");
        assert_eq!(gemini.args, vec!["--acp".to_string()]);
        assert!(gemini.env.is_empty());

        let copilot = &settings.ai.acp_agents[3];
        assert_eq!(copilot.id, "github-copilot");
        assert_eq!(copilot.command, "copilot");
        assert_eq!(
            copilot.args,
            vec!["--acp".to_string(), "--stdio".to_string()]
        );

        let opencode = &settings.ai.acp_agents[4];
        assert_eq!(opencode.id, "opencode");
        assert_eq!(opencode.display_name, "OpenCode");
        assert_eq!(opencode.command, "opencode");
        assert_eq!(opencode.args, vec!["acp".to_string()]);
        assert!(opencode.env.is_empty());

        assert_eq!(settings.ai.acp_agents[5].id, "codex-2");
    }

    #[test]
    fn installed_acp_registration_preserves_custom_agents_and_deduplicates_plugin_bindings() {
        let mut settings = PersistedSettings::default();
        ai_add_acp_agent(&mut settings);
        settings.ai.acp_agents[0].id = "com.example.agent".into();
        settings.ai.acp_agents[0].command = "custom-command".into();
        ai_add_acp_plugin_agent(&mut settings, "com.example.agent", "Installed Agent");
        settings.ai.acp_agents[1].cwd = Some("/my/project".into());
        settings.ai.acp_agents[1].enabled = false;
        ai_add_acp_plugin_agent(&mut settings, "com.example.agent", "Renamed Plugin");
        assert_eq!(
            settings
                .ai
                .acp_agents
                .iter()
                .map(|agent| (
                    agent.id.as_str(),
                    agent.plugin_id.as_deref(),
                    agent.command.as_str()
                ))
                .collect::<Vec<_>>(),
            [
                ("com.example.agent", None, "custom-command"),
                ("com.example.agent-2", Some("com.example.agent"), ""),
            ]
        );
        assert_eq!(settings.ai.acp_agents[1].display_name, "Installed Agent");
        assert_eq!(
            settings.ai.acp_agents[1].cwd.as_deref(),
            Some("/my/project")
        );
        assert!(!settings.ai.acp_agents[1].enabled);

        ai_add_acp_agent_preset(&mut settings, AcpAgentPreset::OpenCode);
        let index = settings.ai.acp_agents.len() - 1;
        settings.ai.acp_agents[index].cwd = Some("/work/project".into());
        settings.ai.acp_agents[index]
            .capability_policy
            .fs_read_text_file = true;
        settings.ai.active_acp_agent_id = Some("opencode".into());
        ai_add_acp_plugin_agent(&mut settings, "com.oxideterm.acp.opencode", "OpenCode");
        let migrated = &settings.ai.acp_agents[index];
        assert_eq!(migrated.id, "opencode");
        assert_eq!(
            migrated.plugin_id.as_deref(),
            Some("com.oxideterm.acp.opencode")
        );
        assert_eq!(migrated.command, "");
        assert_eq!(migrated.args, Vec::<String>::new());
        assert_eq!(migrated.cwd.as_deref(), Some("/work/project"));
        assert!(migrated.capability_policy.fs_read_text_file);
        assert_eq!(settings.ai.active_acp_agent_id.as_deref(), Some("opencode"));
    }

    #[test]
    fn context_window_input_parser_accepts_units_and_rejects_invalid_values() {
        let cases: &[(&str, Result<Option<i64>, ()>)] = &[
            ("", Ok(None)),
            ("   ", Ok(None)),
            ("128k", Ok(Some(128_000))),
            ("200K", Ok(Some(200_000))),
            ("1m", Ok(Some(1_000_000))),
            ("1.5M", Ok(Some(1_500_000))),
            ("128,000", Ok(Some(128_000))),
            ("131_072", Ok(Some(131_072))),
            (" 64 k ", Ok(Some(64_000))),
            ("1024", Ok(Some(1_024))),
            ("10485760", Ok(Some(10_485_760))),
            // Below minimum, above maximum, negative, non-numeric, or fractional tokens.
            ("0", Err(())),
            ("512", Err(())),
            ("11m", Err(())),
            ("-128k", Err(())),
            ("128.5", Err(())),
            ("1.2345k", Err(())),
            ("k", Err(())),
            ("abc", Err(())),
        ];
        for &(input, expected) in cases {
            assert_eq!(
                parse_ai_context_window_input(input),
                expected,
                "input={input:?}"
            );
        }

        // Lossless input formatting preserves exact values on round-trip.
        assert_eq!(format_ai_context_window_input(128_000), "128K");
        assert_eq!(format_ai_context_window_input(1_000_000), "1M");
        assert_eq!(format_ai_context_window_input(1_500_000), "1.5M");
        assert_eq!(format_ai_context_window_input(131_072), "131072");

        // Compact labels normalize common binary context windows for placeholder copy.
        assert_eq!(format_ai_context_window_label(131_072), "128K");
        assert_eq!(format_ai_context_window_label(1_048_576), "1M");
        assert_eq!(format_ai_context_window_label(200_000), "200K");
        assert_eq!(format_ai_context_window_label(1_500_000), "1.5M");
    }
}

pub const AI_MODEL_REFRESH_MISSING_API_KEY: &str = "__missing_api_key__";

pub struct AiMcpServerDraft {
    pub name: String,
    pub transport: McpTransport,
    pub command: String,
    pub args: String,
    pub env: Vec<(String, String)>,
    pub url: String,
    pub auth_header_name: String,
    pub auth_header_mode: McpAuthHeaderMode,
    pub auth_token: String,
    pub headers: Vec<(String, String)>,
    pub request_timeout_secs: String,
    pub retry_on_disconnect: bool,
    pub show_auth_token: bool,
}

impl Zeroize for AiMcpServerDraft {
    fn zeroize(&mut self) {
        // Arguments, environment values, headers, and tokens may all contain
        // credentials supplied by the user.
        self.name.zeroize();
        self.command.zeroize();
        self.args.zeroize();
        for (key, value) in &mut self.env {
            key.zeroize();
            value.zeroize();
        }
        self.env.clear();
        self.url.zeroize();
        self.auth_header_name.zeroize();
        self.auth_token.zeroize();
        for (key, value) in &mut self.headers {
            key.zeroize();
            value.zeroize();
        }
        self.headers.clear();
        self.request_timeout_secs.zeroize();
        self.retry_on_disconnect = false;
        self.show_auth_token = false;
    }
}

impl ZeroizeOnDrop for AiMcpServerDraft {}

impl Drop for AiMcpServerDraft {
    fn drop(&mut self) {
        self.zeroize();
    }
}

impl fmt::Debug for AiMcpServerDraft {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // MCP drafts may hold auth tokens plus env/header/argument values
        // commonly used for API keys. Keep Debug structural so diagnostics
        // cannot leak them.
        formatter
            .debug_struct("AiMcpServerDraft")
            .field("name", &redacted_if_present(&self.name))
            .field("transport", &self.transport)
            .field("command", &redacted_if_present(&self.command))
            .field("args", &redacted_if_present(&self.args))
            .field("env_entry_count", &self.env.len())
            .field("url", &redacted_if_present(&self.url))
            .field(
                "auth_header_name",
                &redacted_if_present(&self.auth_header_name),
            )
            .field("auth_header_mode", &self.auth_header_mode)
            .field("auth_token", &redacted_if_present(&self.auth_token))
            .field("header_entry_count", &self.headers.len())
            .field("request_timeout_secs", &self.request_timeout_secs)
            .field("retry_on_disconnect", &self.retry_on_disconnect)
            .field("show_auth_token", &self.show_auth_token)
            .finish()
    }
}

fn redacted_if_present(value: &str) -> Option<&'static str> {
    (!value.is_empty()).then_some("<redacted>")
}

impl Default for AiMcpServerDraft {
    fn default() -> Self {
        Self {
            name: String::new(),
            transport: McpTransport::Stdio,
            command: String::new(),
            args: String::new(),
            env: Vec::new(),
            url: String::new(),
            auth_header_name: "Authorization".to_string(),
            auth_header_mode: McpAuthHeaderMode::Bearer,
            auth_token: String::new(),
            headers: Vec::new(),
            request_timeout_secs: oxideterm_ai::DEFAULT_MCP_REQUEST_TIMEOUT_SECS.to_string(),
            retry_on_disconnect: false,
            show_auth_token: false,
        }
    }
}

pub fn ai_mcp_server_signature(
    config: &oxideterm_ai::McpServerConfig,
    snapshot: Option<&oxideterm_ai::McpServerStateSnapshot>,
) -> u64 {
    let mut hasher = DefaultHasher::new();
    // Do not hash auth_token. The visible card is driven by public config,
    // status, endpoint, error text, and tool names.
    config.id.hash(&mut hasher);
    config.name.hash(&mut hasher);
    format!("{:?}", config.transport).hash(&mut hasher);
    config.url.hash(&mut hasher);
    config.command.hash(&mut hasher);
    config.args.hash(&mut hasher);
    config.env.len().hash(&mut hasher);
    config.auth_header_name.hash(&mut hasher);
    config
        .auth_header_mode
        .map(|mode| format!("{mode:?}"))
        .hash(&mut hasher);
    config.headers.len().hash(&mut hasher);
    config.enabled.hash(&mut hasher);
    config.retry_on_disconnect.hash(&mut hasher);
    config.request_timeout_secs.hash(&mut hasher);
    if let Some(snapshot) = snapshot {
        snapshot.status.hash(&mut hasher);
        snapshot.endpoint_url.hash(&mut hasher);
        snapshot.error.hash(&mut hasher);
        snapshot
            .tools
            .iter()
            .for_each(|tool| tool.name.hash(&mut hasher));
    }
    hasher.finish()
}

pub fn ai_mcp_configs(settings: &PersistedSettings) -> Vec<oxideterm_ai::McpServerConfig> {
    settings
        .ai
        .mcp_servers
        .iter()
        .filter_map(|value| serde_json::from_value(value.clone()).ok())
        .collect()
}

pub fn ai_mcp_draft_valid(draft: &AiMcpServerDraft, settings: &PersistedSettings) -> bool {
    let configured_names = ai_mcp_configs(settings)
        .into_iter()
        .map(|server| server.name)
        .collect();
    ai_mcp_draft_valid_for_names(draft, &configured_names)
}

pub fn ai_mcp_draft_valid_for_names(
    draft: &AiMcpServerDraft,
    configured_names: &HashSet<String>,
) -> bool {
    let name = draft.name.trim();
    let timeout_valid = {
        let raw = draft.request_timeout_secs.trim();
        raw.is_empty()
            || raw.parse::<u64>().is_ok_and(|secs| {
                (oxideterm_ai::MIN_MCP_REQUEST_TIMEOUT_SECS
                    ..=oxideterm_ai::MAX_MCP_REQUEST_TIMEOUT_SECS)
                    .contains(&secs)
            })
    };
    timeout_valid
        && !name.is_empty()
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
        && !configured_names.contains(name)
}

pub fn ai_mcp_transport_label(transport: McpTransport) -> String {
    match transport {
        McpTransport::Stdio => "stdio",
        McpTransport::StreamableHttp | McpTransport::Sse => "Streamable HTTP",
        McpTransport::LegacySse => "Legacy SSE",
    }
    .to_string()
}

pub fn ai_mcp_transport_value(transport: McpTransport) -> &'static str {
    match transport {
        McpTransport::Stdio => "stdio",
        McpTransport::StreamableHttp | McpTransport::Sse => "streamable-http",
        McpTransport::LegacySse => "legacy-sse",
    }
}

pub fn ai_mcp_auth_mode_value(mode: McpAuthHeaderMode) -> &'static str {
    match mode {
        McpAuthHeaderMode::Bearer => "bearer",
        McpAuthHeaderMode::Raw => "raw",
        McpAuthHeaderMode::None => "none",
    }
}

pub struct AiProviderKeyStatusDelivery {
    pub provider_id: String,
    pub has_key: bool,
}

#[cfg(not(target_family = "wasm"))]
pub struct AiModelRefreshDelivery {
    pub index: usize,
    pub provider_id: String,
    pub generation: u64,
    pub result: Result<ProviderModelRefresh, String>,
}
