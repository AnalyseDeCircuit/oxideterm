// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use clap::Parser;

use super::*;

#[test]
fn parses_launch_commands_and_redacts_uri_passwords() {
    let cli = Cli::parse_from(["oxideterm", "ssh", "alice@example.com", "-p", "2222"]);
    let Command::Ssh(args) = cli.command else {
        panic!("expected ssh command");
    };
    assert_eq!(args.target, "alice@example.com");
    assert_eq!(args.port, Some(2222));
    assert!(!args.password_stdin);
    assert!(args.name.is_none());
    let named = Cli::parse_from(["oxideterm", "ssh", "alice@example.com", "--name", "测试 A"]);
    assert!(matches!(named.command, Command::Ssh(args) if args.name.as_deref() == Some("测试 A")));

    let open_uri = Cli::parse_from(["oxideterm", "open", "ssh://alice:uri-password@example.com"]);
    assert!(matches!(open_uri.command, Command::Open(_)));
    assert!(!format!("{open_uri:?}").contains("uri-password"));

    let ssh_uri = Cli::parse_from([
        "oxideterm",
        "ssh",
        "ssh://alice:second-password@example.com",
    ]);
    assert!(!format!("{ssh_uri:?}").contains("second-password"));
}

#[test]
fn parses_connections_commands() {
    let Command::Connections(ConnectionsCommand {
        action: ConnectionsAction::Export(raw),
    }) = Cli::parse_from([
        "oxideterm",
        "connections",
        "export",
        "--format",
        "raw-safe",
        "--json",
    ])
    .command
    else {
        panic!("expected connections export");
    };
    assert_eq!(raw.format, ConnectionsExportFormat::RawSafe);
    assert_eq!(raw.output, None);
    assert!(raw.json);

    let Command::Connections(ConnectionsCommand {
        action: ConnectionsAction::Export(ssh_cfg),
    }) = Cli::parse_from([
        "oxideterm",
        "connections",
        "export",
        "--format",
        "ssh-config",
        "-o",
        "./oxideterm_ssh_config",
    ])
    .command
    else {
        panic!("expected connections ssh-config export");
    };
    assert_eq!(ssh_cfg.format, ConnectionsExportFormat::SshConfig);
    assert_eq!(ssh_cfg.output.as_deref(), Some("./oxideterm_ssh_config"));
    assert!(!ssh_cfg.json);

    let Command::Connections(ConnectionsCommand {
        action: ConnectionsAction::Create(create),
    }) = Cli::parse_from([
        "oxideterm",
        "connections",
        "create",
        "--spec",
        "connection.json",
        "--dry-run",
        "--json",
    ])
    .command
    else {
        panic!("expected connections create");
    };
    assert_eq!(create.spec_path.as_deref(), Some("connection.json"));
    assert!(create.write.dry_run && create.write.json);

    let Command::Connections(ConnectionsCommand {
        action: ConnectionsAction::Create(direct),
    }) = Cli::parse_from([
        "oxideterm",
        "connections",
        "create",
        "--name",
        "prod",
        "--host",
        "prod.example.com",
        "--user",
        "deploy",
        "--port",
        "2222",
        "--auth",
        "agent",
        "--totp-credential",
        "Shared MFA",
        "--dry-run",
    ])
    .command
    else {
        panic!("expected connections direct create");
    };
    assert_eq!(direct.direct.name.as_deref(), Some("prod"));
    assert_eq!(direct.direct.host.as_deref(), Some("prod.example.com"));
    assert_eq!(direct.direct.username.as_deref(), Some("deploy"));
    assert_eq!(direct.direct.port, Some(2222));
    assert_eq!(direct.direct.auth, Some(ConnectionAuthArg::Agent));
    assert_eq!(direct.direct.totp_credential.as_deref(), Some("Shared MFA"));

    let Command::Connections(ConnectionsCommand {
        action: ConnectionsAction::Edit(edit),
    }) = Cli::parse_from([
        "oxideterm",
        "connections",
        "edit",
        "prod",
        "--spec",
        "patch.json",
        "--yes",
        "--json",
    ])
    .command
    else {
        panic!("expected connections edit");
    };
    assert_eq!(edit.query, "prod");
    assert_eq!(edit.spec_path.as_deref(), Some("patch.json"));
    assert!(edit.write.yes && edit.write.json);

    let Command::Connections(ConnectionsCommand {
        action:
            ConnectionsAction::Group(ConnectionsGroupCommand {
                action: ConnectionsGroupAction::Rename(rename),
            }),
    }) = Cli::parse_from([
        "oxideterm",
        "connections",
        "group",
        "rename",
        "old",
        "new",
        "--dry-run",
        "--json",
    ])
    .command
    else {
        panic!("expected connections group rename");
    };
    assert_eq!(
        (rename.old_name.as_str(), rename.new_name.as_str()),
        ("old", "new")
    );
    assert!(rename.write.dry_run && rename.write.json);

    let Command::Connections(ConnectionsCommand {
        action: ConnectionsAction::ApplySnapshot(apply),
    }) = Cli::parse_from([
        "oxideterm",
        "connections",
        "apply-snapshot",
        "connections.json",
        "--strategy",
        "merge",
        "--dry-run",
        "--json",
    ])
    .command
    else {
        panic!("expected connections apply-snapshot");
    };
    assert_eq!(apply.path, "connections.json");
    assert_eq!(apply.strategy, ConnectionsApplyStrategy::Merge);
    assert!(apply.write.dry_run && apply.write.json);
}

