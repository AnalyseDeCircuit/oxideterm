use std::{collections::HashMap, sync::LazyLock};

use parking_lot::RwLock;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::context_window::VALID_CONTEXT_WINDOW;

#[derive(Default, Serialize, Deserialize)]
pub struct ModelsDevCatalog {
    fetched_at_epoch_secs: u64,
    models: HashMap<String, i64>,
    provider_models: HashMap<String, HashMap<String, i64>>,
}

const DIRECT: &[&str] = &[
    "openai",
    "anthropic",
    "google",
    "deepseek",
    "xai",
    "mistral",
    "moonshotai",
    "zhipuai",
    "alibaba",
    "minimax",
    "cohere",
    "meta",
];

pub fn parse_models_dev_catalog(payload: &Value) -> ModelsDevCatalog {
    let mut catalog = ModelsDevCatalog::default();
    let Some(providers) = payload.as_object() else {
        return catalog;
    };
    // Resolve collisions independently of the upstream JSON object order.
    let mut providers: Vec<_> = providers.iter().collect();
    providers.sort_by_key(|(name, _)| {
        (
            DIRECT
                .iter()
                .position(|p| *p == name.as_str())
                .unwrap_or(DIRECT.len()),
            *name,
        )
    });
    for (provider, entry) in providers {
        let Some(models) = entry["models"].as_object() else {
            continue;
        };
        let mut scoped = HashMap::new();
        for (key, model) in models {
            let Some(limit) = model["limit"]["context"]
                .as_i64()
                .filter(|n| VALID_CONTEXT_WINDOW.contains(n))
            else {
                continue;
            };
            let id = model["id"]
                .as_str()
                .unwrap_or(key)
                .trim()
                .to_ascii_lowercase();
            if id.is_empty() {
                continue;
            }
            scoped.insert(id.clone(), limit);
            if let Some((_, bare)) = id.rsplit_once('/') {
                catalog.models.entry(bare.into()).or_insert(limit);
            }
            catalog.models.entry(id.clone()).or_insert(limit);
            let normalized_key = key.trim().to_ascii_lowercase();
            if !normalized_key.is_empty() && normalized_key != id {
                scoped.entry(normalized_key.clone()).or_insert(limit);
                catalog.models.entry(normalized_key).or_insert(limit);
            }
        }
        if !scoped.is_empty() {
            catalog
                .provider_models
                .insert(provider.to_ascii_lowercase(), scoped);
        }
    }
    catalog
}

impl ModelsDevCatalog {
    pub fn lookup(&self, provider_id: Option<&str>, model_id: &str) -> Option<i64> {
        static DATE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"-(?:[0-9]{8}|[0-9]{4}-[0-9]{2}-[0-9]{2})$").unwrap());
        let provider = provider_id.unwrap_or_default().to_ascii_lowercase();
        // Settings assigns custom-<type>-<timestamp> to template instances.
        let provider = provider
            .strip_prefix("custom-")
            .and_then(|s| s.rsplit_once('-'))
            .filter(|(_, stamp)| stamp.parse::<u128>().is_ok())
            .map_or(provider.as_str(), |(name, _)| name);
        let scoped = self.provider_models.get(match provider {
            "gemini" => "google",
            "kimi" => "moonshotai",
            "glm" => "zhipuai",
            other => other,
        });
        let find = |id: &str| {
            scoped
                .and_then(|models| models.get(id))
                .or_else(|| self.models.get(id))
                .copied()
                .filter(|n| VALID_CONTEXT_WINDOW.contains(n))
        };
        let id = model_id.trim().to_ascii_lowercase();
        if let Some(limit) = find(&id) {
            return Some(limit);
        }
        let mut bare = id.as_str();
        if let Some((_, suffix)) = id.rsplit_once('/') {
            bare = suffix;
            if let Some(limit) = find(bare) {
                return Some(limit);
            }
        }
        if let Some((base, "free" | "beta" | "extended" | "thinking")) = bare.rsplit_once(':') {
            bare = base;
            if let Some(limit) = find(base) {
                return Some(limit);
            }
        }
        find(&bare[..DATE.find(bare)?.start()])
    }
}

