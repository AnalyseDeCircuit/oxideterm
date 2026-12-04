use std::collections::BTreeMap;

use anyhow::Result;
use serde_json::Value;

use crate::AiStreamEvent;
use crate::providers::parse_provider_json;

use super::common::ParsedStreamLine;

#[cfg(test)]
pub(crate) fn parse_openai_data_line(line: &str) -> ParsedStreamLine {
    let mut accumulator = OpenAiToolAccumulator::default();
    parse_openai_data_line_with_accumulator(line, &mut accumulator)
}

#[derive(Default)]
pub(crate) struct OpenAiToolAccumulator {
    pub(crate) finished: bool,
    calls: BTreeMap<usize, OpenAiToolCallChunk>,
}

#[derive(Default)]
struct OpenAiToolCallChunk {
    id: String,
    name: String,
    arguments: String,
}

pub(crate) fn parse_openai_data_line_with_accumulator(
    line: &str,
    accumulator: &mut OpenAiToolAccumulator,
) -> ParsedStreamLine {
    let Some(data) = line.strip_prefix("data: ") else {
        return ParsedStreamLine {
            events: Vec::new(),
            saw_frame: false,
        };
    };
    let data = data.trim();
    if data == "[DONE]" {
        return ParsedStreamLine {
            events: vec![AiStreamEvent::Done],
            saw_frame: true,
        };
    }

    let mut events = Vec::new();
    if let Ok(json) = serde_json::from_str::<Value>(data) {
        if let Some(error) = openai_error_event(&json) {
            return ParsedStreamLine {
                events: vec![error],
                saw_frame: true,
            };
        }
        if let Some(usage) = json
            .get("usage")
            .or_else(|| json.pointer("/choices/0/usage"))
        {
            events.push(openai_usage_event(usage));
        }
        let delta = json
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|choices| choices.first())
            .and_then(|choice| choice.get("delta"));
        if let Some(delta) = delta {
            if let Some(reasoning) = delta
                .get("reasoning_content")
                .or_else(|| delta.get("reasoning"))
                .and_then(Value::as_str)
                .filter(|reasoning| !reasoning.is_empty())
            {
                events.push(AiStreamEvent::Thinking(reasoning.to_string()));
            }
            collect_tool_call_delta(delta, accumulator, &mut events);
        }
        let finish_reason = json
            .get("choices")
            .and_then(Value::as_array)
            .and_then(|choices| choices.first())
            .and_then(|choice| choice.get("finish_reason"))
            .and_then(Value::as_str);
        accumulator.finished |= finish_reason.is_some();
        if matches!(finish_reason, Some("tool_calls" | "function_call")) {
            events.extend(accumulator.complete());
        }
        if let Some(content) = delta
            .and_then(|delta| delta.get("content"))
            .and_then(Value::as_str)
            .filter(|content| !content.is_empty())
        {
            events.push(AiStreamEvent::Content(content.to_string()));
        }
        if let Some(error) = openai_finish_error(finish_reason) {
            events.push(AiStreamEvent::Error(error.into()));
        }
    }
    ParsedStreamLine {
        events,
        saw_frame: true,
    }
}

fn collect_tool_call_delta(
    delta: &Value,
    accumulator: &mut OpenAiToolAccumulator,
    events: &mut Vec<AiStreamEvent>,
) {
    let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) else {
        return;
    };
    for (fallback_index, call) in calls.iter().enumerate() {
        let index = call
            .get("index")
            .and_then(Value::as_u64)
            .and_then(|index| usize::try_from(index).ok())
            .unwrap_or(fallback_index);
        let chunk = accumulator.calls.entry(index).or_default();
        if let Some(id) = call.get("id").and_then(Value::as_str) {
            chunk.id = id.to_string();
        }
        if let Some(function) = call.get("function") {
            let mut saw_argument_delta = false;
            if let Some(name) = function.get("name").and_then(Value::as_str) {
                chunk.name.push_str(name);
            }
            if let Some(arguments) = function.get("arguments").and_then(Value::as_str) {
                chunk.arguments.push_str(arguments);
                saw_argument_delta = !arguments.is_empty();
            }
            if saw_argument_delta {
                events.push(AiStreamEvent::ToolCall {
                    id: chunk.id.clone(),
                    name: chunk.name.clone(),
                    arguments: chunk.arguments.clone(),
                });
            }
        }
    }
}

