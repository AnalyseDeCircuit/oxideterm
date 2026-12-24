use anyhow::{Context, Result, bail};
use eventsource_stream::{EventStreamError, Eventsource};
use futures_util::StreamExt;

use super::{
    CHAT_STREAM_TIMEOUT, responses_error, responses_parse::ResponsesStream,
    responses_payload::responses_body,
};
use crate::{AiChatMessage, AiChatStreamConfig, AiStreamEvent};

pub(super) async fn stream_responses(
    config: AiChatStreamConfig,
    messages: Vec<AiChatMessage>,
    events: tokio::sync::mpsc::UnboundedSender<AiStreamEvent>,
) -> Result<()> {
    let client = crate::provider_proxy::client(
        config.provider_id.as_deref(),
        config.custom_headers.as_ref(),
    )
    .await
    .context("responses_network")?;
    // The serialized request is scoped to this cancellable future and cleared on drop.
    let body = bytes::Bytes::from_owner(zeroize::Zeroizing::new(serde_json::to_vec(
        &responses_body(&config, &messages),
    )?));
    let urls = crate::providers::openai_compatible_candidates(&config.base_url, "/responses");
    let scope = config.response_state_key();
    for (index, url) in urls.iter().enumerate() {
        let mut request = client
            .post(url)
            // xAI documents hour-long request timeouts for its reasoning models; cancellation remains task-owned.
            .timeout(if config.provider_type == "xai" {
                std::time::Duration::from_secs(3600)
            } else {
                CHAT_STREAM_TIMEOUT
            })
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .body(body.clone());
        if let Some(key) = config.api_key.as_ref().filter(|key| !key.is_empty()) {
            request = request.bearer_auth(key.as_str());
        }
        let response =
            crate::provider_headers::apply_custom_headers(request, config.custom_headers.as_ref())?
                .send()
                .await
                .map_err(|error| anyhow::Error::new(error.without_url()))?;
        if !response.status().is_success() {
            super::retry::check_transient_response(&response)?;
            let status = response.status();
            if matches!(status.as_u16(), 404 | 405) && index + 1 < urls.len() {
                continue;
            }
            bail!(
                "{}",
                responses_error::rejected_request(response, (&config).into()).await
            );
        }
        let mut parser = ResponsesStream::new((&config).into());
        if response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains("application/json"))
        {
            let response: serde_json::Value = response.json().await.map_err(|error| {
                if error.is_decode() {
                    anyhow::anyhow!("responses_invalid_stream")
                } else {
                    anyhow::Error::new(error.without_url())
                }
            })?;
            let kind = match response["status"].as_str() {
                Some("completed") => "response.completed",
                Some("incomplete") => "response.incomplete",
                _ => "response.failed",
            };
            for event in
                parser.event(serde_json::json!({"type":kind,"response":response}), &scope)?
            {
                if events.send(event).is_err() {
                    return Ok(());
                }
            }
            return Ok(());
        }
        let source = response.bytes_stream().eventsource();
        futures_util::pin_mut!(source);
        while let Some(frame) = source.next().await {
            let frame = frame.map_err(|error| match error {
                EventStreamError::Transport(error) if error.is_timeout() => {
                    anyhow::anyhow!("responses_timeout")
                }
                EventStreamError::Transport(_) => anyhow::anyhow!("responses_disconnected"),
                _ => anyhow::anyhow!("responses_invalid_stream"),
            })?;
            let value = serde_json::from_str(&frame.data)
                .map_err(|_| anyhow::anyhow!("responses_invalid_stream"))?;
            for event in parser.event(value, &scope)? {
                let done = matches!(event, AiStreamEvent::Done | AiStreamEvent::Error(_));
                if events.send(event).is_err() || done {
                    return Ok(());
                }
            }
        }
        bail!("responses_disconnected");
    }
    bail!("responses_endpoint")
}
