// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use zeroize::Zeroizing;

use crate::{
    LocalProcessSpec, TerminalTriggerAction, TerminalTriggerError, TriggerMatched,
    compiler::MAX_ACTION_FIELD_BYTES,
};

pub(crate) const MAX_EXPANDED_ACTION_BYTES: usize = 64 * 1024;

/// An expanded action whose output-derived fields are zeroized on drop.
pub enum ExpandedTriggerAction {
    OpenUrl {
        url: Zeroizing<String>,
    },
    SendText {
        text: Zeroizing<String>,
        append_enter: bool,
    },
    RunQuickCommand {
        quick_command_id: String,
        bindings: std::collections::BTreeMap<String, Zeroizing<String>>,
    },
    LaunchLocalProcess {
        process: ExpandedLocalProcessSpec,
    },
}

/// An expanded local process specification that preserves argument boundaries.
pub enum ExpandedLocalProcessSpec {
    DirectProgram {
        executable: Zeroizing<String>,
        arguments: Vec<Zeroizing<String>>,
        working_directory: Option<Zeroizing<String>>,
    },
    ExplicitShell {
        shell_executable: Zeroizing<String>,
        arguments: Vec<Zeroizing<String>>,
        working_directory: Option<Zeroizing<String>>,
    },
}

impl TerminalTriggerAction {
    pub fn expand(
        &self,
        matched: &TriggerMatched,
    ) -> Result<ExpandedTriggerAction, TerminalTriggerError> {
        match self {
            Self::OpenUrl { url } => Ok(ExpandedTriggerAction::OpenUrl {
                url: expand_template(url, matched)?,
            }),
            Self::CustomLink { .. } | Self::CustomMenu { .. } | Self::ShowTooltip { .. } => {
                Err(TerminalTriggerError::InvalidTemplate)
            }
            Self::SendText { text, append_enter } => Ok(ExpandedTriggerAction::SendText {
                text: expand_terminal_text(text, matched)?,
                append_enter: *append_enter,
            }),
            Self::RunQuickCommand {
                quick_command_id,
                bindings,
            } => Ok(ExpandedTriggerAction::RunQuickCommand {
                quick_command_id: quick_command_id.clone(),
                bindings: bindings
                    .iter()
                    .map(|(k, v)| {
                        let value = expand_terminal_text(v, matched)?;
                        if value.is_empty() || value.len() > MAX_ACTION_FIELD_BYTES {
                            return Err(TerminalTriggerError::InvalidTemplate);
                        }
                        Ok((k.clone(), value))
                    })
                    .collect::<Result<_, _>>()?,
            }),
            Self::LaunchLocalProcess { process } => Ok(ExpandedTriggerAction::LaunchLocalProcess {
                process: expand_process(process, matched)?,
            }),
        }
    }
}

fn expand_process(
    process: &LocalProcessSpec,
    matched: &TriggerMatched,
) -> Result<ExpandedLocalProcessSpec, TerminalTriggerError> {
    match process {
        LocalProcessSpec::DirectProgram {
            executable,
            arguments,
            working_directory,
        } => Ok(ExpandedLocalProcessSpec::DirectProgram {
            executable: Zeroizing::new(executable.clone()),
            arguments: expand_arguments(arguments, matched)?,
            working_directory: clone_optional(working_directory.as_deref()),
        }),
        LocalProcessSpec::ExplicitShell {
            shell_executable,
            arguments,
            working_directory,
        } => Ok(ExpandedLocalProcessSpec::ExplicitShell {
            shell_executable: Zeroizing::new(shell_executable.clone()),
            arguments: expand_arguments(arguments, matched)?,
            working_directory: clone_optional(working_directory.as_deref()),
        }),
    }
}

fn expand_arguments(
    arguments: &[String],
    matched: &TriggerMatched,
) -> Result<Vec<Zeroizing<String>>, TerminalTriggerError> {
    arguments
        .iter()
        .map(|argument| expand_template(argument, matched))
        .collect()
}

