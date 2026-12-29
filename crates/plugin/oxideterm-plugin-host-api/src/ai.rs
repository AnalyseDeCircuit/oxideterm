// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashMap;

use oxideterm_plugin_protocol as plugin_runtime;
use serde_json::{Map, Value, json};

use crate::app::native_plugin_ai_catalog_summary;

// AI host APIs expose sanitized conversation snapshots only; provider secrets,
// tool messages, and backend-only state stay outside the plugin contract.
pub fn native_plugin_ai_response(
    call: plugin_runtime::PluginHostCall,
    snapshot: &Value,
) -> plugin_runtime::PluginResponse {
    let request_id = call.request_id.clone();
    match call.method.as_str() {
        "getConversations" => plugin_runtime::PluginResponse::ok(
            request_id,
            snapshot
                .get("conversations")
                .cloned()
                .unwrap_or_else(|| json!([])),
        ),
        "getMessages" => {
            let Some(conversation_id) = call.args.get("conversationId").and_then(Value::as_str)
            else {
                return plugin_runtime::PluginResponse::error(
                    request_id,
                    plugin_runtime::PluginError::protocol(
                        "invalid_ai_conversation",
                        "ai.getMessages requires args.conversationId",
                    ),
                );
            };
            let messages = snapshot
                .get("messagesByConversation")
                .and_then(|messages| messages.get(conversation_id))
                .cloned()
                .unwrap_or_else(|| json!([]));
            plugin_runtime::PluginResponse::ok(request_id, messages)
        }
        "getActiveProvider" => plugin_runtime::PluginResponse::ok(
            request_id,
            snapshot
                .get("activeProvider")
                .cloned()
                .unwrap_or(Value::Null),
        ),
        "getAvailableModels" => plugin_runtime::PluginResponse::ok(
            request_id,
            snapshot
                .get("availableModels")
                .cloned()
                .unwrap_or_else(|| json!([])),
        ),
        "getCatalog" => plugin_runtime::PluginResponse::ok(
            request_id,
            native_plugin_ai_catalog_summary(snapshot),
        ),
        "onMessage" => plugin_runtime::PluginResponse::error(
            request_id,
            plugin_runtime::PluginError::runtime(
                "plugin_ai_subscription_bridge",
                "AI subscriptions are registered through the runtime event bridge",
            ),
        ),
        "createConversation" | "cancelGeneration" | "clearConversations" => {
            plugin_runtime::PluginResponse::ok(request_id, json!({ "queued": true }))
        }
        "selectConversation" | "deleteConversation" => {
            if call
                .args
                .get("conversationId")
                .and_then(Value::as_str)
                .is_some_and(|id| !id.trim().is_empty())
            {
                plugin_runtime::PluginResponse::ok(request_id, json!({ "queued": true }))
            } else {
                plugin_runtime::PluginResponse::error(
                    request_id,
                    plugin_runtime::PluginError::protocol(
                        "invalid_ai_conversation",
                        format!("ai.{} requires non-empty args.conversationId", call.method),
                    ),
                )
            }
        }
        "sendMessage" => {
            if call
                .args
                .get("content")
                .and_then(Value::as_str)
                .is_some_and(|content| !content.trim().is_empty())
            {
                plugin_runtime::PluginResponse::ok(request_id, json!({ "queued": true }))
            } else {
                plugin_runtime::PluginResponse::error(
                    request_id,
                    plugin_runtime::PluginError::protocol(
                        "invalid_ai_message",
                        "ai.sendMessage requires non-empty args.content",
                    ),
                )
            }
        }
        method => plugin_runtime::PluginResponse::error(
            request_id,
            plugin_runtime::PluginError::protocol(
                "unknown_ai_method",
                format!("Unknown ai.{method} host API"),
            ),
        ),
    }
}

