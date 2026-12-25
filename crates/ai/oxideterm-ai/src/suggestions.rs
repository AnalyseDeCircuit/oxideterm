use std::sync::LazyLock;

use regex::Regex;

use crate::AiFollowUpSuggestion;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AiSuggestionParseResult {
    pub clean_content: String,
    pub suggestions: Vec<AiFollowUpSuggestion>,
    pub has_suggestions_block: bool,
}

const MAX_SUGGESTIONS: usize = 5;
const MAX_SUGGESTION_TEXT_LEN: usize = 200;
const MAX_SUGGESTION_ICON_LEN: usize = 30;

static BLOCK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<suggestions>\s*(.*?)\s*</suggestions>\s*$").unwrap());
static ITEM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s)<s\s+icon="([^"]+)">(.*?)</s>"#).unwrap());

pub fn parse_ai_suggestions(content: &str) -> AiSuggestionParseResult {
    let Some(block_match) = BLOCK.captures(content) else {
        return AiSuggestionParseResult {
            clean_content: content.to_string(),
            suggestions: Vec::new(),
            has_suggestions_block: false,
        };
    };
    let Some(whole_block) = block_match.get(0) else {
        return AiSuggestionParseResult {
            clean_content: content.to_string(),
            suggestions: Vec::new(),
            has_suggestions_block: false,
        };
    };
    let block_inner = block_match
        .get(1)
        .map(|matched| matched.as_str())
        .unwrap_or_default();
    let suggestions = ITEM
        .captures_iter(block_inner)
        .filter_map(|captures| {
            let icon = captures.get(1)?.as_str().trim();
            let text = captures.get(2)?.as_str().trim();
            // Tauri validates JavaScript string length, so character counts are
            // closer than UTF-8 byte counts for localized suggestion text.
            (!text.is_empty()
                && text.chars().count() <= MAX_SUGGESTION_TEXT_LEN
                && icon.chars().count() <= MAX_SUGGESTION_ICON_LEN)
                .then(|| AiFollowUpSuggestion {
                    icon: icon.to_string(),
                    text: text.to_string(),
                })
        })
        .take(MAX_SUGGESTIONS)
        .collect::<Vec<_>>();

    AiSuggestionParseResult {
        clean_content: content[..whole_block.start()].trim_end().to_string(),
        suggestions,
        has_suggestions_block: true,
    }
}

pub fn ai_has_partial_suggestions_block(content: &str) -> bool {
    content.contains("<suggestions>") && !content.contains("</suggestions>")
}

pub fn ai_visible_suggestion_content(content: &str) -> &str {
    // Rendering only needs the text boundary. Parse items when the turn ends.
    let Some(start) = content.find("<suggestions>") else {
        return content;
    };
    if !content.contains("</suggestions>") || BLOCK.is_match(&content[start..]) {
        return content[..start].trim_end();
    }
    content
}