impl OpenAiToolAccumulator {
    fn complete(&mut self) -> Vec<AiStreamEvent> {
        let calls = std::mem::take(&mut self.calls);
        calls
            .into_values()
            .filter(|call| {
                !call.id.is_empty() || !call.name.is_empty() || !call.arguments.is_empty()
            })
            .map(|call| AiStreamEvent::ToolCallComplete {
                id: call.id,
                name: call.name,
                arguments: call.arguments,
            })
            .collect()
    }
}

pub(crate) fn parse_openai_json_events(body: &str, context: &str) -> Result<Vec<AiStreamEvent>> {
    let json = parse_provider_json(body, context)?;
    if let Some(error) = openai_error_event(&json) {
        return Ok(vec![error]);
    }
    let payload = json
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|choices| choices.first())
        .and_then(|choice| choice.get("message").or_else(|| choice.get("delta")));
    let mut events = Vec::new();
    if let Some(payload) = payload {
        if let Some(reasoning) = payload
            .get("reasoning_content")
            .or_else(|| payload.get("reasoning"))
            .and_then(Value::as_str)
            .filter(|reasoning| !reasoning.is_empty())
        {
            events.push(AiStreamEvent::Thinking(reasoning.to_string()));
        }
        if let Some(content) = payload
            .get("content")
            .and_then(Value::as_str)
            .filter(|content| !content.is_empty())
        {
            events.push(AiStreamEvent::Content(content.to_string()));
        }
        if let Some(calls) = payload.get("tool_calls").and_then(Value::as_array) {
            events.extend(
                calls
                    .iter()
                    .enumerate()
                    .map(|(index, call)| openai_tool_call_complete_event(call, index)),
            );
        }
    }
    if let Some(usage) = json
        .get("usage")
        .or_else(|| json.pointer("/choices/0/usage"))
    {
        events.push(openai_usage_event(usage));
    }
    if let Some(error) = openai_finish_error(
        json.pointer("/choices/0/finish_reason")
            .and_then(Value::as_str),
    ) {
        events.retain(|event| !matches!(event, AiStreamEvent::ToolCallComplete { .. }));
        events.push(AiStreamEvent::Error(error.into()));
    }
    Ok(events)
}

fn openai_usage_event(usage: &Value) -> AiStreamEvent {
    let cache_read_tokens = usage
        .pointer("/prompt_tokens_details/cached_tokens")
        .and_then(Value::as_u64)
        .or_else(|| usage.get("prompt_cache_hit_tokens").and_then(Value::as_u64))
        .or_else(|| usage.get("cached_tokens").and_then(Value::as_u64));
    let cache_write_tokens = usage
        .pointer("/prompt_tokens_details/cache_write_tokens")
        .and_then(Value::as_u64)
        .or_else(|| {
            usage
                .get("cache_creation_input_tokens")
                .and_then(Value::as_u64)
        });
    AiStreamEvent::Usage {
        input_tokens: usage.get("prompt_tokens").and_then(Value::as_u64),
        output_tokens: usage.get("completion_tokens").and_then(Value::as_u64),
        cache_read_tokens,
        cache_write_tokens,
    }
}

fn openai_tool_call_complete_event(call: &Value, index: usize) -> AiStreamEvent {
    // Non-SSE OpenAI-compatible JSON responses can omit optional tool call
    // fields. Tauri still forwards the call with JavaScript fallback values.
    let id = call
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("call-{index}"));
    let function = call.get("function");
    let name = function
        .and_then(|function| function.get("name"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    let arguments = function
        .and_then(|function| function.get("arguments"))
        .and_then(Value::as_str)
        .unwrap_or("{}");
    AiStreamEvent::ToolCallComplete {
        id,
        name: name.to_string(),
        arguments: arguments.to_string(),
    }
}

fn openai_finish_error(reason: Option<&str>) -> Option<&'static str> {
    match reason? {
        "length" | "content_filter" => Some("ai_output_incomplete"),
        "insufficient_system_resource" => Some("chat_unavailable"),
        "aborted" => Some("chat_aborted"),
        _ => None,
    }
}

