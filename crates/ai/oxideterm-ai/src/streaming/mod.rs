use crate::stream_error_label;

mod anthropic;
mod common;
mod gemini;
mod openai;
mod openai_parse;
mod openai_payload;
mod responses;
mod responses_error;
mod responses_parse;
mod responses_payload;
mod retry;

use std::time::Duration;

use crate::{AiChatMessage, AiChatStreamConfig, AiStreamEvent};

#[cfg(test)]
pub(crate) use anthropic::parse_anthropic_data_line;
#[cfg(test)]
pub(crate) use gemini::{gemini_chat_body, gemini_chat_contents, parse_gemini_data_line};
#[cfg(test)]
pub(crate) use openai_parse::parse_openai_data_line;
#[cfg(test)]
pub(crate) use openai_payload::openai_chat_messages;

const CHAT_STREAM_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ChatStreamProviderFamily {
    OpenAiCompatible,
    Anthropic,
    Gemini,
    Ollama,
}

fn chat_stream_provider_family(provider_type: &str) -> ChatStreamProviderFamily {
    match provider_type {
        "ollama" => ChatStreamProviderFamily::Ollama,
        "anthropic" => ChatStreamProviderFamily::Anthropic,
        "gemini" => ChatStreamProviderFamily::Gemini,
        "openai" | "openai_compatible" | "deepseek" | "kimi" | "glm" | "xai" | "mimo" => {
            ChatStreamProviderFamily::OpenAiCompatible
        }
        _ => ChatStreamProviderFamily::OpenAiCompatible,
    }
}

pub async fn stream_chat_completion(
    config: AiChatStreamConfig,
    messages: Vec<AiChatMessage>,
    events: tokio::sync::mpsc::UnboundedSender<AiStreamEvent>,
) {
    stream_chat_completion_with(
        config,
        messages,
        |event| events.send(event).is_ok(),
        events.closed(),
    )
    .await
}

/// A consumer that only needs a short result can stop the request directly,
/// without a second event queue or a detached stream task.
pub async fn stream_chat_completion_with(
    config: AiChatStreamConfig,
    mut messages: Vec<AiChatMessage>,
    mut emit: impl FnMut(AiStreamEvent) -> bool + Send,
    cancelled: impl std::future::Future<Output = ()> + Send,
) {
    tokio::pin!(cancelled);
    let span = tracing::info_span!(
        "ai_chat_stream",
        provider = %config.provider_type,
        model = %config.model,
        protocol = ?config.api_protocol
    );
    use tracing::Instrument as _;
    Box::pin(
        async move {
        crate::prepare_image_history(&mut messages, &config);
        if messages
            .iter()
            .any(|message| !crate::message_images(message).is_empty())
            && crate::model_image_input(&config.provider_type, &config.model, config.image_input)
                == Some(false)
        {
            tracing::warn!("rejected AI chat completion: model does not support image input");
            let _ = emit(AiStreamEvent::Error("ai_image_model_unsupported".into()));
            return;
        }
        tracing::debug!(message_count = messages.len(), "starting AI chat completion stream");
        for attempt in 0.. {
            let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
            let mut request = Box::pin(stream_once(&config, &messages, sender));
            let mut delivered_output = false;
            let result = loop {
                tokio::select! {
                    result = &mut request => break result,
                    Some(event) = receiver.recv() => {
                        delivered_output |= !matches!(event, AiStreamEvent::Usage { .. });
                        let failed = matches!(event, AiStreamEvent::Error(_));
                        if let AiStreamEvent::Error(message) = &event {
                            tracing::warn!(attempt, delivered_output, error = %message, "AI stream emitted error event");
                        }
                        if !emit(event) || failed { return; }
                    }
                }
            };
            drop(request);
            while let Ok(event) = receiver.try_recv() {
                delivered_output |= !matches!(event, AiStreamEvent::Usage { .. });
                let failed = matches!(event, AiStreamEvent::Error(_));
                if let AiStreamEvent::Error(message) = &event {
                    tracing::warn!(attempt, delivered_output, error = %message, "AI stream emitted trailing error event");
                }
                if !emit(event) || failed {
                    return;
                }
            }
            match result {
                Ok(()) => {
                    tracing::debug!(attempt, delivered_output, "AI chat completion stream finished");
                    return;
                }
                Err(error) => {
                    if let Some(delay) = retry::retry_delay(&error, attempt, delivered_output) {
                        tracing::warn!(
                            attempt,
                            delay_ms = delay.as_millis() as u64,
                            error = %format!("{error:#}"),
                            "AI chat completion attempt failed; scheduling retry"
                        );
                        // This sleep belongs to the same request future; cancellation drops it with the network stream.
                        tokio::select! {
                            _ = &mut cancelled => return,
                            _ = tokio::time::sleep(delay) => continue,
                        }
                    }
                    tracing::warn!(
                        attempt,
                        delivered_output,
                        error = %format!("{error:#}"),
                        "AI chat completion stream failed"
                    );
                    let error = if config.api_protocol == crate::AiApiProtocol::Responses {
                        responses_error::safe_error(&error)
                    } else if chat_stream_provider_family(&config.provider_type)
                        == ChatStreamProviderFamily::OpenAiCompatible
                    {
                        openai::safe_chat_error(&error)
                    } else {
                        error.to_string()
                    };
                    let _ = emit(AiStreamEvent::Error(error));
                    return;
                }
            }
        }
    }
    .instrument(span),
    )
    .await
}

async fn stream_once(
    config: &AiChatStreamConfig,
    messages: &[AiChatMessage],
    events: tokio::sync::mpsc::UnboundedSender<AiStreamEvent>,
) -> anyhow::Result<()> {
    crate::images::validate_image_request(messages.iter().flat_map(crate::message_images))?;
    let responses = config.api_protocol == crate::AiApiProtocol::Responses;
    if responses {
        if config.uses_responses() {
            responses::stream_responses(config, messages, events).await
        } else {
            Err(anyhow::anyhow!("responses_endpoint"))
        }
    } else {
        match chat_stream_provider_family(&config.provider_type) {
            ChatStreamProviderFamily::Ollama => {
                openai::stream_ollama_completion(config, messages, events).await
            }
            ChatStreamProviderFamily::Anthropic => {
                anthropic::stream_anthropic_completion(config, messages, events).await
            }
            ChatStreamProviderFamily::Gemini => {
                gemini::stream_gemini_completion(config, messages, events).await
            }
            ChatStreamProviderFamily::OpenAiCompatible => {
                openai::stream_openai_completion(config, messages, events).await
            }
        }
    }
}

#[cfg(test)]
pub(crate) use responses_parse::ResponsesStream;
#[cfg(test)]
pub(crate) use responses_payload::responses_body;
