use std::{fmt, sync::Arc};

use serde_json::Value;
use zeroize::Zeroizing;

#[cfg(not(target_family = "wasm"))]
mod runtime;
#[cfg(not(target_family = "wasm"))]
pub use runtime::{
    apply_custom_headers, delete_all_headers, delete_header, load_headers, save_header,
};

#[derive(Clone)]
pub struct SharedAiProviderHeaders(Arc<[(String, Zeroizing<String>)]>);

impl SharedAiProviderHeaders {
    pub fn new(entries: Vec<(String, Zeroizing<String>)>) -> Self {
        Self(entries.into())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }
}

impl fmt::Debug for SharedAiProviderHeaders {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SharedAiProviderHeaders(<redacted>)")
    }
}

pub fn is_protected_provider_header(name: &str) -> bool {
    [
        "host",
        "content-length",
        "transfer-encoding",
        "connection",
        "content-type",
        "te",
        "trailer",
        "upgrade",
        "proxy-authorization",
        "authorization",
        "x-api-key",
        "anthropic-version",
    ]
    .iter()
    .any(|protected| name.trim().eq_ignore_ascii_case(protected))
}

pub fn is_valid_provider_header_name(name: &str) -> bool {
    (1..=128).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
        && !is_protected_provider_header(name)
}

pub fn is_valid_provider_header_value(value: &str) -> bool {
    value.len() <= 4096
        && !value.trim().is_empty()
        && value.bytes().all(|b| matches!(b, b'\t' | b' '..=b'~'))
}

pub fn is_valid_provider_header(name: &str, value: &str) -> bool {
    is_valid_provider_header_name(name) && is_valid_provider_header_value(value)
}

const NAMES: &str = "customHeaderNames";

pub fn read_provider_header_names(provider: &Value) -> Vec<String> {
    let mut names = Vec::<String>::new();
    if let Some(entries) = provider.get(NAMES).and_then(Value::as_array) {
        for name in entries.iter().filter_map(Value::as_str) {
            if is_valid_provider_header_name(name)
                && !names.iter().any(|n| n.eq_ignore_ascii_case(name))
            {
                names.push(name.to_owned());
            }
        }
    }
    names
}

pub fn add_provider_header_name(provider: &mut Value, name: &str) -> bool {
    let name = name.trim();
    if !provider.is_object() || !is_valid_provider_header_name(name) {
        return false;
    }
    let mut names = read_provider_header_names(provider);
    if let Some(old) = names.iter_mut().find(|n| n.eq_ignore_ascii_case(name)) {
        *old = name.to_owned();
    } else {
        names.push(name.to_owned());
    }
    provider[NAMES] = Value::from(names);
    true
}

pub fn remove_provider_header_name(provider: &mut Value, name: &str) -> bool {
    let mut names = read_provider_header_names(provider);
    let before = names.len();
    names.retain(|n| !n.eq_ignore_ascii_case(name.trim()));
    if names.len() == before {
        return false;
    }
    if names.is_empty() {
        provider.as_object_mut().unwrap().remove(NAMES);
    } else {
        provider[NAMES] = Value::from(names);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn provider_header_limits_and_names_only_metadata() {
        for name in [
            "",
            "X:Bad",
            "X Bad",
            "X-ü",
            "Host",
            "Content-Length",
            "Transfer-Encoding",
            "Connection",
            "Content-Type",
            "TE",
            "Trailer",
            "Upgrade",
            "Proxy-Authorization",
            "AUTHORIZATION",
            "X-Api-Key",
            "Anthropic-Version",
            &"a".repeat(129),
        ] {
            assert!(!is_valid_provider_header_name(name), "{name}");
        }
        assert!(is_valid_provider_header("!#$%&'*+-.^_`|~Az09", "a \t~"));
        assert!(is_valid_provider_header(
            &"a".repeat(128),
            &"b".repeat(4096)
        ));
        for value in [
            "",
            " \t",
            "a\r",
            "\nb",
            "a\0",
            "x\x7f",
            "é",
            &"x".repeat(4097),
        ] {
            assert!(!is_valid_provider_header_value(value));
        }

        let mut provider =
            json!({"id":"a","customHeaderNames":["X-Tenant-Id","x-tenant-id","Host","bad:",42]});
        assert_eq!(read_provider_header_names(&provider), ["X-Tenant-Id"]);
        assert!(!add_provider_header_name(&mut provider, " Authorization "));
        assert!(add_provider_header_name(&mut provider, " x-tenant-id "));
        assert!(add_provider_header_name(&mut provider, "X-Custom-Routing"));
        assert_eq!(
            provider,
            json!({"id":"a","customHeaderNames":["x-tenant-id","X-Custom-Routing"]})
        );
        assert!(remove_provider_header_name(&mut provider, "X-TENANT-ID"));
        assert_eq!(provider[NAMES], json!(["X-Custom-Routing"]));
        assert!(remove_provider_header_name(
            &mut provider,
            "x-custom-routing"
        ));
        assert_eq!(provider, json!({"id":"a"}));
    }

    #[test]
    fn provider_header_debug_hides_values() {
        let headers = SharedAiProviderHeaders::new(vec![(
            "X-Tenant-Id".into(),
            Zeroizing::new("synthetic-private-value".into()),
        )]);
        assert_eq!(
            format!("{headers:?}"),
            "SharedAiProviderHeaders(<redacted>)"
        );
        let mut provider = json!({"id":"test"});
        for (name, _) in headers.iter() {
            add_provider_header_name(&mut provider, name);
        }
        assert_eq!(
            provider,
            json!({"id":"test", "customHeaderNames":["X-Tenant-Id"]})
        );
    }
}
