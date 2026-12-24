use std::{collections::HashMap, fmt, sync::Arc};

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::{
    policy::{AiPolicySafetyMode, AiToolUsePolicy},
    profiles::AiExecutionBackend,
};

/// Shares one zeroizing provider-key buffer across related request rounds.
///
/// Cloning this handle never duplicates the secret bytes. The buffer is
/// zeroized when the final request/configuration owner releases it.
#[derive(Clone)]
pub struct SharedAiProviderKey(Arc<Zeroizing<String>>);

impl SharedAiProviderKey {
    pub fn new(api_key: Zeroizing<String>) -> Self {
        Self(Arc::new(api_key))
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for SharedAiProviderKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SharedAiProviderKey(<redacted>)")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AiProviderTemplate {
    pub provider_type: &'static str,
    pub label_key: &'static str,
    pub base_url: &'static str,
    pub initial_models: &'static [&'static str],
}

/// Custom provider HTTP headers whose values are always redacted in `Debug`.
#[derive(Clone, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AiCustomHeaders(pub Vec<(String, String)>);

impl std::ops::Deref for AiCustomHeaders {
    type Target = [(String, String)];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl fmt::Debug for AiCustomHeaders {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_list()
            .entries(self.0.iter().map(|(key, _)| (key.as_str(), "[redacted]")))
            .finish()
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AiProviderView {
    pub id: String,
    pub provider_type: String,
    pub name: String,
    pub base_url: String,
    pub models: Vec<String>,
    pub enabled: bool,
    pub custom: bool,
    #[serde(default)]
    pub api_protocol: AiApiProtocol,
    #[serde(default)]
    pub headers: AiCustomHeaders,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProviderModelRefresh {
    pub models: Vec<String>,
    pub context_windows: HashMap<String, i64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ModelSelectorProviderProbe {
    Disabled,
    ImplicitKey { endpoint: Option<&'static str> },
    StoredKey,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ModelSelectorProviderGroup {
    pub provider: AiProviderView,
    pub visible_models: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AiChatRole {
    User,
    Assistant,
    System,
    Tool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AiChatMessage {
    pub id: String,
    pub role: AiChatRole,
    pub content: String,
    pub timestamp_ms: i64,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub context: Option<String>,
    #[serde(default)]
    pub thinking_content: Option<String>,
    #[serde(default)]
    pub is_streaming: bool,
    #[serde(default)]
    pub metadata: Option<AiChatMessageMetadata>,
    #[serde(default)]
    pub tool_call_id: Option<String>,
    #[serde(default)]
    pub tool_calls: Vec<serde_json::Value>,
    #[serde(default)]
    pub turn: Option<serde_json::Value>,
    #[serde(default)]
    pub transcript_ref: Option<serde_json::Value>,
    #[serde(default)]
    pub summary_ref: Option<serde_json::Value>,
    #[serde(default)]
    pub branches: Option<AiMessageBranches>,
    #[serde(default)]
    pub suggestions: Vec<AiFollowUpSuggestion>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AiFollowUpSuggestion {
    pub icon: String,
    pub text: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiHistoryRange {
    pub branch_id: String,
    pub first_message_id: Option<String>,
    pub last_message_id: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiMessageBranches {
    pub total: usize,
    pub active_index: usize,
    #[serde(default)]
    pub tails: HashMap<usize, Vec<AiChatMessage>>,
    #[serde(default)]
    pub refs: HashMap<usize, AiHistoryRange>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiChatMessageMetadata {
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub original_count: Option<usize>,
    #[serde(default, rename = "compactedAt")]
    pub compacted_at_ms: Option<i64>,
    #[serde(default)]
    pub original_messages: Option<Vec<AiChatMessage>>,
    #[serde(default)]
    pub original_ref: Option<AiHistoryRange>,
    #[serde(default)]
    pub original_user_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<crate::AiImageAttachment>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AiConversation {
    pub id: String,
    pub title: String,
    pub messages: Vec<AiChatMessage>,
    pub created_at_ms: i64,
    pub updated_at_ms: i64,
    pub origin: String,
    pub profile_id: Option<String>,
    #[serde(default)]
    pub message_count: usize,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub session_metadata: Option<serde_json::Value>,
    #[serde(default = "default_messages_loaded")]
    pub messages_loaded: bool,
    // Keep additive fields at the end because MessagePack stores structs positionally.
    #[serde(default)]
    pub turn_count: usize,
    #[serde(default)]
    pub archived: bool,
}

fn default_messages_loaded() -> bool {
    true
}

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct AiChatState {
    #[serde(default)]
    pub conversations: Vec<AiConversation>,
    #[serde(default)]
    pub active_conversation_id: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiToolCall {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

impl AiToolCall {
    pub fn from_value(value: &serde_json::Value) -> Option<Self> {
        let id = value.get("id").and_then(serde_json::Value::as_str)?;
        let name = value
            .get("name")
            .and_then(serde_json::Value::as_str)
            .or_else(|| {
                value
                    .get("function")
                    .and_then(|function| function.get("name"))
                    .and_then(serde_json::Value::as_str)
            })?;
        let arguments = value
            .get("arguments")
            .and_then(serde_json::Value::as_str)
            .or_else(|| {
                value
                    .get("function")
                    .and_then(|function| function.get("arguments"))
                    .and_then(serde_json::Value::as_str)
            })
            .unwrap_or_default();
        Some(Self {
            id: id.to_string(),
            name: name.to_string(),
            arguments: arguments.to_string(),
        })
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

#[derive(Clone, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AiToolChoice {
    #[default]
    Auto,
    None,
    Required,
    Named(String),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiApiProtocol {
    #[default]
    ChatCompletions,
    Responses,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AiCompactionPolicy {
    pub auto_compact: bool,
    pub threshold_percent: u8,
    pub prune_old_tool_outputs: bool,
}

impl Default for AiCompactionPolicy {
    fn default() -> Self {
        Self {
            auto_compact: true,
            threshold_percent: 80,
            prune_old_tool_outputs: true,
        }
    }
}

impl AiCompactionPolicy {
    pub fn normalized_threshold_percent(self) -> u8 {
        self.threshold_percent.clamp(50, 95)
    }

    pub fn threshold_ratio(self) -> f32 {
        f32::from(self.normalized_threshold_percent()) / 100.0
    }
}

#[derive(Clone)]
pub struct AiChatStreamConfig {
    pub compaction: AiCompactionPolicy,
    pub input_usage: crate::AiInputUsage,
    pub image_input: crate::AiImageInput,
    pub omit_history_images: bool,
    pub api_protocol: AiApiProtocol,
    pub execution_backend: AiExecutionBackend,
    pub provider_id: Option<String>,
    pub acp_agent_id: Option<String>,
    pub acp_session_id: Option<String>,
    pub acp_config_selection: Option<crate::AcpSessionConfigSelection>,
    pub provider_type: String,
    pub base_url: String,
    pub model: String,
    pub api_key: Option<SharedAiProviderKey>,
    pub headers: AiCustomHeaders,
    pub max_response_tokens: Option<i64>,
    pub reasoning_effort: Option<String>,
    pub safety_mode: AiPolicySafetyMode,
    pub profile_id: Option<String>,
    /// Already-scoped, redacted memory selected at the application boundary.
    pub memory_context: Option<String>,
    /// Entry identifiers used for local usage accounting; never sent to providers.
    pub memory_entry_ids: Vec<String>,
    /// Stable per-conversation cache routing key for providers that support it.
    pub prompt_cache_key: Option<String>,
    pub tool_policy: AiToolUsePolicy,
    pub tools: Vec<AiToolDefinition>,
    pub tool_choice: AiToolChoice,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AiStreamEvent {
    Usage {
        input_tokens: Option<u64>,
        output_tokens: Option<u64>,
        cache_read_tokens: Option<u64>,
        cache_write_tokens: Option<u64>,
    },
    Content(String),
    Thinking(String),
    /// Opaque provider metadata that must survive a provider-owned replay.
    ProviderResponsePart {
        provider_type: String,
        part: serde_json::Value,
    },
    ToolCall {
        id: String,
        name: String,
        arguments: String,
    },
    ToolCallComplete {
        id: String,
        name: String,
        arguments: String,
    },
    Done,
    Error(String),
}

impl AiChatStreamConfig {
    pub fn uses_responses(&self) -> bool {
        self.api_protocol == AiApiProtocol::Responses
            && matches!(
                self.provider_type.as_str(),
                "openai" | "openai_compatible" | "xai"
            )
    }

    pub fn response_state_key(&self) -> String {
        use sha2::{Digest, Sha256};
        // Bind opaque state to the endpoint and model without retaining a URL in metadata.
        let mut identity = Sha256::new();
        for part in [
            self.provider_id.as_deref().unwrap_or_default(),
            &self.provider_type,
            &self.base_url,
            &self.model,
        ] {
            identity.update((part.len() as u64).to_le_bytes());
            identity.update(part.as_bytes());
        }
        format!("responses:{:x}", identity.finalize())
    }
}

/// An allowlist of transport categories, never remote error text.
pub fn stream_error_label(error: &str) -> Option<&'static str> {
    let error = provider_http_error(error).map_or(error, |(code, _)| code);
    match error {
        "ai_image_model_unsupported" => Some("ai.images.model_unavailable"),
        "ai_image_missing" => Some("ai.images.missing"),
        "ai_image_request_limit" => Some("ai.images.request_limit"),
        "agent_compaction_failed" => Some("settings_view.ai.agent_compaction_failed"),
        "agent_context_full" => Some("settings_view.ai.agent_context_full"),
        "ai_stream_interrupted" => Some("settings_view.ai.stream_interrupted"),
        "ai_output_incomplete" => Some("settings_view.ai.output_incomplete"),
        "ai_tool_round_limit" => Some("settings_view.ai.tool_round_limit"),
        "agent_history_unavailable" => Some("ai.tool_use.recovery.history"),
        "agent_context_unavailable" => Some("ai.tool_use.recovery.context"),
        "agent_delivery_failed" | "agent_tool_interrupted" | "agent_execution_failed" => {
            Some("ai.tool_use.recovery.interrupted")
        }
        "agent_reply_interrupted" => Some("ai.tool_use.recovery.reply"),
        "agent_no_progress" => Some("ai.tool_use.recovery.stalled"),
        "ai_tool_calls_per_round_limit" => Some("settings_view.ai.tool_calls_per_round_limit"),
        "stream_failed" => Some("settings_view.ai.stream_failed"),
        "chat_rejected" => Some("settings_view.ai.chat_rejected"),
        "chat_endpoint" => Some("settings_view.ai.chat_endpoint"),
        "chat_timeout" => Some("settings_view.ai.chat_timeout"),
        "chat_network" => Some("settings_view.ai.chat_network"),
        "chat_balance" => Some("settings_view.ai.chat_balance"),
        "chat_thinking_context" => Some("settings_view.ai.chat_thinking_context"),
        "chat_invalid_stream" => Some("settings_view.ai.chat_invalid_stream"),
        "responses_failed" => Some("settings_view.ai.responses_failed"),
        "responses_auth" | "chat_auth" => Some("settings_view.ai.responses_auth"),
        "responses_endpoint" => Some("settings_view.ai.responses_endpoint"),
        "responses_timeout" => Some("settings_view.ai.responses_timeout"),
        "responses_rate_limit" | "chat_rate_limit" => Some("settings_view.ai.responses_rate_limit"),
        "responses_unavailable" | "chat_unavailable" => {
            Some("settings_view.ai.responses_unavailable")
        }
        "responses_rejected" => Some("settings_view.ai.responses_rejected"),
        "responses_tool_context" => Some("settings_view.ai.responses_tool_context"),
        "responses_model_unavailable" | "chat_model_unavailable" => {
            Some("settings_view.ai.responses_model_unavailable")
        }
        "responses_context_limit" | "chat_context_limit" => {
            Some("settings_view.ai.responses_context_limit")
        }
        "responses_invalid_stream" => Some("settings_view.ai.responses_invalid_stream"),
        "responses_network" => Some("settings_view.ai.responses_network"),
        "responses_incomplete_limit" => Some("settings_view.ai.responses_incomplete_limit"),
        "responses_incomplete_filter" => Some("settings_view.ai.responses_incomplete_filter"),
        "responses_incomplete" | "chat_aborted" => Some("settings_view.ai.responses_incomplete"),
        "responses_disconnected" => Some("settings_view.ai.responses_disconnected"),
        _ => None,
    }
}

fn provider_http_error(error: &str) -> Option<(&str, u16)> {
    let (code, status) = error.split_once(':')?;
    if !(code.starts_with("responses_") || code.starts_with("chat_"))
        || status.len() != 3
        || !status.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let status = status.parse().ok()?;
    (300..=599).contains(&status).then_some((code, status))
}

pub fn stream_error_http_status(error: &str) -> Option<u16> {
    stream_error_label(error)?;
    provider_http_error(error).map(|(_, status)| status)
}