pub fn native_plugin_ai_snapshot_value(
    method: &str,
    target: Option<&str>,
    chat: &oxideterm_ai::AiChatState,
    providers: &[Value],
    active_provider_id: Option<&str>,
    model_context_windows: &Map<String, Value>,
) -> Value {
    match method {
        "getMessages" => {
            let mut messages = Map::new();
            if let Some(id) = target
                && let Some(conversation) = chat.conversations.iter().find(|c| c.id == id)
            {
                let values = conversation
                    .messages
                    .iter()
                    .filter_map(native_plugin_ai_message_snapshot)
                    .collect();
                messages.insert(id.to_owned(), Value::Array(values));
            }
            return Value::Object(Map::from_iter([(
                "messagesByConversation".into(),
                Value::Object(messages),
            )]));
        }
        "getConversations" => {
            let conversations = chat.conversations.iter().map(|conversation| {
                // Keep the public count aligned with getMessages without reading message bodies.
                let count = conversation.messages.iter().filter(|m| native_plugin_ai_role_label(m.role).is_some()).count();
                json!({"id": &conversation.id, "title": &conversation.title, "messageCount": count,
                    "createdAt": conversation.created_at_ms, "updatedAt": conversation.updated_at_ms})
            }).collect::<Vec<_>>();
            return Value::Object(Map::from_iter([(
                "conversations".into(),
                Value::Array(conversations),
            )]));
        }
        "getCatalog" | "getActiveProvider" | "getAvailableModels" => {}
        _ => return Value::Null,
    }
    let provider_views = oxideterm_ai::provider_views(providers);
    let active_provider = oxideterm_ai::active_provider_view(&provider_views, active_provider_id);
    let active_provider_value = active_provider.map(|provider| {
        json!({
            "type": provider.provider_type,
            "displayName": provider.name,
        })
    });
    let available_models = active_provider_id
        .and_then(|provider_id| model_context_windows.get(provider_id))
        .and_then(Value::as_object)
        .map(|models| {
            models
                .keys()
                .cloned()
                .map(Value::String)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Value::Object(Map::from_iter([
        (
            "activeProvider".into(),
            active_provider_value.unwrap_or(Value::Null),
        ),
        ("availableModels".into(), Value::Array(available_models)),
    ]))
}

fn native_plugin_ai_message_snapshot(message: &oxideterm_ai::AiChatMessage) -> Option<Value> {
    let role = native_plugin_ai_role_label(message.role)?;
    Some(json!({
        "id": &message.id,
        "role": role,
        "content": oxideterm_ai::sanitize_for_ai(&message.content),
        "timestamp": message.timestamp_ms,
    }))
}

fn native_plugin_ai_role_label(role: oxideterm_ai::AiChatRole) -> Option<&'static str> {
    match role {
        oxideterm_ai::AiChatRole::User => Some("user"),
        oxideterm_ai::AiChatRole::Assistant => Some("assistant"),
        oxideterm_ai::AiChatRole::System => Some("system"),
        oxideterm_ai::AiChatRole::Tool => None,
    }
}

// Subscription samples never retain bodies, even while the last message is streaming.
pub fn native_plugin_ai_message_sample(chat: &oxideterm_ai::AiChatState) -> Value {
    Value::Array(
        chat.conversations
            .iter()
            .filter_map(|conversation| {
                let mut count = 0usize;
                let mut last = None;
                for message in &conversation.messages {
                    if let Some(role) = native_plugin_ai_role_label(message.role) {
                        count += 1;
                        last = Some((&message.id, role));
                    }
                }
                let (id, role) = last?;
                Some(json!({
                    "conversationId": &conversation.id,
                    "messageCount": count,
                    "messageId": id,
                    "role": role,
                }))
            })
            .collect(),
    )
}

fn native_plugin_ai_message_count_map(snapshot: &Value) -> HashMap<&str, u64> {
    snapshot
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|conversation| {
            let id = conversation.get("conversationId").and_then(Value::as_str)?;
            let count = conversation
                .get("messageCount")
                .and_then(Value::as_u64)
                .unwrap_or_default();
            Some((id, count))
        })
        .collect()
}

pub(crate) fn native_plugin_ai_new_message_events(
    snapshot: Value,
    previous: &Value,
) -> impl Iterator<Item = Value> + '_ {
    let previous_counts = native_plugin_ai_message_count_map(previous);
    let messages = match snapshot {
        Value::Array(messages) => messages,
        _ => Vec::new(),
    };
    messages.into_iter().filter_map(move |message| {
        let count = message.get("messageCount")?.as_u64()?;
        let id = message.get("conversationId")?.as_str()?;
        (count > previous_counts.get(id).copied().unwrap_or_default()).then(|| {
            json!({
                "conversationId": id,
                "messageId": message["messageId"],
                "role": message["role"],
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_response_exposes_models_without_conversation_or_provider_identity() {
        let snapshot = json!({
            "activeProvider": {
                "type": "openai-compatible",
                "displayName": "Private provider account",
                "token": "secret-token",
            },
            "availableModels": ["model-a", "model-b"],
            "conversations": [{ "title": "Private conversation" }],
            "messagesByConversation": {
                "conversation-1": [{ "content": "private prompt" }],
            },
        });
        let response = native_plugin_ai_response(
            plugin_runtime::PluginHostCall {
                request_id: "ai.getCatalog".to_string(),
                namespace: "ai".to_string(),
                method: "getCatalog".to_string(),
                args: Value::Null,
            },
            &snapshot,
        );
        let plugin_runtime::PluginResponseResult::Ok { value } = response.result else {
            panic!("AI catalog should return safe metadata");
        };

        assert_eq!(value["activeProviderType"], json!("openai-compatible"));
        assert_eq!(value["availableModels"], json!(["model-a", "model-b"]));
        let serialized = value.to_string();
        assert!(!serialized.contains("Private provider account"));
        assert!(!serialized.contains("secret-token"));
        assert!(!serialized.contains("Private conversation"));
        assert!(!serialized.contains("private prompt"));
    }
}