#[test]
fn parses_cloud_sync_commands() {
    let Command::CloudSync(CloudSyncCommand {
        action: CloudSyncAction::Diff(diff),
    }) = Cli::parse_from([
        "oxideterm",
        "cloud-sync",
        "diff",
        "--dirty-only",
        "--category",
        "app-settings",
        "--format",
        "table",
        "--json",
    ])
    .command
    else {
        panic!("expected cloud-sync diff");
    };
    assert!(diff.dirty_only && diff.json);
    assert_eq!(diff.category, Some(CloudSyncDiffCategory::AppSettings));
    assert_eq!(diff.format, Some(CloudSyncDiffFormat::Table));

    let Command::CloudSync(CloudSyncCommand {
        action:
            CloudSyncAction::State(CloudSyncStateCommand {
                action: CloudSyncStateAction::Get(state_get),
            }),
    }) = Cli::parse_from([
        "oxideterm",
        "cloud-sync",
        "state",
        "get",
        "settings.namespace",
        "--json",
    ])
    .command
    else {
        panic!("expected cloud-sync state get");
    };
    assert_eq!(state_get.key, "settings.namespace");
    assert!(state_get.json);

    let Command::CloudSync(CloudSyncCommand {
        action: CloudSyncAction::History(history),
    }) = Cli::parse_from([
        "oxideterm",
        "cloud-sync",
        "history",
        "--failed-only",
        "--json",
    ])
    .command
    else {
        panic!("expected cloud-sync history");
    };
    assert!(history.failed_only && history.json);

    let Command::CloudSync(CloudSyncCommand {
        action: CloudSyncAction::Apply(apply),
    }) = Cli::parse_from([
        "oxideterm",
        "cloud-sync",
        "apply",
        "--from",
        "remote",
        "--strategy",
        "replace",
        "--yes",
        "--json",
    ])
    .command
    else {
        panic!("expected cloud-sync apply");
    };
    assert_eq!(apply.from, CloudSyncApplySource::Remote);
    assert_eq!(apply.strategy, Some(CloudSyncConflictStrategy::Replace));
    assert!(apply.write.yes && apply.write.json);

    let Command::CloudSync(CloudSyncCommand {
        action:
            CloudSyncAction::Secrets(CloudSyncSecretsCommand {
                action: CloudSyncSecretsAction::Set(set_secret),
            }),
    }) = Cli::parse_from([
        "oxideterm",
        "cloud-sync",
        "secrets",
        "set",
        "sync-password",
        "--env",
        "OXIDE_SYNC_PASSWORD",
        "--json",
    ])
    .command
    else {
        panic!("expected cloud-sync secrets set");
    };
    assert_eq!(set_secret.key, "sync-password");
    assert_eq!(set_secret.env.as_deref(), Some("OXIDE_SYNC_PASSWORD"));
    assert!(set_secret.json);

    assert!(matches!(
        Cli::parse_from(["oxideterm", "cloud-sync", "secrets", "status", "--json"]).command,
        Command::CloudSync(CloudSyncCommand {
            action: CloudSyncAction::Secrets(CloudSyncSecretsCommand {
                action: CloudSyncSecretsAction::Status(args),
            }),
        }) if args.json
    ));

    // Configure flags cover top-level and backend-scoped credential-free settings.
    for (cli, backend, bucket, region, client, strategy) in [
        (
            Cli::parse_from([
                "oxideterm",
                "cloud-sync",
                "configure",
                "--backend",
                "s3",
                "--s3-bucket",
                "oxide-sync",
                "--s3-region",
                "us-east-1",
                "--default-conflict-strategy",
                "merge",
                "--dry-run",
                "--json",
            ]),
            CloudSyncBackendArg::S3,
            Some("oxide-sync"),
            Some("us-east-1"),
            None,
            Some(CloudSyncConflictStrategy::Merge),
        ),
        (
            Cli::parse_from([
                "oxideterm",
                "cloud-sync",
                "configure",
                "--backend",
                "google-drive",
                "--google-oauth-client-id",
                "google-client-id",
                "--dry-run",
                "--json",
            ]),
            CloudSyncBackendArg::GoogleDrive,
            None,
            None,
            Some("google-client-id"),
            None,
        ),
    ] {
        let Command::CloudSync(CloudSyncCommand {
            action: CloudSyncAction::Configure(args),
        }) = cli.command
        else {
            panic!("expected cloud-sync configure");
        };
        assert_eq!(args.backend, Some(backend));
        assert_eq!(args.s3_bucket.as_deref(), bucket);
        assert_eq!(args.s3_region.as_deref(), region);
        assert_eq!(args.google_oauth_client_id.as_deref(), client);
        assert_eq!(args.default_conflict_strategy, strategy);
        assert!(args.write.dry_run && args.write.json);
    }

    assert!(matches!(
        Cli::parse_from([
            "oxideterm", "cloud-sync", "backend", "s3", "configure",
            "--s3-bucket", "oxideterm", "--s3-region", "us-east-1", "--dry-run",
        ]).command,
        Command::CloudSync(CloudSyncCommand {
            action: CloudSyncAction::Backend(CloudSyncBackendCommand {
                action: CloudSyncBackendAction::S3(CloudSyncBackendConfigureCommand {
                    action: CloudSyncBackendConfigureAction::Configure(args),
                }),
            }),
        }) if args.s3_bucket.as_deref() == Some("oxideterm")
            && args.s3_region.as_deref() == Some("us-east-1")
            && args.write.dry_run
    ));
    assert!(matches!(
        Cli::parse_from([
            "oxideterm", "cloud-sync", "backend", "onedrive", "configure",
            "--microsoft-oauth-client-id", "client-id", "--dry-run",
        ]).command,
        Command::CloudSync(CloudSyncCommand {
            action: CloudSyncAction::Backend(CloudSyncBackendCommand {
                action: CloudSyncBackendAction::OneDrive(CloudSyncBackendConfigureCommand {
                    action: CloudSyncBackendConfigureAction::Configure(args),
                }),
            }),
        }) if args.microsoft_oauth_client_id.as_deref() == Some("client-id") && args.write.dry_run
    ));
    assert!(matches!(
        Cli::parse_from([
            "oxideterm", "cloud-sync", "backend", "google-drive", "configure",
            "--google-oauth-client-id", "google-client-id", "--dry-run",
        ]).command,
        Command::CloudSync(CloudSyncCommand {
            action: CloudSyncAction::Backend(CloudSyncBackendCommand {
                action: CloudSyncBackendAction::GoogleDrive(CloudSyncBackendConfigureCommand {
                    action: CloudSyncBackendConfigureAction::Configure(args),
                }),
            }),
        }) if args.google_oauth_client_id.as_deref() == Some("google-client-id") && args.write.dry_run
    ));
}

