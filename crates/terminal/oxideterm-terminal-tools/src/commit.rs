// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_ai::{
    AiChatMessage, AiChatRole, AiChatStreamConfig, AiStreamEvent, stream_chat_completion_with,
};
use oxideterm_environment::{GitStagedDiffContext, GitStagedDiffOutcome};
pub const TERMINAL_GIT_AI_DIFF_MAX_CHARS: usize = 24_000;
const TERMINAL_GIT_COMMIT_SUBJECT_MAX_CHARS: usize = 96;
#[derive(Debug, Eq, PartialEq)]
pub enum TerminalGitAiCommitMessageOutcome {
    Ready(String),
    InvalidMessage,
    EmptyStagedDiff,
    NotRepository,
    GitUnavailable,
    CwdUnavailable,
    Error(String),
}

pub async fn terminal_git_generate_ai_commit_message(
    diff_outcome: GitStagedDiffOutcome,
    mut config: AiChatStreamConfig,
    provider_id: Option<String>,
    requires_key: bool,
    key_store: oxideterm_ai::AiProviderKeyStore,
    api_key_not_found: String,
    failed_to_get_key: String,
    max_context_chars: usize,
) -> TerminalGitAiCommitMessageOutcome {
    let diff_context = match diff_outcome {
        GitStagedDiffOutcome::Ready(context) => context,
        GitStagedDiffOutcome::Empty => return TerminalGitAiCommitMessageOutcome::EmptyStagedDiff,
        GitStagedDiffOutcome::NotRepository => {
            return TerminalGitAiCommitMessageOutcome::NotRepository;
        }
        GitStagedDiffOutcome::GitUnavailable => {
            return TerminalGitAiCommitMessageOutcome::GitUnavailable;
        }
        GitStagedDiffOutcome::CwdUnavailable => {
            return TerminalGitAiCommitMessageOutcome::CwdUnavailable;
        }
        GitStagedDiffOutcome::Error(error) => {
            return TerminalGitAiCommitMessageOutcome::Error(error.message().to_string());
        }
    };

    if let Some(provider_id) = provider_id {
        let key_result =
            tokio::task::spawn_blocking(move || key_store.get_provider_key(&provider_id))
                .await
                .map_err(|error| error.to_string())
                .and_then(|result| result.map_err(|error| error.to_string()));
        match key_result {
            Ok(api_key) => {
                let has_key = api_key.as_ref().is_some_and(|key| !key.trim().is_empty());
                if requires_key && !has_key {
                    return TerminalGitAiCommitMessageOutcome::Error(api_key_not_found);
                }
                // The provider key stays inside the short-lived stream config;
                // it is never stored in UI state, logs, or the generated prompt.
                config.api_key = api_key.map(oxideterm_ai::SharedAiProviderKey::new);
            }
            Err(_) if requires_key => {
                return TerminalGitAiCommitMessageOutcome::Error(failed_to_get_key);
            }
            Err(_) => {}
        }
    }

    let messages = terminal_git_ai_commit_messages(terminal_git_ai_diff_context(
        &diff_context,
        max_context_chars,
    ));
    drop(diff_context);
    let mut generated = String::new();
    let mut result = None;
    stream_chat_completion_with(
        config,
        oxideterm_ai::sanitize_api_messages_for_provider(messages),
        |event| {
            match event {
                AiStreamEvent::Content(chunk) => {
                    // A single subject is at most 96 characters; tolerate wrappers
                    // and explanations but never retain a whole model transcript.
                    if generated.len().saturating_add(chunk.len()) > 4096 {
                        result = Some(TerminalGitAiCommitMessageOutcome::InvalidMessage);
                    } else {
                        generated.push_str(&chunk);
                    }
                }
                AiStreamEvent::Done => {
                    result = Some(TerminalGitAiCommitMessageOutcome::Ready(std::mem::take(
                        &mut generated,
                    )))
                }
                AiStreamEvent::Error(message) => {
                    result = Some(TerminalGitAiCommitMessageOutcome::Error(message))
                }
                _ => {}
            }
            result.is_none()
        },
        std::future::pending(),
    )
    .await;
    result.unwrap_or_else(|| {
        TerminalGitAiCommitMessageOutcome::Error("AI commit message generation stopped".to_string())
    })
}

