use crate::{AiProviderTemplate, AiProviderView};

pub const AI_PROVIDER_TEMPLATES: &[AiProviderTemplate] = &[
    AiProviderTemplate {
        provider_type: "openai_compatible",
        label_key: "settings_view.ai.provider_template_openai_compatible",
        base_url: "https://",
        initial_models: &[],
    },
    AiProviderTemplate {
        provider_type: "deepseek",
        label_key: "settings_view.ai.provider_template_deepseek",
        base_url: "https://api.deepseek.com",
        initial_models: &["deepseek-flash", "deepseek-v4-pro"],
    },
    AiProviderTemplate {
        provider_type: "kimi",
        label_key: "settings_view.ai.provider_template_kimi",
        base_url: "https://api.moonshot.cn/v1",
        initial_models: &["kimi-k3"],
    },
    AiProviderTemplate {
        provider_type: "glm",
        label_key: "settings_view.ai.provider_template_glm",
        base_url: "https://open.bigmodel.cn/api/paas/v4",
        initial_models: &[
            "glm-5.2",
            "glm-5.1",
            "glm-5-turbo",
            "glm-5",
            "glm-4.7",
            "glm-4.6",
            "glm-4.5-air",
            "glm-4.5-airx",
            "glm-4.5-flash",
            "glm-4-flash-250414",
            "glm-4-flashx-250414",
        ],
    },
    AiProviderTemplate {
        provider_type: "mimo",
        label_key: "settings_view.ai.provider_template_mimo",
        base_url: "https://api.xiaomimimo.com/v1",
        initial_models: &["mimo-v2.6-pro", "mimo-v2.6-flash"],
    },
    AiProviderTemplate {
        provider_type: "openai",
        label_key: "settings_view.ai.provider_template_openai",
        base_url: "https://api.openai.com/v1",
        initial_models: &["gpt-4o-mini"],
    },
    AiProviderTemplate {
        provider_type: "xai",
        label_key: "settings_view.ai.provider_template_xai",
        base_url: "https://api.x.ai/v1",
        initial_models: &["grok-4.6"],
    },
    AiProviderTemplate {
        provider_type: "anthropic",
        label_key: "settings_view.ai.provider_template_anthropic",
        base_url: "https://api.anthropic.com",
        initial_models: &["claude-sonnet-4-20250514"],
    },
    AiProviderTemplate {
        provider_type: "gemini",
        label_key: "settings_view.ai.provider_template_gemini",
        base_url: "https://generativelanguage.googleapis.com/v1beta",
        initial_models: &["gemini-2.0-flash"],
    },
    AiProviderTemplate {
        provider_type: "ollama",
        label_key: "settings_view.ai.provider_template_ollama",
        base_url: "http://localhost:11434",
        initial_models: &[],
    },
];

pub fn provider_template_by_type(provider_type: &str) -> AiProviderTemplate {
    AI_PROVIDER_TEMPLATES
        .iter()
        .copied()
        .find(|template| template.provider_type == provider_type)
        .unwrap_or(AI_PROVIDER_TEMPLATES[0])
}

pub fn provider_views(providers: &[serde_json::Value]) -> Vec<AiProviderView> {
    providers.iter().filter_map(provider_view).collect()
}

