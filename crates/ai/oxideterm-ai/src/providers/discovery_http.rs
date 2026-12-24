use anyhow::{Result, anyhow};
use serde_json::Value;
use zeroize::Zeroizing;

use crate::AiProviderView;

pub(crate) const ANTHROPIC_VERSION: &str = "2023-06-01";

pub(super) const MODEL_REFRESH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

/// Attach validated user-configured provider headers, marking values sensitive so
/// reqwest diagnostics and tracing never emit them.
pub(crate) fn apply_custom_headers(
    mut request: reqwest::RequestBuilder,
    headers: &[(String, String)],
) -> reqwest::RequestBuilder {
    for (name, value) in headers {
        let name = name.trim();
        let value = value.trim();
        if !super::is_valid_provider_header(name, value) {
            continue;
        }
        if let (Ok(header_name), Ok(mut header_value)) = (
            reqwest::header::HeaderName::from_bytes(name.as_bytes()),
            reqwest::header::HeaderValue::from_str(value),
        ) {
            header_value.set_sensitive(true);
            request = request.header(header_name, header_value);
        }
    }
    request
}

pub(crate) async fn fetch_provider_models_payload(
    client: &reqwest::Client,
    provider: &AiProviderView,
    api_key: Option<&Zeroizing<String>>,
) -> Result<Value> {
    let provider_type = provider.provider_type.as_str();
    match provider_type {
        "xai" => {
            api_key_required_ref(provider_type, api_key.map(|key| key.as_str()))?;
            fetch_openai_compatible_json(
                client,
                MODEL_REFRESH_TIMEOUT,
                &provider.base_url,
                "/language-models",
                api_key,
                &provider.headers,
                "xAI language model list",
            )
            .await
        }
        "anthropic" => {
            let api_key =
                api_key_required_ref(provider_type, api_key.map(|api_key| api_key.as_str()))?;
            // The key is owned by Zeroizing until the request is built. Reqwest
            // must copy it into an HTTP header to match Tauri's provider API
            // request path, and native never persists this value in settings.
            let request = apply_custom_headers(
                client
                    .get(provider_models_url(provider_type, &provider.base_url)?)
                    .header("x-api-key", api_key)
                    .header("anthropic-version", ANTHROPIC_VERSION),
                &provider.headers,
            );
            let body = send_text(request).await?;
            parse_provider_json(&body, "Anthropic model list")
        }
        "gemini" => {
            let api_key =
                api_key_required_ref(provider_type, api_key.map(|api_key| api_key.as_str()))?;
            // Keep the API key out of our own URL strings; reqwest owns the
            // query parameter only for the outgoing request.
            let request = apply_custom_headers(
                client
                    .get(gemini_models_url(&provider.base_url)?)
                    .query(&[("key", api_key)]),
                &provider.headers,
            );
            let body = send_text(request).await?;
            parse_provider_json(&body, "Gemini model list")
        }
        "ollama" => {
            let request = apply_custom_headers(
                client.get(provider_models_url(provider_type, &provider.base_url)?),
                &provider.headers,
            );
            let body = send_text(request).await.map_err(|_| {
                anyhow!("Cannot connect to Ollama. Make sure Ollama is running (ollama serve).")
            })?;
            parse_provider_json(&body, "Ollama model list")
        }
        _ => {
            fetch_openai_compatible_json(
                client,
                MODEL_REFRESH_TIMEOUT,
                &provider.base_url,
                "/models",
                api_key,
                &provider.headers,
                if provider_type == "openai" {
                    "OpenAI model list"
                } else {
                    "OpenAI-compatible model list"
                },
            )
            .await
        }
    }
}

async fn send_text(request: reqwest::RequestBuilder) -> Result<String> {
    let response = request
        .timeout(MODEL_REFRESH_TIMEOUT)
        .send()
        .await
        .map_err(|error| {
            anyhow::Error::new(error.without_url()).context("model refresh request failed")
        })?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(anyhow!("model refresh failed with HTTP {status}"));
    }
    Ok(body)
}

