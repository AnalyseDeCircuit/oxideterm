use super::{
    TerminalCommandSuggestion, TerminalCommandSuggestionKind, TerminalFigArgType, TerminalFigSpec,
    TerminalFigSubcommandSpec,
};
use crate::TerminalShellParseResult;

#[derive(Default)]
pub(super) struct FigIndex {
    commands: std::collections::HashMap<String, usize>,
    subcommands: Vec<std::collections::HashMap<String, usize>>,
}
impl FigIndex {
    pub(super) fn new(specs: &[TerminalFigSpec]) -> Self {
        let mut result = Self::default();
        for (i, s) in specs.iter().enumerate() {
            result.commands.entry(s.name.clone()).or_insert(i);
            let mut subs = std::collections::HashMap::new();
            for (j, sub) in s.subcommands.iter().enumerate() {
                subs.entry(sub.name.clone()).or_insert(j);
            }
            result.subcommands.push(subs);
        }
        result
    }
}
pub fn terminal_command_fig_suggestions(
    parsed: &TerminalShellParseResult,
    specs: &[TerminalFigSpec],
) -> Vec<TerminalCommandSuggestion> {
    suggestions(parsed, specs, None)
}
pub(super) fn suggestions(
    parsed: &TerminalShellParseResult,
    specs: &[TerminalFigSpec],
    index: Option<&FigIndex>,
) -> Vec<TerminalCommandSuggestion> {
    if !parsed.reliable {
        return Vec::new();
    }
    let folded = zeroize::Zeroizing::new(parsed.current_token.value.to_lowercase());
    let query = folded.as_str();
    if parsed.current_token_index <= 0 {
        if query.is_empty() {
            return Vec::new();
        }
        return specs
            .iter()
            .filter(|spec| terminal_matches_prefix(&spec.name, query))
            .take(12)
            .map(|spec| TerminalCommandSuggestion {
                kind: TerminalCommandSuggestionKind::Command,
                label: spec.name.clone(),
                insert_text: format!("{} ", spec.name),
                description: Some(spec.description.clone()),
                executable: false,
                replacement: parsed.current_token.start..parsed.current_token.end,
                group_label_key: "terminal.command_bar.group_command",
                source_label_key: "terminal.command_bar.source_command",
                score: 700.0 + spec.name.len() as f64,
                risk: None,
                inline_safe: true,
            })
            .collect();
    }

    let Some(command_name) = parsed.command_name.as_deref() else {
        return Vec::new();
    };
    let pos = match index {
        Some(idx) => idx.commands.get(command_name).copied(),
        None => specs
            .iter()
            .position(|candidate| candidate.name == command_name),
    };
    let Some(pos) = pos else { return Vec::new() };
    let spec = &specs[pos];
    let active_subcommand = match index {
        Some(idx) if parsed.current_token_index > 1 => parsed.tokens
            [1..parsed.current_token_index as usize]
            .iter()
            .find_map(|t| {
                idx.subcommands[pos]
                    .get(&t.value)
                    .map(|&i| &spec.subcommands[i])
            }),
        Some(_) => None,
        None => active_fig_subcommand(parsed, spec),
    };
    let mut suggestions = Vec::new();
    if query.starts_with('-') {
        for option in active_subcommand
            .into_iter()
            .flat_map(|s| &s.options)
            .chain(&spec.options)
            .filter(|o| terminal_matches_prefix(&o.name, query))
            .take(12)
        {
            suggestions.push(TerminalCommandSuggestion {
                kind: TerminalCommandSuggestionKind::Option,
                label: option.name.clone(),
                insert_text: if option.args != TerminalFigArgType::None {
                    format!("{} ", option.name)
                } else {
                    option.name.clone()
                },
                description: option.description.clone(),
                executable: false,
                replacement: parsed.current_token.start..parsed.current_token.end,
                group_label_key: "terminal.command_bar.group_option",
                source_label_key: "terminal.command_bar.source_option",
                score: 620.0 + option.name.len() as f64,
                risk: None,
                inline_safe: true,
            });
        }
        return suggestions;
    }

    if active_subcommand.is_none() {
        for subcommand in spec
            .subcommands
            .iter()
            .filter(|s| query.is_empty() || terminal_matches_prefix(&s.name, query))
            .take(12)
        {
            suggestions.push(TerminalCommandSuggestion {
                kind: TerminalCommandSuggestionKind::Subcommand,
                label: subcommand.name.clone(),
                insert_text: format!("{} ", subcommand.name),
                description: subcommand.description.clone(),
                executable: false,
                replacement: parsed.current_token.start..parsed.current_token.end,
                group_label_key: "terminal.command_bar.group_command",
                source_label_key: "terminal.command_bar.source_command",
                score: 640.0 + subcommand.name.len() as f64,
                risk: None,
                inline_safe: true,
            });
        }
    }
    suggestions
}

pub fn active_fig_arg_type(
    parsed: &TerminalShellParseResult,
    specs: &[TerminalFigSpec],
) -> TerminalFigArgType {
    if !parsed.reliable || parsed.command_name.is_none() {
        return TerminalFigArgType::None;
    }
    let Some(spec) = specs
        .iter()
        .find(|candidate| candidate.name.as_str() == parsed.command_name.as_deref().unwrap_or(""))
    else {
        return TerminalFigArgType::None;
    };
    if parsed.current_token_index <= 0 {
        return TerminalFigArgType::None;
    }

    let active_subcommand = active_fig_subcommand(parsed, spec);
    let previous = parsed
        .tokens
        .get(parsed.current_token_index as usize - 1)
        .map(|token| token.value.as_str());
    if let Some(option) = previous.and_then(|previous| {
        active_subcommand
            .into_iter()
            .flat_map(|subcommand| subcommand.options.iter())
            .chain(spec.options.iter())
            .find(|option| option.name == previous && option.args != TerminalFigArgType::None)
    }) {
        return option.args;
    }

    if let Some(subcommand) = active_subcommand
        && parsed.current_token_index as usize
            > subcommand_token_index(parsed, spec).unwrap_or(usize::MAX)
        && matches!(
            subcommand.args,
            TerminalFigArgType::Path | TerminalFigArgType::File | TerminalFigArgType::Directory
        )
    {
        return subcommand.args;
    }

    match spec.args {
        TerminalFigArgType::Path | TerminalFigArgType::File | TerminalFigArgType::Directory => {
            spec.args
        }
        _ => TerminalFigArgType::None,
    }
}

fn active_fig_subcommand<'a>(
    parsed: &TerminalShellParseResult,
    spec: &'a TerminalFigSpec,
) -> Option<&'a TerminalFigSubcommandSpec> {
    let index = subcommand_token_index(parsed, spec)?;
    let value = parsed.tokens.get(index)?.value.as_str();
    spec.subcommands
        .iter()
        .find(|subcommand| subcommand.name == value)
}

fn subcommand_token_index(
    parsed: &TerminalShellParseResult,
    spec: &TerminalFigSpec,
) -> Option<usize> {
    if parsed.current_token_index <= 1 {
        return None;
    }
    parsed.tokens[1..parsed.current_token_index as usize]
        .iter()
        .position(|token| {
            spec.subcommands
                .iter()
                .any(|subcommand| subcommand.name == token.value)
        })
        .map(|index| index + 1)
}

fn terminal_matches_prefix(value: &str, query: &str) -> bool {
    value.to_lowercase().starts_with(query)
}