pub fn provider_view(value: &serde_json::Value) -> Option<AiProviderView> {
    let id = provider_id(value)?;
    let provider_type =
        provider_string(value, "type").unwrap_or_else(|| "openai_compatible".to_string());
    let headers = value
        .get("headers")
        .and_then(serde_json::Value::as_object)
        .map(|map| {
            let mut entries = map
                .iter()
                .filter_map(|(key, value)| {
                    let key = key.trim();
                    let value = value.as_str()?.trim();
                    (!key.is_empty() && !value.is_empty())
                        .then(|| (key.to_string(), value.to_string()))
                })
                .collect::<Vec<_>>();
            entries.sort_by(|a, b| a.0.cmp(&b.0));
            crate::types::AiCustomHeaders(entries)
        })
        .unwrap_or_default();
    Some(AiProviderView {
        api_protocol: match value.get("apiProtocol") {
            Some(value) => serde_json::from_value(value.clone()).ok()?,
            None if provider_type == "xai" => crate::AiApiProtocol::Responses,
            None => crate::AiApiProtocol::default(),
        },
        custom: id.starts_with("custom-"),
        id,
        provider_type,
        name: provider_string(value, "name").unwrap_or_else(|| "Provider".to_string()),
        base_url: provider_string(value, "baseUrl").unwrap_or_default(),
        models: value
            .get("models")
            .and_then(|models| models.as_array())
            .map(|models| {
                models
                    .iter()
                    .filter_map(|model| model.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default(),
        enabled: value
            .get("enabled")
            .and_then(|enabled| enabled.as_bool())
            .unwrap_or(true),
        headers,
    })
}

/// Headers that control transport framing or routing and must not be overridden by provider config.
pub fn is_protected_provider_header(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "host" | "content-length" | "transfer-encoding" | "connection" | "content-type"
    )
}

/// Return true when `name` and `value` are valid non-empty HTTP header fields
/// and `name` is not reserved for transport framing or routing.
pub fn is_valid_provider_header(name: &str, value: &str) -> bool {
    let name = name.trim();
    let value = value.trim();
    !name.is_empty()
        && !value.is_empty()
        && !is_protected_provider_header(name)
        && name.bytes().all(is_http_token_byte)
        && value
            .bytes()
            .all(|b| b == b'\t' || (0x20..=0x7E).contains(&b))
}

fn is_http_token_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

/// Insert or replace a validated custom HTTP header on a provider JSON object.
pub fn set_provider_header(
    providers: &mut [serde_json::Value],
    index: usize,
    provider_id_expected: &str,
    name: &str,
    value: &str,
) -> bool {
    let name = name.trim();
    let value = value.trim();
    if !is_valid_provider_header(name, value) {
        return false;
    }
    let Some(object) = providers
        .get_mut(index)
        .and_then(serde_json::Value::as_object_mut)
    else {
        return false;
    };
    if object.get("id").and_then(serde_json::Value::as_str) != Some(provider_id_expected) {
        return false;
    }
    let map = object
        .entry("headers")
        .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
    if !map.is_object() {
        *map = serde_json::Value::Object(serde_json::Map::new());
    }
    if let Some(headers) = map.as_object_mut() {
        headers.retain(|existing, _| !existing.eq_ignore_ascii_case(name));
        headers.insert(
            name.to_string(),
            serde_json::Value::String(value.to_string()),
        );
        return true;
    }
    false
}

/// Remove a custom HTTP header (case-insensitive) from a provider JSON object.
pub fn remove_provider_header(
    providers: &mut [serde_json::Value],
    index: usize,
    provider_id_expected: &str,
    name: &str,
) -> bool {
    let Some(object) = providers
        .get_mut(index)
        .and_then(serde_json::Value::as_object_mut)
    else {
        return false;
    };
    if object.get("id").and_then(serde_json::Value::as_str) != Some(provider_id_expected) {
        return false;
    }
    let Some(headers) = object
        .get_mut("headers")
        .and_then(serde_json::Value::as_object_mut)
    else {
        return false;
    };
    let before = headers.len();
    headers.retain(|existing, _| !existing.eq_ignore_ascii_case(name.trim()));
    let removed = headers.len() != before;
    let is_empty = headers.is_empty();
    if is_empty {
        object.remove("headers");
    }
    removed
}

pub fn provider_id(value: &serde_json::Value) -> Option<String> {
    provider_string(value, "id")
}

pub fn provider_string(value: &serde_json::Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(|value| value.as_str())
        .map(str::to_string)
}

pub fn update_provider(
    providers: &mut [serde_json::Value],
    index: usize,
    update: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>),
) {
    let Some(value) = providers.get_mut(index) else {
        return;
    };
    if let Some(object) = value.as_object_mut() {
        update(object);
    }
}

pub fn active_provider_view<'a>(
    providers: &'a [AiProviderView],
    active_id: Option<&str>,
) -> Option<&'a AiProviderView> {
    providers
        .iter()
        .find(|provider| Some(provider.id.as_str()) == active_id)
}

pub fn active_model_selection(active_model: Option<&str>) -> Option<String> {
    active_model
        .filter(|model| !model.trim().is_empty())
        .map(str::to_string)
}

pub fn generated_provider_id(provider_type: &str, now_ms: u128) -> String {
    format!("custom-{provider_type}-{now_ms}")
}

pub fn new_provider_from_template(
    template: AiProviderTemplate,
    id: String,
    name: String,
    now_ms: u128,
) -> serde_json::Value {
    let models = template
        .initial_models
        .iter()
        .map(|model| (*model).to_string())
        .collect::<Vec<_>>();

    let mut provider = serde_json::json!({
        "id": id,
        "type": template.provider_type,
        "name": name,
        "baseUrl": template.base_url,
        "models": models,
        "enabled": true,
        "createdAt": now_ms,
    });
    if template.provider_type == "xai" {
        provider["apiProtocol"] = serde_json::json!(crate::AiApiProtocol::Responses);
    }
    provider
}