static CATALOG: LazyLock<RwLock<ModelsDevCatalog>> = LazyLock::new(|| {
    #[cfg(not(target_family = "wasm"))]
    let initial = native::load().unwrap_or_default();
    #[cfg(target_family = "wasm")]
    let initial = ModelsDevCatalog::default();
    RwLock::new(initial)
});

pub(crate) fn lookup(provider_id: Option<&str>, model_id: &str) -> Option<i64> {
    CATALOG.read().lookup(provider_id, model_id)
}

#[cfg(not(target_family = "wasm"))]
pub(crate) use native::refresh_for_discovery;
#[cfg(not(target_family = "wasm"))]
pub use native::{
    models_dev_catalog_sync_allowed, refresh_models_dev_catalog_if_stale,
    set_models_dev_catalog_sync_policy,
};

#[cfg(not(target_family = "wasm"))]
mod native {
    use std::{
        io::Read,
        path::PathBuf,
        sync::atomic::{AtomicBool, Ordering},
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    use anyhow::{Result, ensure};
    use flate2::read::GzDecoder;

    use super::{CATALOG, ModelsDevCatalog, parse_models_dev_catalog};

    const MAX_BYTES: usize = 16 * 1024 * 1024;
    static REFRESHING: AtomicBool = AtomicBool::new(false);
    static CATALOG_SYNC_ENABLED: AtomicBool = AtomicBool::new(false);
    static OFFLINE_MODE: AtomicBool = AtomicBool::new(false);

    /// Controls whether outbound `models.dev` catalog refreshes are allowed.
    /// Defaults to disabled (opt-in) and is always blocked in Offline Mode;
    /// already-cached local catalog data remains readable either way.
    pub fn set_models_dev_catalog_sync_policy(enabled: bool, offline: bool) {
        CATALOG_SYNC_ENABLED.store(enabled, Ordering::Release);
        OFFLINE_MODE.store(offline, Ordering::Release);
    }

    pub fn models_dev_catalog_sync_allowed() -> bool {
        let offline = oxideterm_settings::offline_mode_env_override()
            .unwrap_or_else(|| OFFLINE_MODE.load(Ordering::Acquire));
        CATALOG_SYNC_ENABLED.load(Ordering::Acquire) && !offline
    }

    struct RefreshGuard;

    impl Drop for RefreshGuard {
        fn drop(&mut self) {
            REFRESHING.store(false, Ordering::Release);
        }
    }

    fn path() -> Result<PathBuf> {
        Ok(oxideterm_settings::data_directory_info()?
            .path
            .join("ai_model_catalog_cache.json"))
    }

    pub(super) fn load() -> Result<ModelsDevCatalog> {
        let file = std::fs::File::open(path()?)?;
        ensure!(
            file.metadata()?.len() <= MAX_BYTES as u64,
            "oversized catalog cache"
        );
        Ok(serde_json::from_reader(std::io::BufReader::new(file))?)
    }

    fn now() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    }

    pub(crate) async fn refresh_for_discovery() {
        if !models_dev_catalog_sync_allowed() {
            return;
        }
        let empty = CATALOG.read().models.is_empty();
        // The runtime owns the bounded download even if discovery finishes first.
        let task = tokio::spawn(refresh_models_dev_catalog_if_stale(false));
        if empty {
            let _ = tokio::time::timeout(Duration::from_secs(2), task).await;
        }
    }