fn clone_optional(value: Option<&str>) -> Option<Zeroizing<String>> {
    value.map(|value| Zeroizing::new(value.to_owned()))
}

pub fn expand_command_body(
    template: &str,
    matched: &TriggerMatched,
) -> Result<Zeroizing<String>, TerminalTriggerError> {
    expand_with(template, true, |name| {
        if valid_variable_name(name) {
            matched.capture(name)
        } else {
            None
        }
    })
}

pub fn expand_template(
    template: &str,
    matched: &TriggerMatched,
) -> Result<Zeroizing<String>, TerminalTriggerError> {
    expand_with(template, false, |name| matched.capture(name))
}

fn expand_terminal_text(
    template: &str,
    matched: &TriggerMatched,
) -> Result<Zeroizing<String>, TerminalTriggerError> {
    expand_with(template, true, |name| matched.capture(name))
}

fn expand_with<'a>(
    template: &str,
    terminal_input: bool,
    capture: impl Fn(&str) -> Option<&'a str>,
) -> Result<Zeroizing<String>, TerminalTriggerError> {
    let mut expanded = Zeroizing::new(String::with_capacity(template.len()));
    let mut cursor = 0;
    while let Some(relative_start) = template[cursor..].find("${") {
        let start = cursor + relative_start;
        expanded.push_str(&template[cursor..start]);
        let name_start = start + 2;
        let Some(relative_end) = template[name_start..].find('}') else {
            return Err(TerminalTriggerError::InvalidTemplate);
        };
        let end = name_start + relative_end;
        let name = &template[name_start..end];
        let Some(value) = capture(name) else {
            return Err(TerminalTriggerError::UnknownCapture(name.to_string()));
        };
        // Only the user's template may supply keystrokes. A multiline
        // capture can still be passed as one opaque process argument.
        if terminal_input && value.chars().any(char::is_control) {
            return Err(TerminalTriggerError::InvalidTemplate);
        }
        if expanded.len().saturating_add(value.len()) > MAX_EXPANDED_ACTION_BYTES {
            return Err(TerminalTriggerError::ExpandedActionTooLarge);
        }
        expanded.push_str(value);
        cursor = end + 1;
    }
    expanded.push_str(&template[cursor..]);
    if expanded.len() > MAX_EXPANDED_ACTION_BYTES {
        return Err(TerminalTriggerError::ExpandedActionTooLarge);
    }
    Ok(expanded)
}

pub(crate) fn template_variables(template: &str) -> Result<Vec<&str>, TerminalTriggerError> {
    if template.len() > MAX_ACTION_FIELD_BYTES {
        return Err(TerminalTriggerError::FieldTooLong {
            field: "action.template",
            limit: MAX_ACTION_FIELD_BYTES,
        });
    }
    let mut variables = Vec::new();
    let mut cursor = 0;
    while let Some(relative_start) = template[cursor..].find("${") {
        let name_start = cursor + relative_start + 2;
        let Some(relative_end) = template[name_start..].find('}') else {
            return Err(TerminalTriggerError::InvalidTemplate);
        };
        let end = name_start + relative_end;
        let name = &template[name_start..end];
        if !valid_capture_reference(name) {
            return Err(TerminalTriggerError::InvalidTemplate);
        }
        variables.push(name);
        cursor = end + 1;
    }
    Ok(variables)
}

pub(crate) fn valid_capture_reference(name: &str) -> bool {
    let key = name.strip_prefix("prev.").unwrap_or(name);
    valid_variable_name(key)
        || (matches!(key.as_bytes().first(), Some(b'1'..=b'9'))
            && key.bytes().all(|c| c.is_ascii_digit()))
}

pub(crate) fn valid_variable_name(name: &str) -> bool {
    let mut characters = name.chars();
    let Some(first) = characters.next() else {
        return false;
    };
    (first == '_' || first.is_ascii_alphabetic())
        && characters.all(|character| character == '_' || character.is_ascii_alphanumeric())
}