fn terminal_git_ai_diff_context(context: &GitStagedDiffContext, max_chars: usize) -> String {
    let mut prompt_context = String::new();
    prompt_context.push_str("### git diff --cached --stat\n");
    prompt_context.push_str(context.stat());
    prompt_context.push_str("\n\n### git diff --cached --patch\n");
    prompt_context.push_str(context.patch());

    // Diff content crosses the AI boundary here. Redact credential-like values
    // before truncation so no preserved prefix can keep a raw secret.
    terminal_git_truncate_ai_context(oxideterm_ai::sanitize_for_ai(&prompt_context), max_chars)
}

fn terminal_git_ai_commit_messages(diff_context: String) -> Vec<AiChatMessage> {
    vec![
        terminal_git_ai_chat_message(
            "terminal-git-commit-system",
            AiChatRole::System,
            "You are OxideTerm's Git commit message assistant. Generate exactly one single-line Git commit subject for the staged changes. Prefer Conventional Commit style when it naturally fits. Use imperative present tense. Do not include markdown, quotes, bullets, explanations, or a git command. Keep it concise.",
        ),
        terminal_git_ai_chat_message(
            "terminal-git-commit-user",
            AiChatRole::User,
            format!(
                "Generate a commit subject for these staged changes:\n\n{}",
                diff_context
            ),
        ),
    ]
}

fn terminal_git_ai_chat_message(
    id: &'static str,
    role: AiChatRole,
    content: impl Into<String>,
) -> AiChatMessage {
    AiChatMessage {
        id: id.to_string(),
        role,
        content: content.into(),
        timestamp_ms: 0,
        model: None,
        context: None,
        thinking_content: None,
        is_streaming: false,
        metadata: None,
        tool_call_id: None,
        tool_calls: Vec::new(),
        turn: None,
        transcript_ref: None,
        summary_ref: None,
        branches: None,
        suggestions: Vec::new(),
    }
}

fn terminal_git_truncate_ai_context(mut context: String, max_chars: usize) -> String {
    if max_chars == 0 {
        return context;
    }
    let Some((end, _)) = context.char_indices().nth(max_chars) else {
        return context;
    };
    context.truncate(end);
    context.push_str("\n\n[OxideTerm truncated the staged diff before sending it to the model.]");
    context
}

pub fn terminal_git_clean_ai_commit_subject(text: &str) -> Option<String> {
    let mut subject = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .find(|line| !line.starts_with("```"))?;

    if let Some(rest) = subject.strip_prefix("- ") {
        subject = rest.trim();
    }
    if let Some(rest) = subject.strip_prefix("$ ") {
        subject = rest.trim();
    }
    if let Some(rest) = subject.strip_prefix("git commit -m ") {
        subject = rest.trim();
    }

    let mut cleaned = subject
        .trim_matches(|ch| matches!(ch, '"' | '\'' | '`'))
        .trim()
        .to_string();
    if cleaned.is_empty() || cleaned.chars().any(char::is_control) {
        return None;
    }
    if cleaned.chars().count() > TERMINAL_GIT_COMMIT_SUBJECT_MAX_CHARS {
        cleaned = cleaned
            .chars()
            .take(TERMINAL_GIT_COMMIT_SUBJECT_MAX_CHARS)
            .collect();
    }
    Some(cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ai_commit_message_becomes_an_editable_subject() {
        assert_eq!(
            terminal_git_clean_ai_commit_subject("feat: add terminal git actions").as_deref(),
            Some("feat: add terminal git actions")
        );
        assert_eq!(
            terminal_git_clean_ai_commit_subject("git commit -m \"fix: quote branch names\"")
                .as_deref(),
            Some("fix: quote branch names")
        );
    }

    #[test]
    fn ai_commit_message_rejects_empty_or_control_output() {
        assert!(terminal_git_clean_ai_commit_subject("```").is_none());
        assert!(terminal_git_clean_ai_commit_subject("feat: bad\nname\u{7}").is_some());
        assert!(terminal_git_clean_ai_commit_subject("feat: bad\u{7}name").is_none());
    }

    #[test]
    fn ai_diff_context_is_sanitized_before_truncation() {
        let context = GitStagedDiffContext::new(
            " secrets.txt | 1 +\n",
            "+OPENAI_API_KEY=sk-test-secret\n+safe line\n",
        )
        .unwrap();
        let prompt = terminal_git_ai_diff_context(&context, 200);
        assert!(!prompt.contains("sk-test-secret"));
        assert!(prompt.contains("[REDACTED]"));
    }
}