pub(crate) fn parse_provider_json(body: &str, context: &str) -> Result<Value> {
    serde_json::from_str(body).map_err(|error| {
        if looks_like_html_response(body) {
            anyhow!(
                "{context} returned HTML instead of JSON. Check the provider Base URL; OpenAI-compatible endpoints usually end with /v1."
            )
        } else {
            anyhow!("{context} returned invalid JSON: {error}")
        }
    })
}

/// Provider base URLs are user input and may carry credentials in userinfo or
/// query parameters. Error text from here reaches a user-visible toast, so only
/// the scheme, host, port, and path survive.
pub(crate) fn redacted_endpoint(url: &str) -> String {
    if let Ok(mut parsed) = reqwest::Url::parse(url) {
        let _ = parsed.set_username("");
        let _ = parsed.set_password(None);
        parsed.set_query(None);
        parsed.set_fragment(None);
        return parsed.to_string();
    }
    // Unparseable candidates never reached the network; keep the shape only.
    url.split(['?', '#'])
        .next()
        .and_then(|head| head.rsplit('@').next())
        .unwrap_or_default()
        .to_string()
}

fn provider_http_error_message(url: &str, status: reqwest::StatusCode) -> String {
    format!("{} returned HTTP {status}", redacted_endpoint(url))
}

pub(crate) async fn fetch_openai_compatible_json(
    client: &reqwest::Client,
    timeout: std::time::Duration,
    base_url: &str,
    path: &str,
    api_key: Option<&Zeroizing<String>>,
    custom_headers: &[(String, String)],
    context: &str,
) -> Result<Value> {
    let candidates = openai_compatible_candidates(base_url, path);
    let mut errors = Vec::new();
    for (index, url) in candidates.iter().enumerate() {
        let mut request = client.get(url).timeout(timeout);
        if let Some(api_key) = api_key.filter(|key| !key.trim().is_empty()) {
            request = request.bearer_auth(api_key.as_str());
        }
        request = apply_custom_headers(request, custom_headers);
        let has_fallback = index + 1 < candidates.len();
        let response = request.send().await.map_err(|error| {
            anyhow::Error::new(error.without_url()).context(format!("{context} request failed"))
        })?;
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        if !status.is_success() {
            let message = provider_http_error_message(url, status);
            errors.push(message.clone());
            if has_fallback
                && (status.as_u16() == 400
                    || status.as_u16() == 404
                    || status.as_u16() == 405
                    || looks_like_html_response(&body))
            {
                continue;
            }
            // Remote error bodies can echo credentials. Report the status and
            // sanitized endpoint without carrying that body into notifications.
            return Err(anyhow!("{context} failed: {message}"));
        }
        match parse_provider_json(&body, context) {
            Ok(json) => return Ok(json),
            Err(error) => {
                errors.push(format!("{}: {error}", redacted_endpoint(url)));
                if has_fallback && looks_like_html_response(&body) {
                    continue;
                }
                return Err(error);
            }
        }
    }
    Err(anyhow!("{context} failed. {}", errors.join("; ")))
}

pub(crate) fn openai_compatible_candidates(base_url: &str, path: &str) -> Vec<String> {
    let clean_base_url = base_url.trim().trim_end_matches('/');
    let mut candidates = vec![format!("{clean_base_url}{path}")];
    if let Ok(parsed) = reqwest::Url::parse(clean_base_url) {
        let pathname = parsed.path().trim_end_matches('/');
        if !path_has_version_segment(pathname) {
            candidates.push(format!("{clean_base_url}/v1{path}"));
        }
    }
    candidates.dedup();
    candidates
}

fn path_has_version_segment(pathname: &str) -> bool {
    pathname.split('/').any(|segment| {
        segment.len() >= 2
            && segment.starts_with('v')
            && segment[1..].chars().all(|ch| ch.is_ascii_digit())
    })
}

pub(crate) fn looks_like_html_response(body: &str) -> bool {
    body.trim_start().starts_with('<')
}

pub(crate) fn api_key_required_ref<'a>(
    provider_type: &str,
    api_key: Option<&'a str>,
) -> Result<&'a str> {
    api_key
        .filter(|key| !key.trim().is_empty())
        .ok_or_else(|| anyhow!("missing API key for {provider_type}"))
}

