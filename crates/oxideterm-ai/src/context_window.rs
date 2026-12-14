use std::{collections::HashMap, sync::LazyLock};

use parking_lot::RwLock;
use regex::Regex;

pub const DEFAULT_CONTEXT_WINDOW: i64 = 128_000;
pub(crate) const VALID_CONTEXT_WINDOW: std::ops::RangeInclusive<i64> = 1_024..=10_485_760;

type ModelWindows = HashMap<String, i64>;
static LEARNED: LazyLock<RwLock<HashMap<String, ModelWindows>>> = LazyLock::new(Default::default);

pub fn record_learned_context_window(provider_id: Option<&str>, model_id: &str, tokens: i64) {
    if VALID_CONTEXT_WINDOW.contains(&tokens) && !model_id.is_empty() {
        LEARNED
            .write()
            .entry(provider_id.unwrap_or_default().into())
            .or_default()
            .insert(model_id.into(), tokens);
    }
}

pub fn learned_context_window(provider_id: Option<&str>, model_id: &str) -> Option<i64> {
    let windows = LEARNED.read();
    let lookup = |provider: &str| windows.get(provider)?.get(model_id).copied();
    provider_id.and_then(lookup).or_else(|| lookup(""))
}

pub fn parse_context_window_from_error(message: &str) -> Option<i64> {
    // Bind the number to a limit label or the right-hand side of a comparison.
    static LIMIT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?ix)
            (?:
                \b(?:max(?:imum)?\s+context\s+(?:length|window|limit)
                    |context\s+(?:window|limit)
                    |maximum\s+number\s+of\s+tokens\s+allowed
                    |exceeds\s+the\s+limit)
                \s*(?:is\b|of\b|[:=])?\s*\(?\s*([0-9][0-9,]*)\b
              | \btokens\s*>\s*([0-9][0-9,]*)\s+(?:tokens\s+)?maximum\b
            )",
        )
        .unwrap()
    });
    let captures = LIMIT.captures(message)?;
    let number = captures.get(1).or_else(|| captures.get(2))?.as_str();
    if number.len() > 10 {
        return None;
    }
    if number.contains(',') {
        let mut groups = number.split(',');
        if groups.next()?.len() > 3 || groups.any(|group| group.len() != 3) {
            return None;
        }
    }
    number
        .replace(',', "")
        .parse()
        .ok()
        .filter(|n| VALID_CONTEXT_WINDOW.contains(n))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContextWindowSource {
    User,
    Learned,
    Api,
    Catalog,
    Pattern,
    Name,
    Default,
}