fn openai_error_event(json: &Value) -> Option<AiStreamEvent> {
    let error = json.get("error").filter(|error| !error.is_null())?;
    let code = error.get("code").and_then(Value::as_str);
    let message = error.get("message").unwrap_or(error).as_str();
    let reason = chat_provider_error(code, message).unwrap_or("stream_failed");
    Some(AiStreamEvent::Error(reason.into()))
}

pub(super) fn chat_provider_error(
    code: Option<&str>,
    message: Option<&str>,
) -> Option<&'static str> {
    match code {
        Some("invalid_api_key" | "permission_denied") => Some("chat_auth"),
        Some("rate_limit_exceeded" | "insufficient_quota") => Some("chat_rate_limit"),
        Some("model_not_found") => Some("chat_model_unavailable"),
        Some("context_length_exceeded") => Some("chat_context_limit"),
        Some("server_error" | "overloaded") => Some("chat_unavailable"),
        _ if message.is_some_and(|message| {
            message.starts_with("The `reasoning_content` in the thinking mode must be passed back")
        }) =>
        {
            Some("chat_thinking_context")
        }
        _ if code
            .into_iter()
            .chain(message)
            .any(crate::is_ai_context_overflow_error) =>
        {
            Some("chat_context_limit")
        }
        _ => None,
    }
}

pub(crate) fn parse_ollama_error(status: u16, body: &str) -> String {
    if status == 0 || body.contains("ECONNREFUSED") {
        return "Cannot connect to Ollama. Make sure Ollama is running (ollama serve).".to_string();
    }
    let mut fallback = format!("Ollama error: {status}");
    if let Ok(json) = serde_json::from_str::<Value>(body) {
        if let Some(message) = json.get("error").and_then(Value::as_str).or_else(|| {
            json.get("error")
                .and_then(|error| error.get("message"))
                .and_then(Value::as_str)
        }) {
            return message.to_string();
        }
    } else if !body.is_empty() {
        fallback = body.chars().take(200).collect();
    }
    fallback
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_parser_assembles_openai_tool_call_chunks() {
        let mut accumulator = OpenAiToolAccumulator::default();
        let first = parse_openai_data_line_with_accumulator(
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call-1","type":"function","function":{"name":"run_","arguments":"{\"command\""}}]},"finish_reason":null}]}"#,
            &mut accumulator,
        );
        assert_eq!(
            first.events,
            vec![AiStreamEvent::ToolCall {
                id: "call-1".to_string(),
                name: "run_".to_string(),
                arguments: "{\"command\"".to_string(),
            }]
        );

        let second = parse_openai_data_line_with_accumulator(
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"name":"command","arguments":":\"pwd\"}"}}]},"finish_reason":"tool_calls"}]}"#,
            &mut accumulator,
        );
        assert_eq!(
            second.events,
            vec![
                AiStreamEvent::ToolCall {
                    id: "call-1".to_string(),
                    name: "run_command".to_string(),
                    arguments: "{\"command\":\"pwd\"}".to_string(),
                },
                AiStreamEvent::ToolCallComplete {
                    id: "call-1".to_string(),
                    name: "run_command".to_string(),
                    arguments: "{\"command\":\"pwd\"}".to_string(),
                }
            ]
        );
    }

    #[test]
    fn json_parser_extracts_openai_tool_call_complete() {
        let events = parse_openai_json_events(
            r#"{"choices":[{"message":{"tool_calls":[{"id":"call-1","type":"function","function":{"name":"get_state","arguments":"{\"scope\":\"active\"}"}}]}}]}"#,
            "test",
        )
        .unwrap();
        assert_eq!(
            events,
            vec![AiStreamEvent::ToolCallComplete {
                id: "call-1".to_string(),
                name: "get_state".to_string(),
                arguments: "{\"scope\":\"active\"}".to_string(),
            }]
        );
    }
}