#[test]
fn parses_oxide_commands_with_dry_run_default() {
    let Command::Oxide(OxideCommand {
        action: OxideAction::PreviewImport(preview),
    }) = Cli::parse_from([
        "oxideterm",
        "oxide",
        "preview-import",
        "bundle.oxide",
        "--strategy",
        "replace",
        "--password-stdin",
        "--json",
    ])
    .command
    else {
        panic!("expected oxide preview-import");
    };
    assert_eq!(preview.path, "bundle.oxide");
    assert_eq!(preview.strategy, OxideImportStrategy::Replace);
    assert!(preview.password.password_stdin && preview.json);

    let Command::Oxide(OxideCommand {
        action: OxideAction::Import(import),
    }) = Cli::parse_from([
        "oxideterm",
        "oxide",
        "import",
        "bundle.oxide",
        "--strategy",
        "merge",
        "--password-env",
        "OXIDE_PASSWORD",
        "--section",
        "appearance",
        "--no-quick-commands",
        "--plugin",
        "com.example.plugin",
        "--json",
    ])
    .command
    else {
        panic!("expected oxide import");
    };
    assert_eq!(import.strategy, OxideImportStrategy::Merge);
    assert_eq!(
        import.password.password_env.as_deref(),
        Some("OXIDE_PASSWORD")
    );
    assert!(!import.write.yes);
    assert_eq!(import.sections, vec!["appearance"]);
    assert!(import.no_quick_commands);
    assert_eq!(import.plugin_ids, vec!["com.example.plugin"]);
    assert!(import.write.json);

    let Command::Oxide(OxideCommand {
        action: OxideAction::Export(export),
    }) = Cli::parse_from([
        "oxideterm",
        "oxide",
        "export",
        "bundle.oxide",
        "--connection",
        "prod",
        "--password-stdin",
        "--overwrite",
        "--json",
    ])
    .command
    else {
        panic!("expected oxide export");
    };
    assert_eq!(export.connection_queries, ["prod"]);
    assert!(export.password.password_stdin && export.overwrite && export.json);
}

