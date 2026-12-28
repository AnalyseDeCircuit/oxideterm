// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! The profile editor, interactive terminal and background SSH channels all
//! validate the same saved steps. Only references to credentials cross this boundary.

use oxideterm_connections::{LoginActions, PrivilegeResponseMode, SavedConnection};
use oxideterm_ssh::login::{Credential, MAX_STEPS, Reply, Step};
use std::collections::VecDeque;
use zeroize::Zeroizing;

pub fn bind_shell_login(
    config: &mut oxideterm_ssh::SshConfig,
    saved: &SavedConnection,
    settings: &oxideterm_settings::PersistedSettings,
) {
    config.shell_encoding = saved
        .options
        .terminal
        .encoding
        .map(crate::terminal_encoding_from_connection)
        .unwrap_or_else(|| {
            crate::terminal_encoding_from_settings(settings.terminal.terminal_encoding)
        });
    config.shell_login = saved
        .options
        .login_actions
        .as_ref()
        .filter(|actions| actions.enabled && config.discovery_origin.is_none())
        .map(|actions| {
            // A malformed enabled plan must stop the shell before it sends any commands.
            let steps = compile_steps(actions, &credentials(saved)).ok();
            std::sync::Arc::new(oxideterm_ssh::login::ShellLogin::new(
                &saved.id,
                (&saved.host, saved.port, &saved.username),
                config.shell_encoding,
                std::time::Duration::from_secs(actions.timeout_secs),
                steps,
            ))
        });
}

pub fn credentials(connection: &SavedConnection) -> Vec<Credential> {
    connection
        .privilege_credentials
        .iter()
        .filter(|c| {
            c.enabled
                && c.connection_id == connection.id
                && c.response_mode == PrivilegeResponseMode::PasswordOnly
        })
        .map(|c| Credential {
            connection_id: connection.id.clone(),
            id: c.id.clone(),
            label: c.label.clone(),
            revision: format!(
                "{}:{}:{}:{}:{}",
                connection.created_at,
                connection.host,
                connection.port,
                connection.username,
                c.updated_at
            ),
        })
        .collect()
}

pub enum LoginError {
    InvalidPlan,
    InvalidStep(usize),
    CredentialRequired,
}

pub fn compile_steps(
    actions: &LoginActions,
    credentials: &[Credential],
) -> Result<VecDeque<Step>, LoginError> {
    if actions.steps.is_empty()
        || actions.steps.len() > MAX_STEPS
        || !(1..=300).contains(&actions.timeout_secs)
    {
        return Err(LoginError::InvalidPlan);
    }
    let mut steps = VecDeque::new();
    for (i, step) in actions.steps.iter().enumerate() {
        let invalid = || LoginError::InvalidStep(i + 1);
        let reply = match &step.credential_id {
            Some(id) if !step.template && step.text.is_empty() => Reply::Credential(
                credentials
                    .iter()
                    .find(|c| c.id == *id)
                    .cloned()
                    .ok_or_else(invalid)?,
            ),
            Some(_) => return Err(invalid()),
            None if !step.text.is_empty()
                && oxideterm_terminal::detect_terminal_privilege_prompt(&step.expect).is_some() =>
            {
                return Err(LoginError::CredentialRequired);
            }
            None if step.template => Reply::Template(Zeroizing::new(step.text.clone())),
            None => Reply::Text(Zeroizing::new(step.text.clone())),
        };
        steps.push_back(
            Step::with_previous(
                &step.expect,
                step.regex,
                reply,
                step.enter,
                step.previous.as_ref(),
            )
            .ok_or_else(invalid)?
            .guard_credential_prompt(|text| {
                oxideterm_terminal::detect_terminal_privilege_prompt(text).is_some()
            }),
        );
    }
    Ok(steps)
}
