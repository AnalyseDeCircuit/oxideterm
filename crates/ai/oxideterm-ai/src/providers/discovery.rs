use std::{collections::HashMap, time::Duration};

use anyhow::{Context, Result, anyhow};
use futures_util::future::join_all;
use serde_json::Value;
use zeroize::Zeroizing;

use crate::{AiProviderView, ContextWindowSource, ProviderModelRefresh, model_context_window_info};

use super::discovery_http::fetch_provider_models_payload;
pub(crate) use super::discovery_http::{
    ANTHROPIC_VERSION, api_key_required_ref, gemini_api_base_url, looks_like_html_response,
    openai_compatible_candidates, parse_provider_json, url_encode_component,
};
pub(crate) use super::discovery_models::{parse_provider_context_windows, parse_provider_models};

const OLLAMA_SHOW_TIMEOUT: Duration = Duration::from_secs(2);
const OLLAMA_MAX_WILD_MODELS_QUERY: usize = 20;

pub async fn fetch_provider_models(
    provider: AiProviderView,
    api_key: Option<Zeroizing<String>>,
    custom_headers: Option<&crate::SharedAiProviderHeaders>,
) -> Result<ProviderModelRefresh> {
    let client = crate::provider_proxy::client(Some(&provider.id), custom_headers).await?;
    let provider_type = provider.provider_type.as_str();
    let (payload, ()) = tokio::join!(
        fetch_provider_models_payload(&client, &provider, api_key.as_ref(), custom_headers),
        crate::context_window_catalog::refresh_for_discovery(),
    );
    let payload =
        payload.with_context(|| format!("failed to refresh models for {}", provider.name))?;
    // Custom endpoints can expose models outside OpenAI's naming conventions.
    let model_list_type = if provider_type == "openai"
        && !reqwest::Url::parse(provider.base_url.trim())
            .is_ok_and(|url| url.host_str() == Some("api.openai.com"))
    {
        "openai_compatible"
    } else {
        provider_type
    };
    let models = parse_provider_models(model_list_type, &payload);
    if models.is_empty() {
        return Err(anyhow!("model refresh returned no models"));
    }
    let mut context_windows = parse_provider_context_windows(provider_type, &payload);
    if provider_type == "ollama" {
        augment_ollama_context_windows(
            &client,
            &provider.base_url,
            &models,
            &mut context_windows,
            custom_headers,
        )
        .await;
    }
    Ok(ProviderModelRefresh {
        models,
        context_windows,
    })
}

async fn augment_ollama_context_windows(
    client: &reqwest::Client,
    base_url: &str,
    models: &[String],
    context_windows: &mut HashMap<String, i64>,
    custom_headers: Option<&crate::SharedAiProviderHeaders>,
) {
    let mut wild_models = Vec::new();
    for model in models {
        if context_windows.contains_key(model) {
            continue;
        }
        if let Some(context_window) = ollama_static_context_window(model) {
            context_windows.insert(model.clone(), context_window);
        } else {
            wild_models.push(model.clone());
        }
    }

    let show_url = format!("{}/api/show", base_url.trim().trim_end_matches('/'));
    let lookups = wild_models
        .into_iter()
        .take(OLLAMA_MAX_WILD_MODELS_QUERY)
        .map(|model| {
            fetch_ollama_show_context_window(client, show_url.clone(), model, custom_headers)
        });
    for result in join_all(lookups).await.into_iter().flatten() {
        context_windows.insert(result.0, result.1);
    }
}

fn ollama_static_context_window(model: &str) -> Option<i64> {
    let empty = serde_json::Map::new();
    let info = model_context_window_info(model, &empty, None, &empty);
    matches!(
        info.source,
        ContextWindowSource::Pattern | ContextWindowSource::Name
    )
    .then_some(info.value)
}

async fn fetch_ollama_show_context_window(
    client: &reqwest::Client,
    show_url: String,
    model: String,
    custom_headers: Option<&crate::SharedAiProviderHeaders>,
) -> Option<(String, i64)> {
    // Tauri treats /api/show enrichment as best-effort; failed or slow
    // lookups must not fail model refresh.
    let request = client
        .post(show_url)
        .timeout(super::discovery_http::MODEL_REFRESH_TIMEOUT)
        .json(&serde_json::json!({ "name": model }));
    let request = crate::provider_headers::apply_custom_headers(request, custom_headers).ok()?;
    let response = tokio::time::timeout(OLLAMA_SHOW_TIMEOUT, request.send())
        .await
        .ok()?
        .ok()?;
    if !response.status().is_success() {
        return None;
    }
    let body = response.text().await.ok()?;
    let payload: Value = serde_json::from_str(&body).ok()?;
    ollama_show_context_window(&payload).map(|context_window| (model, context_window))
}

pub(crate) fn ollama_show_context_window(payload: &Value) -> Option<i64> {
    let positive = |value: &Value| value.as_i64().filter(|n| *n > 0);
    let info = &payload["model_info"];
    positive(&info["general.context_length"])
        .or_else(|| positive(&info["context_length"]))
        .or_else(|| {
            info.as_object()?
                .iter()
                .filter(|(key, _)| key.ends_with(".context_length"))
                .find_map(|(_, value)| positive(value))
        })
        .or_else(|| positive(&payload["parameters"]["num_ctx"]))
}

#[test]
fn ollama_architecture_limit_precedes_parameter_fallback() {
    let payload = serde_json::json!({
        "model_info": {"general.context_length": 0, "qwen2.context_length": 65536},
        "parameters": {"num_ctx": 4096}
    });
    assert_eq!(ollama_show_context_window(&payload), Some(65_536));
}