fn provider_models_url(provider_type: &str, base_url: &str) -> Result<String> {
    let base_url = base_url.trim().trim_end_matches('/');
    if base_url.is_empty() {
        return Err(anyhow!("provider base URL is empty"));
    }
    let suffix = match provider_type {
        "anthropic" => "v1/models",
        "gemini" => "models",
        "ollama" => "api/tags",
        _ => "models",
    };
    Ok(format!("{base_url}/{suffix}"))
}

fn gemini_models_url(base_url: &str) -> Result<String> {
    Ok(format!("{}/models", gemini_api_base_url(base_url)?))
}

pub(crate) fn gemini_api_base_url(base_url: &str) -> Result<String> {
    let base_url = base_url.trim().trim_end_matches('/');
    if base_url.is_empty() {
        return Err(anyhow!("provider base URL is empty"));
    }
    // Gemini settings may contain either the service root or an already
    // versioned API root. Normalize both without duplicating the version.
    let last_segment = base_url.rsplit('/').next().unwrap_or_default();
    if is_gemini_api_version(last_segment) {
        Ok(base_url.to_string())
    } else {
        Ok(format!("{base_url}/v1beta"))
    }
}

fn is_gemini_api_version(segment: &str) -> bool {
    let Some(version) = segment.strip_prefix('v') else {
        return false;
    };
    let digit_count = version
        .chars()
        .take_while(|character| character.is_ascii_digit())
        .count();
    digit_count > 0
        && version[digit_count..]
            .chars()
            .all(|character| character.is_ascii_alphabetic())
}

