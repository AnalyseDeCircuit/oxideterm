use std::collections::HashMap;

use serde_json::Value;

pub(crate) fn parse_provider_models(provider_type: &str, payload: &Value) -> Vec<String> {
    let models = match provider_type {
        "gemini" => payload
            .get("models")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|model| {
                model
                    .get("supportedGenerationMethods")
                    .and_then(Value::as_array)
                    .is_some_and(|methods| {
                        methods
                            .iter()
                            .any(|method| method.as_str() == Some("generateContent"))
                    })
            })
            .filter_map(|model| {
                model
                    .get("name")
                    .and_then(Value::as_str)
                    .map(|name| name.strip_prefix("models/").unwrap_or(name).to_string())
            })
            .collect::<Vec<_>>(),
        "ollama" => payload
            .get("models")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|model| {
                model
                    .get("name")
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .collect::<Vec<_>>(),
        "openai_compatible" | "deepseek" | "kimi" | "glm" | "xai" | "mimo" => {
            openai_compatible_model_values(payload)
                .filter_map(|model| {
                    model
                        .get("id")
                        .or_else(|| model.get("key"))
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
                .filter(|model| !model.is_empty())
                .filter(|model| {
                    provider_type != "mimo" || (!model.contains("-tts") && !model.contains("-asr"))
                })
                .collect::<Vec<_>>()
        }
        "openai" => payload
            .get("data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|model| model.get("id").and_then(Value::as_str).map(str::to_string))
            .filter(|id| {
                id.starts_with("gpt-")
                    || id.starts_with("chatgpt-")
                    || (id.starts_with('o')
                        && id.chars().nth(1).is_some_and(|ch| ch.is_ascii_digit()))
                    || id.contains("turbo")
                    || id.contains("chat")
            })
            .collect::<Vec<_>>(),
        "anthropic" => payload
            .get("data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|model| model.get("id").and_then(Value::as_str).map(str::to_string))
            .filter(|id| id.starts_with("claude-"))
            .collect::<Vec<_>>(),
        _ => payload
            .get("data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|model| model.get("id").and_then(Value::as_str).map(str::to_string))
            .collect::<Vec<_>>(),
    };
    let mut models = models;
    if models.is_empty() && provider_type == "openai" {
        models = payload
            .get("data")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|model| model.get("id").and_then(Value::as_str).map(str::to_string))
            .collect();
    }
    models.sort();
    models
}

fn openai_compatible_model_values(payload: &Value) -> impl Iterator<Item = &Value> {
    payload
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| payload.get("models").and_then(Value::as_array))
        .into_iter()
        .flatten()
}

fn extract_model_context_window(model: &Value) -> Option<i64> {
    [
        &model["context_window"],
        &model["context_length"],
        &model["inputTokenLimit"],
        &model["input_token_limit"],
        &model["max_model_len"],
        &model["max_context_length"],
        &model["max_input_tokens"],
        &model["n_ctx"],
        &model["top_provider"]["context_length"],
        &model["limit"]["context"],
        &model["limits"]["context"],
        &model["limits"]["max_input_tokens"],
    ]
    .into_iter()
    .filter_map(Value::as_i64)
    .find(|n| crate::context_window::VALID_CONTEXT_WINDOW.contains(n))
}

pub(crate) fn parse_provider_context_windows(
    provider_type: &str,
    payload: &Value,
) -> HashMap<String, i64> {
    openai_compatible_model_values(payload)
        .filter_map(|model| {
            let id = match provider_type {
                "gemini" => {
                    let name = model["name"].as_str()?;
                    name.strip_prefix("models/").unwrap_or(name)
                }
                "ollama" => model["name"].as_str()?,
                _ => model["id"].as_str().or_else(|| model["key"].as_str())?,
            };
            Some((id.to_owned(), extract_model_context_window(model)?))
        })
        .collect()
}