#[test]
fn parses_backup_commands_with_dry_run_default() {
    for cli in [
        Cli::parse_from([
            "oxideterm",
            "backup",
            "inspect",
            "backup.json",
            "--full",
            "--json",
        ]),
        Cli::parse_from([
            "oxideterm",
            "backup",
            "inspect",
            "backup.json",
            "--section",
            "cloud-sync",
            "--json",
        ]),
    ] {
        let Command::Backup(BackupCommand {
            action: BackupAction::Inspect(args),
        }) = cli.command
        else {
            panic!("expected backup inspect");
        };
        assert_eq!(args.query, "backup.json");
        assert!(args.json);
        assert_ne!(args.full, args.section.is_some());
        if !args.full {
            assert_eq!(args.section, Some(BackupInspectSection::CloudSync));
        }
    }

    let Command::Backup(BackupCommand {
        action: BackupAction::Verify(verify),
    }) = Cli::parse_from(["oxideterm", "backup", "verify", "backup.json", "--json"]).command
    else {
        panic!("expected backup verify");
    };
    assert_eq!(verify.query, "backup.json");
    assert!(verify.json);

    let Command::Backup(BackupCommand {
        action: BackupAction::Create(create),
    }) = Cli::parse_from([
        "oxideterm",
        "backup",
        "create",
        "--output",
        "/tmp/backup.json",
        "--json",
    ])
    .command
    else {
        panic!("expected backup create");
    };
    assert_eq!(create.output.as_deref(), Some("/tmp/backup.json"));
    assert!(create.json);

    let Command::Backup(BackupCommand {
        action: BackupAction::Restore(restore),
    }) = Cli::parse_from([
        "oxideterm",
        "backup",
        "restore",
        "backup.json",
        "--section",
        "settings",
        "--json",
    ])
    .command
    else {
        panic!("expected backup restore");
    };
    assert_eq!(restore.query, "backup.json");
    assert_eq!(restore.section, Some(BackupInspectSection::Settings));
    assert!(!restore.write.yes && restore.write.json);
}

#[test]
fn parses_settings_commands() {
    let Command::Settings(SettingsCommand {
        action: SettingsAction::Export(export),
    }) = Cli::parse_from([
        "oxideterm",
        "settings",
        "export",
        "--section",
        "general",
        "--include-local-terminal-env-vars",
        "--json",
    ])
    .command
    else {
        panic!("expected settings export");
    };
    assert_eq!(export.sections, ["general"]);
    assert!(export.include_local_terminal_env_vars && export.json);

    let Command::Settings(SettingsCommand {
        action: SettingsAction::Unset(unset),
    }) = Cli::parse_from([
        "oxideterm",
        "settings",
        "unset",
        "ai.customSystemPrompt",
        "--yes",
        "--no-backup",
        "--json",
    ])
    .command
    else {
        panic!("expected settings unset");
    };
    assert_eq!(unset.key, "ai.customSystemPrompt");
    assert!(unset.write.yes && unset.write.no_backup && unset.write.json);

    let Command::Settings(SettingsCommand {
        action: SettingsAction::Import(import),
    }) = Cli::parse_from([
        "oxideterm",
        "settings",
        "import",
        "snapshot.json",
        "--section",
        "general",
        "--dry-run",
        "--json",
    ])
    .command
    else {
        panic!("expected settings import");
    };
    assert_eq!(import.path, "snapshot.json");
    assert_eq!(import.sections, ["general"]);
    assert!(import.write.dry_run && import.write.json);
}

