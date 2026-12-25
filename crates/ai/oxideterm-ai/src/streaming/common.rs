use std::{
    borrow::Cow,
    sync::atomic::{AtomicBool, Ordering},
};

use anyhow::{Result, anyhow};
use eventsource_stream::{EventStreamError, Eventsource};
use futures_util::StreamExt;
use serde::Deserialize;
use zeroize::{Zeroize, Zeroizing};

use crate::{AiChatStreamConfig, AiStreamEvent};

#[derive(Clone, Copy, Default)]
pub(super) struct ModelScope<'a> {
    provider: Option<&'a str>,
    model: &'a str,
}

impl<'a> From<&'a AiChatStreamConfig> for ModelScope<'a> {
    fn from(config: &'a AiChatStreamConfig) -> Self {
        Self {
            provider: config.provider_id.as_deref(),
            model: &config.model,
        }
    }
}

impl ModelScope<'_> {
    pub(super) fn learn(self, message: Option<&str>) -> bool {
        let Some(tokens) = message.and_then(crate::parse_context_window_from_error) else {
            return false;
        };
        crate::record_learned_context_window(self.provider, self.model, tokens);
        true
    }
}

const RAW_BODY_PREVIEW_LIMIT: usize = 65_536;

// Only previews are sampled. Keep short argument updates responsive, then
// emit at most one prefix per size doubling. Never cut a JSON or UTF-8 token.
pub(super) fn tool_argument_preview(previous: usize, args: &str) -> Option<String> {
    const MAX_PREVIEW: usize = 4096;
    if args.len() > MAX_PREVIEW {
        // Even a single large first delta counts as delivered output for retries.
        return (previous == 0).then(String::new);
    }
    (args.len() <= 64 || previous == 0 || previous.ilog2() != args.len().ilog2())
        .then(|| args.to_owned())
}

pub(super) async fn read_provider_error_body(
    response: &mut reqwest::Response,
) -> Zeroizing<Vec<u8>> {
    const MAX_ERROR_BODY: usize = 8 * 1024;
    let mut body = Zeroizing::new(Vec::with_capacity(MAX_ERROR_BODY));
    while let Ok(Some(chunk)) = response.chunk().await {
        let remaining = MAX_ERROR_BODY - body.len();
        body.extend_from_slice(&chunk[..remaining.min(chunk.len())]);
        if body.len() == MAX_ERROR_BODY {
            break;
        }
    }
    body
}

#[derive(Deserialize)]
pub(super) struct ErrorEnvelope<'a> {
    #[serde(borrow)]
    pub(super) error: Option<ProviderError<'a>>,
}

#[derive(Deserialize)]
pub(super) struct ProviderError<'a> {
    #[serde(borrow)]
    pub(super) code: Option<Cow<'a, str>>,
    #[serde(borrow)]
    pub(super) message: Option<Cow<'a, str>>,
}

impl Drop for ProviderError<'_> {
    fn drop(&mut self) {
        // JSON escapes may require a copy of provider text that echoes private input.
        for field in [&mut self.code, &mut self.message] {
            if let Some(Cow::Owned(value)) = field {
                value.zeroize();
            }
        }
    }
}

pub(crate) enum StreamParseResult {
    Done,
    SawEvent,
    Empty { raw: String },
}

pub(crate) async fn stream_sse_response(
    response: reqwest::Response,
    events: &tokio::sync::mpsc::UnboundedSender<AiStreamEvent>,
    json_fallback: bool,
    parse_data: impl FnMut(&str) -> ParsedStreamLine,
) -> Result<StreamParseResult> {
    stream_sse_event_source(response.bytes_stream(), events, json_fallback, parse_data).await
}

