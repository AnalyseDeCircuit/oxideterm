use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{AiChatMessage, AiChatRole, sanitize_for_ai, stream_state::truncate_to_char_count};

pub const AI_CROSS_CONVERSATION_MAX_DEPTH: u8 = 1;
pub const AI_CONVERSATION_READ_MAX_CHARS: usize = 10_000;
pub const AI_CONVERSATION_MESSAGE_EXCERPT_CHARS: usize = 1_500;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiCrossConversationMeta {
    pub source_conversation_id: String,
    pub source_title: String,
    pub depth: u8,
    pub mode: String,
}

pub fn message_cross_conversation_meta(message: &AiChatMessage) -> Option<AiCrossConversationMeta> {
    serde_json::from_value(message.turn.as_ref()?.get("crossConversation")?.clone()).ok()
}

pub fn set_message_cross_conversation_meta(
    message: &mut AiChatMessage,
    meta: &AiCrossConversationMeta,
) {
    let turn = message.turn.get_or_insert(Value::Null);
    if !turn.is_object() {
        *turn = json!({});
    }
    turn["crossConversation"] = json!(meta);
}

pub fn conversation_turn_cross_depth(messages: &[AiChatMessage]) -> u8 {
    messages
        .iter()
        .rev()
        .find(|message| message.role == AiChatRole::User)
        .and_then(message_cross_conversation_meta)
        .map_or(0, |meta| meta.depth)
}

pub struct AiSendConversationMessageArgs {
    pub target_conversation_id: Option<String>,
    pub create_title: Option<String>,
    pub message: String,
    pub enqueue: bool,
}

pub fn ai_parse_send_conversation_message_args(
    current_conversation_id: &str,
    args: &Value,
) -> Result<AiSendConversationMessageArgs, String> {
    let object = args
        .as_object()
        .ok_or("Expected conversation message arguments.")?;
    crate::application_tools::validate_send_conversation_message(object)
        .map_err(|err| err.to_string())?;
    let target = args["conversation_id"].as_str().map(str::trim);
    if target == Some(current_conversation_id) {
        return Err("Cannot send a message to the current conversation.".into());
    }
    Ok(AiSendConversationMessageArgs {
        target_conversation_id: target.map(str::to_owned),
        create_title: args["create_title"]
            .as_str()
            .map(|title| sanitize_for_ai(title.trim())),
        message: sanitize_for_ai(args["message"].as_str().expect("validated message").trim()),
        enqueue: args["mode"] != "note",
    })
}

fn anchor(message: &AiChatMessage) -> Option<&crate::AiChatMessageMetadata> {
    message
        .metadata
        .as_ref()
        .filter(|meta| meta.kind == "compaction-anchor")
}

fn transcript_messages(
    messages: &[AiChatMessage],
    include_archived: bool,
) -> impl Iterator<Item = (&AiChatMessage, bool)> {
    // Each archive replaces a prefix of its parent. Yield its marker only after its originals.
    let mut levels = vec![(messages.iter(), None)];
    std::iter::from_fn(move || {
        loop {
            let archived = levels.len() > 1;
            if let Some(message) = levels.last_mut()?.0.next() {
                if include_archived
                    && let Some(originals) =
                        anchor(message).and_then(|meta| meta.original_messages.as_ref())
                {
                    levels.push((originals.iter(), Some(message)));
                    continue;
                }
                return Some((message, archived));
            }
            if let (_, Some(marker)) = levels.pop()? {
                return Some((marker, levels.len() > 1));
            }
        }
    })
}

fn push_text(body: &mut String, value: Option<&str>) {
    if let Some(text) = value.filter(|s| !s.is_empty()) {
        if !body.is_empty() {
            body.push('\n');
        }
        body.push_str(&sanitize_for_ai(text));
    }
}

fn push_tool_summary(body: &mut String, result: &Value) {
    // Output, arguments, and data may contain credentials or attachments.
    push_text(body, result["summary"].as_str());
    push_text(
        body,
        result["error"]["message"]
            .as_str()
            .or(result["error"].as_str()),
    );
}