#[test]
fn parses_global_validation_portable_and_auxiliary_commands() {
    assert!(matches!(
        Cli::parse_from(["oxideterm", "cloud-sync", "status", "--json"]).command,
        Command::CloudSync(command) if matches!(&command.action, CloudSyncAction::Status(args) if args.json)
    ));
    assert!(matches!(
        Cli::parse_from(["oxideterm", "settings", "sections", "--json"]).command,
        Command::Settings(command) if matches!(&command.action, SettingsAction::Sections(args) if args.json)
    ));
    assert!(matches!(
        Cli::parse_from(["oxideterm", "diagnose", "--json"]).command,
        Command::Diagnose(args) if args.json
    ));
    assert!(matches!(
        Cli::parse_from(["oxideterm", "backup", "preview", "--json"]).command,
        Command::Backup(command) if matches!(&command.action, BackupAction::Preview(args) if args.json)
    ));

    assert!(matches!(
        Cli::parse_from(["oxideterm", "connections", "validate", "--strict", "--json"]).command,
        Command::Connections(command)
            if matches!(&command.action, ConnectionsAction::Validate(args) if args.strict && args.json)
    ));
    assert!(matches!(
        Cli::parse_from(["oxideterm", "doctor", "--strict", "--json"]).command,
        Command::Doctor(args) if args.strict && args.json
    ));
    assert!(matches!(
        Cli::parse_from(["oxideterm", "settings", "validate", "--strict", "--json"]).command,
        Command::Settings(command)
            if matches!(&command.action, SettingsAction::Validate(args) if args.strict && args.json)
    ));

    assert!(matches!(
        Cli::parse_from([
            "oxideterm",
            "forwards",
            "create",
            "--type",
            "local",
            "--bind-port",
            "8080",
            "--target-host",
            "localhost",
            "--target-port",
            "80",
        ])
        .command,
        Command::Forwards(ForwardsCommand {
            action: ForwardsAction::Create(_)
        })
    ));
    assert!(matches!(
        Cli::parse_from([
            "oxideterm",
            "quick-commands",
            "create",
            "--name",
            "Uptime",
            "--command",
            "uptime",
        ])
        .command,
        Command::QuickCommands(QuickCommandsCommand {
            action: QuickCommandsAction::Create(_)
        })
    ));
    assert!(matches!(
        Cli::parse_from([
            "oxideterm",
            "plugins",
            "settings",
            "set",
            "oxide-plugin-demo-setting-token",
            "--value-json",
            "\"configured\"",
        ])
        .command,
        Command::Plugins(PluginsCommand {
            action: PluginsAction::Settings(_)
        })
    ));
    assert!(matches!(
        Cli::parse_from([
            "oxideterm",
            "secrets",
            "set",
            "--scope",
            "ai",
            "--id",
            "provider-1",
            "--env",
            "OXIDE_AI_KEY",
        ])
        .command,
        Command::Secrets(SecretsCommand {
            action: SecretsAction::Set(_)
        })
    ));

    assert!(matches!(
        Cli::parse_from(["oxideterm", "portable", "status", "--json"]).command,
        Command::Portable(PortableCommand {
            action: PortableAction::Status(PortableStatusArgs { json: true })
        })
    ));
    assert!(matches!(
        Cli::parse_from(["oxideterm", "portable", "setup", "--password-stdin"]).command,
        Command::Portable(PortableCommand {
            action: PortableAction::Setup(PortablePasswordArgs {
                password_stdin: true,
                ..
            })
        })
    ));
    assert!(matches!(
        Cli::parse_from([
            "oxideterm",
            "portable",
            "change-password",
            "--current-password-env",
            "OLD",
            "--new-password-env",
            "NEW",
        ])
        .command,
        Command::Portable(PortableCommand {
            action: PortableAction::ChangePassword(PortableChangePasswordArgs {
                current_password_env: Some(_),
                new_password_env: Some(_),
                ..
            })
        })
    ));
}