async fn stream_sse_event_source<S, B, E>(
    source: S,
    events: &tokio::sync::mpsc::UnboundedSender<AiStreamEvent>,
    json_fallback: bool,
    mut parse_data: impl FnMut(&str) -> ParsedStreamLine,
) -> Result<StreamParseResult>
where
    S: futures_util::Stream<Item = std::result::Result<B, E>> + Send,
    B: AsRef<[u8]> + Send,
    E: std::error::Error + Send + Sync + 'static,
{
    // The response and parser share one future. Capture bytes only while a
    // non-SSE response is still possible; UTF-8 can cross HTTP chunk boundaries.
    let mut raw = Zeroizing::new(Vec::new());
    let mut saw_frame = false;
    {
        let capture = AtomicBool::new(json_fallback);
        let stream = source
            .map(|chunk| {
                if capture.load(Ordering::Relaxed)
                    && let Ok(bytes) = &chunk
                {
                    let bytes = bytes.as_ref();
                    let n = bytes.len().min(RAW_BODY_PREVIEW_LIMIT - raw.len());
                    raw.extend_from_slice(&bytes[..n]);
                    if raw.len() == RAW_BODY_PREVIEW_LIMIT {
                        capture.store(false, Ordering::Relaxed);
                    }
                }
                chunk
            })
            .eventsource();
        futures_util::pin_mut!(stream);
        while let Some(event) = stream.next().await {
            let event = event.map_err(map_sse_stream_error)?;
            let parsed = parse_data(&event.data);
            if !saw_frame && (parsed.saw_frame || !parsed.events.is_empty()) {
                saw_frame = true;
                capture.store(false, Ordering::Relaxed);
            }
            for event in parsed.events {
                if event == AiStreamEvent::Done {
                    return Ok(StreamParseResult::Done);
                }
                let _ = events.send(event);
            }
        }
    }
    if saw_frame {
        Ok(StreamParseResult::SawEvent)
    } else {
        let mut text = String::from_utf8_lossy(&raw).into_owned();
        text.truncate(text.floor_char_boundary(RAW_BODY_PREVIEW_LIMIT.min(text.len())));
        Ok(StreamParseResult::Empty { raw: text })
    }
}

fn map_sse_stream_error<E>(error: EventStreamError<E>) -> anyhow::Error
where
    E: std::error::Error + Send + Sync + 'static,
{
    match error {
        EventStreamError::Transport(error) => anyhow!(error).context("AI provider stream failed"),
        EventStreamError::Utf8(error) => {
            anyhow!(error).context("AI provider stream returned invalid UTF-8")
        }
        EventStreamError::Parser(error) => {
            anyhow!("AI provider stream returned invalid SSE: {error}")
        }
    }
}

pub(crate) struct ParsedStreamLine {
    pub(crate) events: Vec<AiStreamEvent>,
    pub(crate) saw_frame: bool,
}

#[cfg(test)]
mod tests {
    use futures_util::stream;

    use super::{ParsedStreamLine, StreamParseResult, stream_sse_event_source};
    use crate::AiStreamEvent;

    #[tokio::test]
    async fn eventsource_parser_handles_split_and_multiline_events() {
        let chunks = stream::iter([
            Ok::<_, std::io::Error>("data: hel"),
            Ok("lo\n"),
            Ok("data: world\n\n"),
            Ok("data: [DONE]\n\n"),
        ]);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();

        let result = stream_sse_event_source(chunks, &tx, true, parse_test_data)
            .await
            .unwrap();

        assert!(matches!(result, StreamParseResult::Done));
        assert_eq!(
            rx.try_recv().unwrap(),
            AiStreamEvent::Content("hello\nworld".to_string())
        );
        assert!(rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn eventsource_parser_keeps_raw_body_when_no_sse_event_arrives() {
        let body = r#"{"ok":"好"}"#;
        let chunks = stream::iter(body.as_bytes().chunks(1).map(Ok::<_, std::io::Error>));
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();

        let result = stream_sse_event_source(chunks, &tx, true, parse_test_data)
            .await
            .unwrap();

        let StreamParseResult::Empty { raw } = result else {
            panic!("expected empty stream fallback");
        };
        assert_eq!(raw, body);
    }

    fn parse_test_data(data: &str) -> ParsedStreamLine {
        let event = if data == "[DONE]" {
            AiStreamEvent::Done
        } else {
            AiStreamEvent::Content(data.to_string())
        };
        ParsedStreamLine {
            events: vec![event],
            saw_frame: true,
        }
    }
}
