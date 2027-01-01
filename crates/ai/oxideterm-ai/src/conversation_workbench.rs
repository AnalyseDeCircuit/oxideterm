use crate::{
    AiChatMessage, AiChatRole, AiConversation, ConversationHead, sanitize_for_persistence,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct AiConversationSessionScope {
    pub session_id: Option<String>,
    pub host_key: Option<String>,
    pub host_label: Option<String>,
}

fn nonempty(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|s| !s.is_empty())
}

fn field<'a>(conversation: &'a AiConversation, key: &str) -> Option<&'a str> {
    nonempty(conversation.session_metadata.as_ref()?.get(key)?.as_str())
}

fn session_id(conversation: &AiConversation) -> Option<&str> {
    nonempty(conversation.session_id.as_deref()).or_else(|| field(conversation, "sessionId"))
}

pub fn ai_conversation_session_scope(conversation: &AiConversation) -> AiConversationSessionScope {
    AiConversationSessionScope {
        session_id: session_id(conversation).map(str::to_owned),
        host_key: field(conversation, "hostKey").map(str::to_owned),
        host_label: field(conversation, "hostLabel").map(str::to_owned),
    }
}

pub fn store_ai_conversation_session_scope(
    conversation: &mut AiConversation,
    scope: &AiConversationSessionScope,
) {
    conversation.session_id = nonempty(scope.session_id.as_deref()).map(str::to_owned);
    let mut fields = match conversation.session_metadata.take() {
        Some(Value::Object(fields)) => fields,
        _ => Default::default(),
    };
    // A legacy fallback must not rebind a host-only conversation to the previous session.
    fields.remove("sessionId");
    for (name, value) in [
        ("hostKey", scope.host_key.as_deref()),
        ("hostLabel", scope.host_label.as_deref()),
    ] {
        if let Some(value) = nonempty(value) {
            fields.insert(name.into(), Value::String(value.to_owned()));
        } else {
            fields.remove(name);
        }
    }
    conversation.session_metadata = Some(Value::Object(fields));
}

impl AiConversationSessionScope {
    pub fn is_empty(&self) -> bool {
        nonempty(self.session_id.as_deref()).is_none()
            && nonempty(self.host_key.as_deref()).is_none()
    }

    pub fn matches_conversation(&self, conversation: &AiConversation) -> bool {
        nonempty(self.host_key.as_deref())
            .is_some_and(|key| field(conversation, "hostKey") == Some(key))
            || nonempty(self.session_id.as_deref())
                .is_some_and(|id| session_id(conversation) == Some(id))
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ConversationSearchQuery {
    pub text: String,
    pub archived: Option<bool>,
    pub pinned_only: bool,
    pub session_scope: Option<AiConversationSessionScope>,
    pub limit: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConversationSearchHit {
    pub head: ConversationHead,
    pub matched_title: bool,
    pub snippet: Option<String>,
    pub matched_message_id: Option<String>,
}

impl ConversationSearchQuery {
    pub fn includes(&self, conversation: &AiConversation) -> bool {
        self.archived.is_none_or(|a| a == conversation.archived)
            && (!self.pinned_only || conversation.pinned)
            && self
                .session_scope
                .as_ref()
                .is_none_or(|scope| scope.matches_conversation(conversation))
    }

    /// Hosts with separate branch storage can lend prefiltered active rows without copying attachments.
    pub fn search_in_memory_conversations<'a, I>(
        &self,
        rows: impl IntoIterator<Item = (ConversationHead, I)>,
    ) -> Vec<ConversationSearchHit>
    where
        I: DoubleEndedIterator<Item = &'a AiChatMessage>,
    {
        let terms = self.terms();
        let mut hits = Vec::new();
        for (head, messages) in rows {
            let mut candidate = ConversationMatch::new(head, &terms);
            for message in messages.rev() {
                if candidate.needs_body().is_none() {
                    break;
                }
                candidate.check_message(&message.id, &message.content);
            }
            if let Some(hit) = candidate.finish() {
                hits.push(hit);
            }
        }
        ConversationSearchHit::sort(&mut hits);
        hits.truncate(self.result_limit());
        hits
    }

    pub(crate) fn terms(&self) -> Vec<String> {
        self.text
            .split_whitespace()
            .map(str::to_lowercase)
            .collect()
    }

    pub(crate) fn result_limit(&self) -> usize {
        if self.limit == 0 {
            50
        } else {
            self.limit.clamp(1, 200)
        }
    }
}

pub fn search_in_memory_conversations(
    conversations: &[AiConversation],
    query: &ConversationSearchQuery,
) -> Vec<ConversationSearchHit> {
    query.search_in_memory_conversations(conversations.iter().filter(|c| query.includes(c)).map(
        |conversation| {
            let head = ConversationHead {
                conversation: conversation.metadata_only(),
                active_branch: "main".into(),
                revision: 0,
                metadata_revision: 0,
                title_revision: 0,
                structure_revision: 0,
            };
            (head, conversation.messages.iter())
        },
    ))
}

pub(crate) struct ConversationMatch<'a> {
    missing: Vec<&'a str>,
    hit: ConversationSearchHit,
}

impl<'a> ConversationMatch<'a> {
    pub(crate) fn new(head: ConversationHead, terms: &'a [String]) -> Self {
        let mut missing = Vec::new();
        if !terms.is_empty() {
            let title = head.conversation.title.to_lowercase();
            missing.extend(
                terms
                    .iter()
                    .map(String::as_str)
                    .filter(|term| !title.contains(*term)),
            );
        }
        let matched_title = !terms.is_empty() && missing.is_empty();
        Self {
            missing,
            hit: ConversationSearchHit {
                head,
                matched_title,
                snippet: None,
                matched_message_id: None,
            },
        }
    }

