// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_editor_syntax::{LanguageId, SyntaxScope, SyntaxSession};

use crate::{SemanticClass, SemanticLineRole, SemanticShellDialect, scheme::Candidate};

pub(crate) fn shell_syntax_candidates(
    text: &str,
    role: SemanticLineRole,
    dialect: SemanticShellDialect,
    cache: &mut crate::CommandSyntax,
) -> Vec<Candidate> {
    // Shell grammar scopes apply only to submitted or active command lines;
    // terminal output keeps using deterministic semantic rules.
    if role != SemanticLineRole::Command {
        return Vec::new();
    }
    let offset = command_source_offset(text);
    let source = &text[offset..];
    if source.trim().is_empty() {
        return Vec::new();
    }
    let language = language_for(dialect, source);
    use oxideterm_editor_core::{BufferOffset, TextRange};
    use oxideterm_editor_syntax::SyntaxEdit;
    use zeroize::Zeroizing;
    if let Some((before, session)) = cache.session.as_mut() {
        if session.language_id() != language {
            cache.session = None;
        } else if before.as_str() != source {
            let prefix = source.floor_char_boundary(
                before
                    .bytes()
                    .zip(source.bytes())
                    .take_while(|(a, b)| a == b)
                    .count(),
            );
            let suffix = before[prefix..]
                .chars()
                .rev()
                .zip(source[prefix..].chars().rev())
                .take_while(|(a, b)| a == b)
                .map(|(a, _)| a.len_utf8())
                .sum::<usize>();
            let edit = SyntaxEdit::replace(
                before,
                TextRange::new(BufferOffset(prefix), BufferOffset(before.len() - suffix)),
                &source[prefix..source.len() - suffix],
            );
            if session.apply_edit(source, edit).is_ok() {
                *before = Zeroizing::new(source.to_owned());
            } else {
                cache.session = None;
            }
        }
    }
    if cache.session.is_none() {
        let Ok(session) = SyntaxSession::parse(language, source) else {
            return Vec::new();
        };
        cache.session = Some((Zeroizing::new(source.to_owned()), session));
    }
    let (_, session) = cache.session.as_ref().expect("parsed command");
    session
        .highlight_spans(source)
        .into_iter()
        .filter_map(|span| {
            let class = semantic_class_for_scope(span.scope)?;
            let start = offset + span.range.start.as_usize();
            let end = offset + span.range.end.as_usize();
            (start < end && end <= text.len())
                .then(|| Candidate::new(start..end, class, syntax_priority(class)))
        })
        .collect()
}

fn language_for(dialect: SemanticShellDialect, source: &str) -> LanguageId {
    match dialect {
        SemanticShellDialect::Bash => LanguageId::Bash,
        SemanticShellDialect::Zsh => LanguageId::Zsh,
        SemanticShellDialect::Fish => LanguageId::Fish,
        SemanticShellDialect::PowerShell => LanguageId::Powershell,
        SemanticShellDialect::Auto if looks_like_powershell(source) => LanguageId::Powershell,
        SemanticShellDialect::Auto => LanguageId::Bash,
    }
}

fn looks_like_powershell(source: &str) -> bool {
    let lower = source.to_ascii_lowercase();
    lower.contains("$env:")
        || lower.contains("$_")
        || lower.contains(" -eq ")
        || lower.contains(" -ne ")
        || lower.contains("write-host")
        || lower.split_whitespace().next().is_some_and(|command| {
            [
                "get-", "set-", "new-", "remove-", "invoke-", "start-", "stop-",
            ]
            .iter()
            .any(|prefix| command.starts_with(prefix))
        })
}

fn command_source_offset(text: &str) -> usize {
    const PROMPT_MARKERS: &[&str] = &["$ ", "# ", "% ", "> ", "❯ "];
    // Ignore marker-like text after quotes or shell operators so a command such
    // as `echo "price $ 5"` is never mistaken for a second prompt.
    PROMPT_MARKERS
        .iter()
        .filter_map(|marker| {
            let index = text.find(marker)?;
            let prefix = &text[..index];
            (index <= 256 && !prefix.contains(['\'', '"', ';', '|']))
                .then_some(index + marker.len())
        })
        .min()
        .unwrap_or(0)
}

fn semantic_class_for_scope(scope: SyntaxScope) -> Option<SemanticClass> {
    match scope {
        SyntaxScope::Comment => Some(SemanticClass::Comment),
        SyntaxScope::Function => Some(SemanticClass::Command),
        SyntaxScope::Keyword | SyntaxScope::Type => Some(SemanticClass::Keyword),
        SyntaxScope::Number => Some(SemanticClass::Number),
        SyntaxScope::Operator | SyntaxScope::Punctuation => Some(SemanticClass::Operator),
        SyntaxScope::String => Some(SemanticClass::String),
        SyntaxScope::Attribute
        | SyntaxScope::Constant
        | SyntaxScope::Namespace
        | SyntaxScope::Property
        | SyntaxScope::Variable => Some(SemanticClass::Variable),
    }
}

fn syntax_priority(class: SemanticClass) -> u8 {
    match class {
        SemanticClass::Comment => 125,
        SemanticClass::String => 120,
        SemanticClass::Command => 115,
        SemanticClass::Keyword => 112,
        SemanticClass::Variable => 108,
        SemanticClass::Operator => 106,
        SemanticClass::Number => 105,
        _ => 100,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matched(text: &str, dialect: SemanticShellDialect) -> Vec<(&str, SemanticClass)> {
        shell_syntax_candidates(
            text,
            SemanticLineRole::Command,
            dialect,
            &mut Default::default(),
        )
        .into_iter()
        .map(|candidate| (&text[candidate.span.range], candidate.span.class))
        .collect()
    }

    #[test]
    fn bash_parser_preserves_prompt_boundaries_and_shell_token_classes() {
        use SemanticClass::{Command, Keyword, Operator, String};
        let mut cache = crate::CommandSyntax::default();
        for (text, expected) in [
            (
                "user@host:~$ if [ -f \"$HOME/app.log\" ]; then echo ok; fi",
                &[
                    ("if", Keyword),
                    ("\"$HOME/app.log\"", String),
                    ("echo", Command),
                    (";", Operator),
                ][..],
            ),
            (
                "ps aux | grep node && echo done > result.log",
                &[("|", Operator), ("&&", Operator), (">", Operator)][..],
            ),
            (
                "echo \"price $ 5\"",
                &[("echo", Command), ("\"price $ 5\"", String)][..],
            ),
        ] {
            let matches: Vec<_> = shell_syntax_candidates(
                text,
                SemanticLineRole::Command,
                SemanticShellDialect::Bash,
                &mut cache,
            )
            .into_iter()
            .map(|c| (&text[c.span.range], c.span.class))
            .collect();
            for token in expected {
                assert!(
                    matches.contains(token),
                    "missing {token:?} in {text:?}: {matches:?}"
                );
            }
        }
    }

    #[test]
    fn powershell_parser_colors_cmdlets_variables_and_strings() {
        let text = "PS C:\\> Get-ChildItem $env:TEMP | Where-Object { $_.Name -eq 'logs' }";
        let matches = matched(text, SemanticShellDialect::PowerShell);

        assert!(matches.iter().any(|(value, class)| {
            *value == "Get-ChildItem" && *class == SemanticClass::Command
        }));
        assert!(matches.iter().any(|(value, class)| {
            value.contains("$env:TEMP") && *class == SemanticClass::Variable
        }));
        assert!(matches.contains(&("'logs'", SemanticClass::String)));
    }
}
