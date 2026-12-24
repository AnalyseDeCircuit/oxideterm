use std::collections::{BTreeMap, HashSet};

use anyhow::{Result, anyhow, ensure};
use parking_lot::RwLock;
use reqwest::{
    RequestBuilder,
    header::{HeaderName, HeaderValue},
};
use zeroize::Zeroizing;

use super::{SharedAiProviderHeaders, is_valid_provider_header, is_valid_provider_header_name};
use crate::AiProviderKeyStore;

type Headers = BTreeMap<String, Zeroizing<String>>;

// A provider's headers share one keychain record. Serialize edits and prevent
// an older in-flight read from repopulating the cache after a replacement.
static RECORDS: RwLock<()> = RwLock::new(());

fn read(provider_id: &str) -> Result<Headers> {
    let Some(raw) = AiProviderKeyStore::headers_store().get_local_secret(provider_id)? else {
        return Ok(Headers::new());
    };
    let entries: Headers =
        serde_json::from_str(&raw).map_err(|_| anyhow!("Invalid provider header record"))?;
    let mut seen = HashSet::new();
    for (name, value) in &entries {
        ensure!(
            is_valid_provider_header(name, value) && seen.insert(name.to_ascii_lowercase()),
            "Invalid stored provider header"
        );
    }
    Ok(entries)
}

fn write(provider_id: &str, entries: &Headers) -> Result<()> {
    let store = AiProviderKeyStore::headers_store();
    if entries.is_empty() {
        return store.delete_local_secret(provider_id);
    }
    let raw = Zeroizing::new(
        serde_json::to_string(entries).map_err(|_| anyhow!("Cannot encode provider headers"))?,
    );
    store.store_local_secret(provider_id, raw)
}

pub fn save_header(provider_id: &str, name: &str, value: Zeroizing<String>) -> Result<()> {
    let name = name.trim();
    ensure!(
        is_valid_provider_header(name, &value),
        "Invalid provider header"
    );
    let _guard = RECORDS.write();
    let mut entries = read(provider_id)?;
    entries.retain(|key, _| !key.eq_ignore_ascii_case(name));
    entries.insert(name.to_owned(), value);
    write(provider_id, &entries)
}

pub fn delete_header(provider_id: &str, name: &str) -> Result<()> {
    let _guard = RECORDS.write();
    let mut entries = read(provider_id)?;
    entries.retain(|key, _| !key.eq_ignore_ascii_case(name.trim()));
    write(provider_id, &entries)
}

pub fn delete_all_headers(provider_id: &str) -> Result<()> {
    let _guard = RECORDS.write();
    AiProviderKeyStore::headers_store().delete_local_secret(provider_id)
}

pub fn load_headers(
    provider_id: &str,
    expected_names: &[String],
) -> Result<Option<SharedAiProviderHeaders>> {
    if expected_names.is_empty() {
        return Ok(None);
    }
    let _guard = RECORDS.read();
    let mut entries = read(provider_id)?;
    // Settings can remove a name before the local secret is retired.
    let mut expected = HashSet::new();
    for name in expected_names {
        ensure!(
            is_valid_provider_header_name(name),
            "Invalid provider header name"
        );
        expected.insert(name.to_ascii_lowercase());
    }
    entries.retain(|name, _| expected.contains(&name.to_ascii_lowercase()));
    ensure!(
        entries.len() == expected.len(),
        "Provider headers unavailable"
    );
    Ok(Some(SharedAiProviderHeaders::new(
        entries.into_iter().collect(),
    )))
}

pub fn apply_custom_headers(
    mut builder: RequestBuilder,
    headers: Option<&SharedAiProviderHeaders>,
) -> Result<RequestBuilder> {
    if let Some(headers) = headers {
        for (name, value) in headers.iter() {
            ensure!(
                is_valid_provider_header(name, value),
                "Invalid provider header"
            );
            let name = HeaderName::from_bytes(name.as_bytes())?;
            let mut value = HeaderValue::from_bytes(value.as_bytes())?;
            value.set_sensitive(true);
            builder = builder.header(name, value);
        }
    }
    Ok(builder)
}
