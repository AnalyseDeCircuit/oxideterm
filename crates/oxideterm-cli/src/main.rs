// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

mod args;
mod audit;
mod backup;
mod batch;
mod cloud_sync;
mod cloud_sync_preview;
mod cloud_sync_secrets;
mod cloud_sync_state;
mod cloud_sync_write;
mod completion;
mod connections;
mod connections_validate;
mod diagnose;
mod doctor;
mod error;
mod errors;
mod forwards;
mod json_query;
mod mcp;
mod output;
mod oxide;
mod paths;
mod plugins;
mod portable;
mod quick_commands;
mod report;
mod secrets;
mod settings;
mod ssh;
mod terminal;
mod uri;
mod write_guard;

use clap::{CommandFactory, FromArgMatches};
use oxideterm_secret_store::vault::{self, VaultBootstrapStatus};
use zeroize::{Zeroize, Zeroizing};

use crate::{
    args::{Cli, Command},
    error::CliResult,
    output::OutputFormat,
};

fn main() {
    let mut cli = Cli::from_arg_matches_mut(
        &mut Cli::command()
            .version(env!("CARGO_PKG_VERSION"))
            .get_matches(),
    )
    .unwrap_or_else(|error| error.exit());
    let vault_password = std::env::var("OXIDETERM_VAULT_PASSWORD").map(Zeroizing::new);
    if !matches!(vault_password, Err(std::env::VarError::NotPresent)) {
        // SAFETY: startup is still single-threaded. Remove the inherited secret
        // before keychain services, audit workers or child processes can start.
        unsafe { std::env::remove_var("OXIDETERM_VAULT_PASSWORD") };
    }
    let vault_password = match vault_password {
        Ok(password) => Ok(Some(password)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(value)) => {
            value.into_encoded_bytes().zeroize();
            Err(error::runtime_error(
                "vault password must be valid UTF-8",
                false,
            ))
        }
    };
    oxideterm_environment::init_app_version(env!("CARGO_PKG_VERSION"));
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

    cli.normalize_output_format();
    let result = run(cli, vault_password);
    match result {
        Ok(0) => {}
        Ok(exit_code) => std::process::exit(exit_code),
        Err(error) => {
            let format = if error.json {
                OutputFormat::Json
            } else {
                OutputFormat::Text
            };
            output::write_error(format, &error);
            std::process::exit(error.exit_code());
        }
    }
}

fn initialize_credential_vault(password: CliResult<Option<Zeroizing<String>>>) -> CliResult<()> {
    if oxideterm_portable_runtime::is_portable_mode()
        .map_err(|error| error::runtime_error(error, false))?
    {
        return Ok(());
    }

    let status =
        vault::initialize_for_settings(&paths::default_settings_path()).map_err(|error| {
            error::runtime_error(
                format!("failed to initialize OxideTerm credential vault: {error}"),
                false,
            )
        })?;
    if status == VaultBootstrapStatus::Locked
        && let Some(password) = password?
        && !password.is_empty()
    {
        vault::unlock_with_password(password.as_str()).map_err(|error| {
            error::runtime_error(
                format!("failed to unlock OxideTerm credential vault: {error}"),
                false,
            )
        })?;
    }
    Ok(())
}

fn run(cli: Cli, vault_password: CliResult<Option<Zeroizing<String>>>) -> CliResult<i32> {
    // Keep dispatch thin: command modules own domain-specific loading and output mapping.
    paths::set_cli_path_context(cli.config_dir, cli.profile);
    if !matches!(
        cli.command,
        Command::Paths(_) | Command::Completion(_) | Command::Errors(_)
    ) {
        initialize_credential_vault(vault_password)?;
    } else {
        drop(vault_password);
    }
    let audit_name = audit::command_name(&cli.command);
    let audit_service = audit_name.and_then(|_| {
        match oxideterm_audit::AuditService::start(
            paths::default_settings_path().with_file_name("audit.sqlite3"),
        ) {
            Ok(service) => Some(service),
            Err(_) => {
                eprintln!("Audit capture is unavailable.");
                None
            }
        }
    });
    let mut context = audit_service.as_ref().map(|service| {
        oxideterm_audit::AuditContext::new(service.client(), oxideterm_audit::AuditSource::Cli)
    });
    let operation = context.as_ref().zip(audit_name).map(|(context, name)| {
        context.operation(
            oxideterm_audit::AuditCategory::System,
            "cli_execute",
            Some(name),
        )
    });
    if let Some(context) = &mut context {
        context.parent_id = operation
            .as_ref()
            .and_then(|operation| operation.id().map(str::to_string));
    }
    let registration = context.map(oxideterm_audit::AuditContext::install);
    let dispatched = matches!(
        cli.command,
        Command::Ssh(_) | Command::Open(_) | Command::Terminal(_)
    );
    let result = (|| match cli.command {
        Command::Settings(command) => settings::run(command),
        Command::Connections(command) => connections::run(command),
        Command::Ssh(args) => ssh::run(args),
        Command::Terminal(args) => terminal::run(args),
        Command::Open(args) => uri::run(args),
        Command::Forwards(command) => forwards::run(command),
        Command::QuickCommands(command) => quick_commands::run(command),
        Command::Plugins(command) => plugins::run(command),
        Command::Portable(command) => portable::run(command),
        Command::Secrets(command) => secrets::run(command),
        Command::Oxide(command) => oxide::run(command),
        Command::CloudSync(command) => {
            cloud_sync::run(command)?;
            Ok(0)
        }
        Command::Mcp(command) => mcp::run(command),
        Command::Paths(args) => {
            diagnose::show_paths(args)?;
            Ok(0)
        }
        Command::Diagnose(args) => {
            diagnose::diagnose(args)?;
            Ok(0)
        }
        Command::Doctor(args) => doctor::run(args),
        Command::Backup(command) => {
            backup::run(command)?;
            Ok(0)
        }
        Command::Batch(command) => batch::run(command),
        Command::Report(args) => report::run(args),
        Command::Completion(args) => completion::run(args).map(|_| 0),
        Command::Errors(args) => errors::run(args),
    })();
    if let Some(operation) = operation {
        use oxideterm_audit::{AuditEvidence, AuditOutcome};
        let outcome = match &result {
            Ok(0) if dispatched => AuditOutcome::Sent,
            Ok(0) => AuditOutcome::Succeeded,
            _ => AuditOutcome::Failed,
        };
        operation.finish(
            outcome,
            if dispatched {
                AuditEvidence::Dispatch
            } else {
                AuditEvidence::ExitCode
            },
            result.as_ref().ok().copied(),
            None,
        );
    }
    drop(registration);
    let audit_client = audit_service.as_ref().map(|service| service.client());
    drop(audit_service);
    if audit_client.is_some_and(|client| {
        let health = client.health();
        health.error.is_some() || health.unrecorded > 0
    }) {
        eprintln!("Audit capture failed; some records may be missing.");
    }
    result
}