pub(crate) fn url_encode_component(value: &str) -> String {
    value
        .bytes()
        .flat_map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                vec![byte as char]
            }
            _ => format!("%{byte:02X}").chars().collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacted_endpoint_drops_credentials_and_query() {
        assert_eq!(
            redacted_endpoint("https://user:secret@gateway.example/v1/models?key=SECRET#frag"),
            "https://gateway.example/v1/models"
        );
        assert_eq!(
            redacted_endpoint("http://127.0.0.1:8080/v1/models?api_key=SECRET"),
            "http://127.0.0.1:8080/v1/models"
        );
        // Unparseable input still cannot leak the credential-shaped parts.
        assert_eq!(
            redacted_endpoint("not a url user:secret@host/v1?key=SECRET"),
            "host/v1"
        );
    }

    #[tokio::test]
    async fn provider_http_errors_do_not_expose_echoed_credentials() {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}/v1", listener.local_addr().unwrap());
        let bodies = [
            r#"{"error":{"message":"Invalid API key: synthetic-refresh-secret"}}"#,
            r#"{"message":"Authorization: Bearer synthetic-refresh-secret"}"#,
            "Invalid API key: synthetic-refresh-secret",
        ];
        let server = tokio::spawn(async move {
            for body in bodies {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buffer = [0; 1024];
                while !request.windows(4).any(|bytes| bytes == b"\r\n\r\n") {
                    let count = socket.read(&mut buffer).await.unwrap();
                    assert_ne!(count, 0, "request ended before its headers");
                    request.extend_from_slice(&buffer[..count]);
                }
                assert!(
                    String::from_utf8(request)
                        .unwrap()
                        .to_ascii_lowercase()
                        .contains("authorization: bearer synthetic-refresh-secret\r\n")
                );
                socket.write_all(format!(
                    "HTTP/1.1 401 Unauthorized\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()
                ).as_bytes()).await.unwrap();
            }
        });
        oxideterm_network_proxy::ensure_rustls_crypto_provider();
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .unwrap();
        let key = Zeroizing::new("synthetic-refresh-secret".to_string());
        for _ in bodies {
            let error = fetch_openai_compatible_json(
                &client,
                MODEL_REFRESH_TIMEOUT,
                &base_url,
                "/models",
                Some(&key),
                &[],
                "Model list",
            )
            .await
            .unwrap_err();
            assert_eq!(
                format!("{error:#}"),
                format!("Model list failed: {base_url}/models returned HTTP 401 Unauthorized")
            );
        }
        server.await.unwrap();
    }

    #[tokio::test]
    async fn custom_headers_are_validated_redacted_and_sent_on_provider_requests() {
        use tokio::{
            io::{AsyncReadExt, AsyncWriteExt},
            net::TcpListener,
        };

        use crate::providers::catalog::{
            provider_view, remove_provider_header, set_provider_header,
        };

        let mut providers = vec![serde_json::json!({
            "id": "custom-opencode",
            "type": "openai_compatible",
            "name": "OpenCode Go",
            "baseUrl": "https://example.test/v1",
            "models": ["deepseek-v4.1-flash"],
            "enabled": true,
        })];
        assert!(set_provider_header(
            &mut providers,
            0,
            "custom-opencode",
            "x-opencode-session",
            "old-session",
        ));
        assert!(set_provider_header(
            &mut providers,
            0,
            "custom-opencode",
            "X-OpenCode-Session",
            "sess-123",
        ));
        for blocked in [
            "Host",
            "content-length",
            "Transfer-Encoding",
            "Connection",
            "Content-Type",
        ] {
            assert!(
                !set_provider_header(&mut providers, 0, "custom-opencode", blocked, "bad"),
                "{blocked} must be rejected"
            );
        }
        assert!(!set_provider_header(
            &mut providers,
            0,
            "custom-opencode",
            "bad header",
            "val",
        ));
        assert!(!set_provider_header(
            &mut providers,
            0,
            "custom-opencode",
            "X-Injected",
            "val\r\nX-Evil: 1",
        ));
        assert!(!set_provider_header(
            &mut providers,
            0,
            "custom-opencode",
            "X-Non-Ascii",
            "café",
        ));
        let view = provider_view(&providers[0]).unwrap();
        assert_eq!(
            view.headers.0,
            vec![("X-OpenCode-Session".to_string(), "sess-123".to_string())]
        );
        let debug = format!("{view:?}");
        assert!(debug.contains("X-OpenCode-Session"));
        assert!(debug.contains("[redacted]"));
        assert!(!debug.contains("sess-123"));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base_url = format!("http://{addr}/v1");
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut chunk = [0_u8; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = socket.read(&mut chunk).await.unwrap();
                assert_ne!(n, 0);
                request.extend_from_slice(&chunk[..n]);
            }
            let text = String::from_utf8(request).unwrap().to_ascii_lowercase();
            assert!(text.contains("x-opencode-session: sess-123\r\n"));
            assert!(!text.contains("content-type: text/plain"));
            let body = r#"{"data":[{"id":"deepseek-v4.1-flash"}]}"#;
            socket
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
        });
        oxideterm_network_proxy::ensure_rustls_crypto_provider();
        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .unwrap();
        let headers = vec![
            ("X-OpenCode-Session".to_string(), "sess-123".to_string()),
            ("Content-Type".to_string(), "text/plain".to_string()),
        ];
        fetch_openai_compatible_json(
            &client,
            MODEL_REFRESH_TIMEOUT,
            &base_url,
            "/models",
            None,
            &headers,
            "OpenCode Go model list",
        )
        .await
        .unwrap();
        server.await.unwrap();

        assert!(remove_provider_header(
            &mut providers,
            0,
            "custom-opencode",
            "x-opencode-session",
        ));
        assert!(providers[0].get("headers").is_none());
    }

    #[test]
    fn gemini_api_base_accepts_service_and_versioned_roots() {
        assert_eq!(
            gemini_api_base_url("https://generativelanguage.googleapis.com").unwrap(),
            "https://generativelanguage.googleapis.com/v1beta"
        );
        assert_eq!(
            gemini_api_base_url("https://generativelanguage.googleapis.com/v1beta/").unwrap(),
            "https://generativelanguage.googleapis.com/v1beta"
        );
        assert_eq!(
            gemini_api_base_url("https://proxy.example.test/gemini/v1").unwrap(),
            "https://proxy.example.test/gemini/v1"
        );
        assert_eq!(
            gemini_models_url("https://generativelanguage.googleapis.com/v1beta").unwrap(),
            "https://generativelanguage.googleapis.com/v1beta/models"
        );
    }
}