    pub(crate) fn needs_body(&self) -> Option<&ConversationHead> {
        (!self.missing.is_empty()).then_some(&self.hit.head)
    }

    // Terms may span turns. Keep the newest message contributing a missing term.
    pub(crate) fn check_message(&mut self, id: &str, text: &str) {
        let lower = text.to_lowercase();
        let mut first = None;
        self.missing.retain(|term| {
            if let Some(index) = lower.find(*term) {
                first = Some(first.unwrap_or(index).min(index));
                false
            } else {
                true
            }
        });
        if let Some(index) = first
            && self.hit.snippet.is_none()
        {
            self.hit.snippet = Some(snippet(text, index));
            self.hit.matched_message_id = Some(id.to_owned());
        }
    }

    pub(crate) fn finish(self) -> Option<ConversationSearchHit> {
        self.missing.is_empty().then_some(self.hit)
    }
}

impl ConversationSearchHit {
    pub fn sort(hits: &mut [Self]) {
        hits.sort_unstable_by(|a, b| {
            let left = &a.head.conversation;
            let right = &b.head.conversation;
            (
                right.pinned,
                b.matched_title,
                right.updated_at_ms,
                &right.id,
            )
                .cmp(&(left.pinned, a.matched_title, left.updated_at_ms, &left.id))
        });
    }
}

fn snippet(text: &str, lower_offset: usize) -> String {
    // Unicode lowercase can expand a character, so its byte offsets cannot slice the original.
    let mut bytes = 0;
    let index = text
        .char_indices()
        .find_map(|(index, ch)| {
            bytes += ch.to_lowercase().map(char::len_utf8).sum::<usize>();
            (bytes > lower_offset).then_some(index)
        })
        .unwrap_or(text.len());
    let start = text[..index]
        .char_indices()
        .rev()
        .nth(39)
        .map_or(0, |(i, _)| i);
    let mut output = String::new();
    let mut space = false;
    for ch in text[start..].chars().take(120) {
        if ch.is_whitespace() {
            space = !output.is_empty();
        } else {
            if space {
                output.push(' ');
                space = false;
            }
            output.push(ch);
        }
    }
    output
}

pub fn format_conversation_markdown(conversation: &AiConversation) -> String {
    let single_line = |s: &str| {
        sanitize_for_persistence(s)
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut markdown = format!("# {}\n\nOxideTerm", single_line(&conversation.title));
    if let Some(host) = field(conversation, "hostLabel") {
        markdown.push_str(" · ");
        markdown.push_str(&single_line(host));
    }
    markdown.push('\n');
    for message in &conversation.messages {
        let role = match message.role {
            AiChatRole::User => "User",
            AiChatRole::Assistant => "Assistant",
            AiChatRole::System | AiChatRole::Tool => continue,
        };
        let content = message.content.trim();
        if !content.is_empty() {
            markdown.push_str(&format!("\n## {role}\n\n"));
            markdown.push_str(&sanitize_for_persistence(content));
            markdown.push('\n');
        }
    }
    markdown
}