impl ContextWindowSource {
    pub fn i18n_key(self) -> &'static str {
        match self {
            Self::User => "settings_view.ai.ctx_source_user",
            Self::Learned => "settings_view.ai.ctx_source_learned",
            Self::Api => "settings_view.ai.ctx_source_api",
            Self::Catalog => "settings_view.ai.ctx_source_catalog",
            Self::Pattern => "settings_view.ai.ctx_source_pattern",
            Self::Name => "settings_view.ai.ctx_source_name",
            Self::Default => "settings_view.ai.ctx_source_default",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ModelContextWindowInfo {
    pub value: i64,
    pub source: ContextWindowSource,
}

static MODEL_CONTEXT_WINDOWS: LazyLock<Vec<(Regex, i64)>> = LazyLock::new(|| {
    [
        // https://docs.x.ai/developers/grok-4-6
        (r"^grok-4\.6($|-)", 500_000),
        (r"gpt-4\.1", 1_048_576),
        (r"o[3-9][-.]|o[3-9]$", 200_000),
        (r"o[1-2][-.]|o[1-2]$", 200_000),
        (r"gpt-4o-mini", 128_000),
        (r"gpt-4-turbo|gpt-4o", 128_000),
        (r"gpt-4-32k", 32_768),
        (r"gpt-4($|[^o-])", 8_192),
        (r"gpt-3\.5-turbo-16k", 16_384),
        (r"gpt-3\.5", 4_096),
        (r"claude-4|claude-3\.7|claude-3\.6", 200_000),
        (r"claude-3|claude-sonnet|claude-opus|claude-haiku", 200_000),
        (r"claude-2", 100_000),
        (r"claude", 200_000),
        (r"gemini-2\.5|gemini-2|gemini-1\.5", 1_048_576),
        (r"gemini", 128_000),
        (r"llama-?4", 1_048_576),
        (r"llama-?3\.1|llama-?3\.2|llama-?3\.3", 128_000),
        (r"llama-?3", 8_192),
        (r"llama", 4_096),
        (r"mistral-large|mistral-medium", 128_000),
        (r"mixtral", 32_000),
        (r"mistral", 32_000),
        (r"qwen-?3|qwen3|qwen-?2\.5|qwen2\.5|qwen-max", 128_000),
        (r"qwen", 32_000),
        (r"deepseek-v4|^deepseek-flash$", 1_048_576),
        (r"deepseek-v3|deepseek-r1", 128_000),
        (r"deepseek", 128_000),
        (r"kimi-k3", 1_000_000),
        (r"kimi-k2\.7-code|kimi-k2\.6|kimi-k2\.5", 256_000),
        (r"moonshot", 128_000),
        (
            r"^mimo-v2\.6-(?:pro(?:-ultraspeed)?|flash)$|^mimo-v2\.5(?:-pro)?$",
            1_000_000,
        ),
        (r"glm-5\.2", 1_000_000),
        (r"glm-5\.1|glm-5(?:-turbo)?|glm-4\.7|glm-4\.6", 200_000),
        (r"glm-4\.5", 128_000),
        (r"glm-4", 128_000),
        (r"glm", 32_000),
        (r"ernie", 8_192),
        (r"doubao", 128_000),
        (r"minimax|abab", 245_760),
        (r"command-r", 128_000),
        (r"command", 4_096),
        (r"yi-large|yi-lightning", 32_000),
        (r"yi", 4_000),
    ]
    .into_iter()
    .map(|(pattern, tokens)| {
        (
            Regex::new(pattern).expect("Tauri context-window pattern should compile"),
            tokens,
        )
    })
    .collect()
});

static CONTEXT_WINDOW_IN_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:^|[-_./:])(\d+)k").unwrap());

pub fn model_context_window_info(
    model_id: &str,
    cached_context_windows: &serde_json::Map<String, serde_json::Value>,
    provider_id: Option<&str>,
    user_context_windows: &serde_json::Map<String, serde_json::Value>,
) -> ModelContextWindowInfo {
    resolve_context_window(
        model_id,
        cached_context_windows,
        provider_id,
        user_context_windows,
        || crate::context_window_catalog::lookup(provider_id, model_id),
    )
}

fn resolve_context_window(
    model_id: &str,
    cached_context_windows: &serde_json::Map<String, serde_json::Value>,
    provider_id: Option<&str>,
    user_context_windows: &serde_json::Map<String, serde_json::Value>,
    catalog: impl FnOnce() -> Option<i64>,
) -> ModelContextWindowInfo {
    if let Some(value) = provider_context_window(user_context_windows, provider_id, model_id)
        .filter(|value| *value > 0)
    {
        return ModelContextWindowInfo {
            value,
            source: ContextWindowSource::User,
        };
    }

    if let Some(value) = learned_context_window(provider_id, model_id) {
        return ModelContextWindowInfo {
            value,
            source: ContextWindowSource::Learned,
        };
    }

    if let Some(value) = provider_context_window(cached_context_windows, provider_id, model_id)
        .filter(|value| *value > 0)
    {
        return ModelContextWindowInfo {
            value,
            source: ContextWindowSource::Api,
        };
    }

    if let Some(value) = catalog() {
        return ModelContextWindowInfo {
            value,
            source: ContextWindowSource::Catalog,
        };
    }

    let lower = model_id.to_lowercase();
    for (pattern, value) in MODEL_CONTEXT_WINDOWS.iter() {
        if pattern.is_match(&lower) {
            return ModelContextWindowInfo {
                value: *value,
                source: ContextWindowSource::Pattern,
            };
        }
    }

    if let Some(value) = extract_context_window_from_model_name(&lower) {
        return ModelContextWindowInfo {
            value,
            source: ContextWindowSource::Name,
        };
    }

    ModelContextWindowInfo {
        value: DEFAULT_CONTEXT_WINDOW,
        source: ContextWindowSource::Default,
    }
}

pub fn model_context_window(
    model_id: &str,
    cached_context_windows: &serde_json::Map<String, serde_json::Value>,
    provider_id: Option<&str>,
    user_context_windows: &serde_json::Map<String, serde_json::Value>,
) -> i64 {
    model_context_window_info(
        model_id,
        cached_context_windows,
        provider_id,
        user_context_windows,
    )
    .value
}

pub fn extract_context_window_from_model_name(model_id: &str) -> Option<i64> {
    let mut best = None;
    for captures in CONTEXT_WINDOW_IN_NAME.captures_iter(model_id) {
        let Some(full_match) = captures.get(0) else {
            continue;
        };
        // Tauri uses a trailing lookahead here. Rust regex does not support
        // lookahead, so keep the separator unconsumed and check the boundary
        // manually to preserve overlapping matches such as `32k-128k`.
        let has_tauri_boundary = model_id[full_match.end()..]
            .chars()
            .next()
            .is_none_or(|ch| matches!(ch, '-' | '_' | '.' | '/' | ':' | '@'));
        if !has_tauri_boundary {
            continue;
        }
        let Some(number) = captures
            .get(1)
            .and_then(|value| value.as_str().parse::<i64>().ok())
        else {
            continue;
        };
        let tokens = number.saturating_mul(1024);
        if (1024..=4 * 1024 * 1024).contains(&tokens) && best.is_none_or(|best| tokens > best) {
            best = Some(tokens);
        }
    }
    best
}

fn provider_context_window(
    windows: &serde_json::Map<String, serde_json::Value>,
    provider_id: Option<&str>,
    model_id: &str,
) -> Option<i64> {
    windows
        .get(provider_id?)
        .and_then(serde_json::Value::as_object)
        .and_then(|provider| provider.get(model_id))
        .and_then(serde_json::Value::as_i64)
}

#[test]
fn overflow_limits_exclude_prompt_counts_and_invalid_ranges() {
    for (error, expected) in [
        (
            "Maximum context length is 131072 tokens. However, your messages resulted in 150000 tokens",
            Some(131_072),
        ),
        ("maximum context length of 32,768 tokens", Some(32_768)),
        (
            "prompt is too long: 215000 tokens > 200000 maximum",
            Some(200_000),
        ),
        (
            "input token count (1500000) exceeds the maximum number of tokens allowed (1048576)",
            Some(1_048_576),
        ),
        ("context window is 65536", Some(65_536)),
        (
            "request context length is 150000 and exceeds the limit of 128000",
            Some(128_000),
        ),
        ("prompt is too long: 215000 tokens", None),
        (
            "maximum context length is 1023 tokens; requested 23000",
            None,
        ),
        ("context window is 10,485,761", None),
    ] {
        assert_eq!(parse_context_window_from_error(error), expected, "{error}");
    }
}

#[test]
fn context_resolution_prioritizes_scoped_evidence_over_inference() {
    use ContextWindowSource::*;
    use serde_json::json;

    let model = "fixture-llama-16k";
    let provider = Some("fixture-server");
    let user = json!({"fixture-server": {(model): 3072}});
    let api = json!({"fixture-server": {(model): 6144}});
    let catalog = crate::parse_models_dev_catalog(&json!({
        "fixture-server": {"models": {(model): {"limit": {"context": 12288}}}}
    }));
    let empty = serde_json::Map::new();
    let resolve = |id: &str, api: &_, user: &_, use_catalog: bool| {
        let info = resolve_context_window(id, api, provider, user, || {
            if use_catalog {
                catalog.lookup(provider, id)
            } else {
                None
            }
        });
        (info.source, info.value)
    };
    assert_eq!(
        resolve("fixture-unknown", &empty, &empty, false),
        (Default, 128_000)
    );
    assert_eq!(
        resolve("fixture-16k", &empty, &empty, false),
        (Name, 16_384)
    );
    assert_eq!(resolve(model, &empty, &empty, false), (Pattern, 4096));
    assert_eq!(resolve(model, &empty, &empty, true), (Catalog, 12288));
    let api = api.as_object().unwrap();
    assert_eq!(resolve(model, api, &empty, true), (Api, 6144));
    record_learned_context_window(None, model, 5120);
    record_learned_context_window(provider, model, 4096);
    assert_eq!(learned_context_window(Some("other"), model), Some(5120));
    assert_eq!(resolve(model, api, &empty, true), (Learned, 4096));
    assert_eq!(
        resolve(model, api, user.as_object().unwrap(), true),
        (User, 3072)
    );
}