    pub async fn refresh_models_dev_catalog_if_stale(force: bool) -> Result<bool> {
        if !models_dev_catalog_sync_allowed() {
            return Ok(false);
        }
        if REFRESHING.swap(true, Ordering::AcqRel) {
            return Ok(false);
        }
        let guard = RefreshGuard;
        if !force {
            let catalog = CATALOG.read();
            if !catalog.models.is_empty()
                && now()
                    .checked_sub(catalog.fetched_at_epoch_secs)
                    .is_some_and(|age| age < 86_400)
            {
                return Ok(false);
            }
        }
        let mut response = oxideterm_network_proxy::application_http_client_builder()?
            .timeout(Duration::from_secs(20))
            .build()?
            .get("https://models.dev/api.json")
            .header(reqwest::header::ACCEPT_ENCODING, "gzip")
            .send()
            .await?
            .error_for_status()?;
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            ensure!(
                chunk.len() <= MAX_BYTES - body.len(),
                "oversized catalog response"
            );
            body.extend_from_slice(&chunk);
        }
        tokio::task::spawn_blocking(move || -> Result<bool> {
            let _guard = guard;
            if body.starts_with(&[0x1f, 0x8b]) {
                let mut decoded = Vec::new();
                GzDecoder::new(body.as_slice())
                    .take(MAX_BYTES as u64 + 1)
                    .read_to_end(&mut decoded)?;
                ensure!(decoded.len() <= MAX_BYTES, "oversized decompressed catalog");
                body = decoded;
            }
            let mut catalog = parse_models_dev_catalog(&serde_json::from_slice(&body)?);
            ensure!(!catalog.models.is_empty(), "empty models.dev catalog");
            catalog.fetched_at_epoch_secs = now();
            let bytes = serde_json::to_vec(&catalog)?;
            *CATALOG.write() = catalog;
            oxideterm_atomic_file::durable_write(&path()?, &bytes)?;
            Ok(true)
        })
        .await?
    }
}

#[test]
fn catalog_prefers_provider_then_canonical_limits_and_normalizes_aliases() {
    let catalog = parse_models_dev_catalog(&serde_json::json!({
        "a-router": {"models": {
            "route": {"id": "vendor/Example", "limit": {"context": 8192}},
            "other": {"id": "vendor/Only", "limit": {"context": 16384}},
            "bad": {"limit": {"context": 10_485_761}}
        }},
        "google": {"models": {"example": {"limit": {"context": 32768}}}},
        "moonshotai": {"models": {"example": {"limit": {"context": 65536}}}},
        "zhipuai": {"models": {"example": {"limit": {"context": 131072}}}}
    }));
    for (provider, id, expected) in [
        (Some("a-router"), "VENDOR/example", Some(8192)),
        (Some("gemini"), "EXAMPLE", Some(32768)),
        (Some("custom-kimi-123"), "example", Some(65536)),
        (Some("glm"), "example", Some(131072)),
        (None, "example", Some(32768)),
        (None, "Only", Some(16384)),
        (None, "other/example-20261215:free", Some(32768)),
        (None, "example-2026-12-15", Some(32768)),
        (None, "example:unknown", None),
        (None, "bad", None),
    ] {
        assert_eq!(catalog.lookup(provider, id), expected, "{provider:?}/{id}");
    }
}

#[cfg(not(target_family = "wasm"))]
#[tokio::test]
async fn catalog_refresh_skips_network_when_disabled_or_offline() {
    struct RestorePolicy;
    impl Drop for RestorePolicy {
        fn drop(&mut self) {
            set_models_dev_catalog_sync_policy(false, false);
        }
    }

    let _restore = RestorePolicy;
    // Opt-in disabled: never fetches even when online and forced.
    set_models_dev_catalog_sync_policy(false, false);
    assert!(!models_dev_catalog_sync_allowed());
    assert!(!refresh_models_dev_catalog_if_stale(true).await.unwrap());

    // Opt-in enabled but Offline Mode active: still skips network.
    set_models_dev_catalog_sync_policy(true, true);
    assert!(!models_dev_catalog_sync_allowed());
    assert!(!refresh_models_dev_catalog_if_stale(true).await.unwrap());
}