fn transcript_role(message: &AiChatMessage) -> Option<&'static str> {
    if anchor(message).is_some() {
        return Some("summary");
    }
    Some(match message.role {
        AiChatRole::System if message.content.trim().is_empty() => return None,
        AiChatRole::System => "system",
        AiChatRole::User => "user",
        AiChatRole::Assistant => "assistant",
        AiChatRole::Tool => "tool",
    })
}

fn transcript_body(message: &AiChatMessage) -> String {
    let mut body = String::new();
    if message.role == AiChatRole::Tool {
        if let Ok(result) = serde_json::from_str::<Value>(&message.content) {
            push_text(
                &mut body,
                result.pointer("/meta/toolName").and_then(Value::as_str),
            );
            push_tool_summary(&mut body, &result);
        }
        return body;
    }
    for call in &message.tool_calls {
        push_text(
            &mut body,
            call["name"]
                .as_str()
                .or_else(|| call.pointer("/function/name")?.as_str()),
        );
        push_tool_summary(&mut body, &call["result"]);
        if call["result"]["summary"].as_str().is_none() {
            push_text(&mut body, call["summary"].as_str());
        }
    }
    push_text(&mut body, Some(&message.content));
    body
}

fn literal_query(query: Option<&str>) -> Result<Regex, regex::Error> {
    RegexBuilder::new(&regex::escape(query.unwrap_or_default().trim()))
        .case_insensitive(true)
        .build()
}

fn excerpt_at(text: &str, found: std::ops::Range<usize>, limit: usize) -> String {
    let start = if text[..found.end].chars().count() > limit {
        text[..found.start]
            .char_indices()
            .rev()
            .nth(31)
            .map_or(0, |(i, _)| i)
    } else {
        0
    };
    truncate_to_char_count(&text[start..], limit)
}

pub fn ai_format_conversation_transcript_page(
    conversation_id: &str,
    title: &str,
    messages: &[AiChatMessage],
    query: Option<&str>,
    include_archived: bool,
    offset: usize,
    limit: usize,
) -> Value {
    let mut total = 0;
    let mut entries = Vec::new();
    if let Ok(query) = literal_query(query) {
        for (message, archived) in transcript_messages(messages, include_archived) {
            let Some(role) = transcript_role(message) else {
                continue;
            };
            let on_page = total >= offset && entries.len() < limit.clamp(1, 50);
            let role_match = query.is_match(role);
            if role_match && !on_page {
                total += 1;
                continue;
            }
            let body = transcript_body(message);
            let found = if role_match {
                0..0
            } else {
                let Some(found) = query.find(&body) else {
                    continue;
                };
                found.range()
            };
            if on_page {
                let content = excerpt_at(&body, found, AI_CONVERSATION_MESSAGE_EXCERPT_CHARS);
                entries.push(json!({ "role": role, "content": content, "archived": archived }));
            }
            total += 1;
        }
    }
    let title = truncate_to_char_count(&sanitize_for_ai(title), 160);
    let id = truncate_to_char_count(conversation_id, 256);
    let header = |returned| {
        let end = offset.saturating_add(returned);
        let more = end < total;
        json!({
            "conversationId": id, "title": title, "totalMatches": total, "offset": offset,
            "returned": returned, "hasMore": more, "nextOffset": more.then_some(end),
            "truncated": more, "messages": []
        })
    };
    let mut accepted = Vec::new();
    let mut used = 0;
    for mut entry in entries {
        let header_chars = header(accepted.len() + 1).to_string().chars().count();
        let available =
            AI_CONVERSATION_READ_MAX_CHARS - header_chars - usize::from(!accepted.is_empty());
        let size = entry.to_string().chars().count();
        if used + size > available {
            if accepted.is_empty() {
                // Escaped control characters can fill even the first page. Keep the cursor advancing.
                let text = entry["content"].as_str().expect("transcript content");
                let keep = text.chars().count().saturating_sub(size - available);
                entry["content"] = truncate_to_char_count(text, keep).into();
                accepted.push(entry);
            }
            break;
        }
        used += size + usize::from(!accepted.is_empty());
        accepted.push(entry);
    }
    let mut page = header(accepted.len());
    page["messages"] = Value::Array(accepted);
    page
}

#[cfg(not(target_family = "wasm"))]
fn page_args(args: &Value) -> (usize, usize) {
    let offset = args["offset"].as_u64().unwrap_or(0).min(100_000);
    let limit = args["limit"].as_u64().unwrap_or(20).clamp(1, 50);
    (offset as usize, limit as usize)
}

/// Read a committed branch. Cross-conversation reads must explicitly select
/// a different conversation and always use its own active branch.
#[cfg(not(target_family = "wasm"))]
pub fn ai_query_conversation_history(
    store: &crate::ConversationStore,
    current_conversation_id: &str,
    current_branch: String,
    current: bool,
    args: &Value,
) -> Result<Value, String> {
    if current {
        let branch = store
            .conversation_head(current_conversation_id)
            .ok()
            .flatten()
            .map(|head| head.active_branch)
            .unwrap_or(current_branch);
        ai_read_conversation_transcript_from_store(store, current_conversation_id, &branch, args)
    } else {
        match args.get("action").and_then(Value::as_str) {
            Some("list") => {
                ai_list_other_conversations_from_store(store, current_conversation_id, args)
            }
            Some("read") => {
                let target_id = args
                    .get("conversation_id")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|id| !id.is_empty())
                    .ok_or_else(|| "Missing target `conversation_id` for read.".to_string())?;
                if target_id == current_conversation_id {
                    return Err(
                        "Use `read_conversation_transcript` to read the current conversation."
                            .to_string(),
                    );
                }
                let head = store
                    .conversation_head(target_id)
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| format!("Conversation `{target_id}` was not found."))?;
                ai_read_conversation_transcript_from_store(
                    store,
                    target_id,
                    &head.active_branch,
                    args,
                )
            }
            _ => Err("Unsupported `read_other_conversation` action.".to_string()),
        }
    }
}

#[cfg(not(target_family = "wasm"))]
pub fn ai_read_conversation_transcript_from_store(
    store: &crate::ConversationStore,
    conversation_id: &str,
    branch: &str,
    args: &Value,
) -> Result<Value, String> {
    let chat = store
        .export_conversation(conversation_id, branch)
        .map_err(|err| err.to_string())?;
    let (offset, limit) = page_args(args);
    Ok(ai_format_conversation_transcript_page(
        &chat.id,
        &chat.title,
        &chat.messages,
        args["query"].as_str(),
        args["include_archived"].as_bool().unwrap_or(true),
        offset,
        limit,
    ))
}

#[cfg(not(target_family = "wasm"))]
pub fn ai_list_other_conversations_from_store(
    store: &crate::ConversationStore,
    current_conversation_id: &str,
    args: &Value,
) -> Result<Value, String> {
    let heads = store
        .list_conversation_heads(false, None, 200)
        .map_err(|err| err.to_string())?;
    let (offset, limit) = page_args(args);
    let query = literal_query(args["query"].as_str()).map_err(|err| err.to_string())?;
    let archives = args["include_archived"].as_bool().unwrap_or(false);
    let mut scanned = 0;
    let mut total = 0;
    let mut rows = Vec::new();
    for head in heads {
        let chat = head.conversation;
        if chat.id == current_conversation_id {
            continue;
        }
        let title = sanitize_for_ai(&chat.title);
        let mut snippet = None;
        if !query.is_match(&title) {
            if scanned == 60 {
                continue;
            }
            scanned += 1;
            let messages = if archives {
                store
                    .export_conversation(&chat.id, &head.active_branch)
                    .map(|c| c.messages)
            } else {
                store
                    .page(
                        &chat.id,
                        &head.active_branch,
                        None,
                        crate::HISTORY_PAGE_SIZE,
                    )
                    .map(|p| p.messages)
            }
            .map_err(|err| err.to_string())?;
            snippet = transcript_messages(&messages, archives).find_map(|(message, _)| {
                let body = transcript_body(message);
                query
                    .find(&body)
                    .map(|hit| excerpt_at(&body, hit.range(), 240))
            });
            if snippet.is_none() {
                continue;
            }
        }
        if total >= offset && rows.len() < limit {
            rows.push(json!({
                "conversationId": chat.id, "title": title, "updatedAtMs": chat.updated_at_ms,
                "turnCount": chat.turn_count, "messageCount": chat.message_count, "snippet": snippet
            }));
        }
        total += 1;
    }
    Ok(json!({
        "total": total, "offset": offset, "returned": rows.len(),
        "hasMore": offset + rows.len() < total, "conversations": rows
    }))
}
