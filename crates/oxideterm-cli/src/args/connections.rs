// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use clap::{Args, Subcommand, ValueEnum};

use super::{JsonArgs, WriteArgs};

#[derive(Debug, Args)]
#[command(
    long_about = "Inspect and manage saved SSH connections and groups. Export and diagnostics output omit credential values; write commands default to dry-run unless confirmed with --yes."
)]
#[command(
    after_help = "Examples:\n  oxideterm connections list\n  oxideterm connections search prod --json\n  oxideterm connections open prod\n  oxideterm connections create --spec ./connection.json --dry-run\n  oxideterm connections rename prod production --yes\n  oxideterm connections export --format raw-safe --json\n  oxideterm connections export --format ssh-config --output ./oxideterm_ssh_config"
)]
pub struct ConnectionsCommand {
    #[command(subcommand)]
    pub action: ConnectionsAction,
}

#[derive(Debug, Subcommand)]
pub enum ConnectionsAction {
    #[command(about = "List saved connections")]
    List(JsonArgs),
    #[command(about = "Show one saved connection by ID or unique name")]
    Show(ConnectionShowArgs),
    #[command(about = "Open a saved SSH connection in the native application")]
    Open(ConnectionOpenArgs),
    #[command(about = "List connection groups")]
    Groups(JsonArgs),
    #[command(about = "Search saved connections")]
    Search(ConnectionSearchArgs),
    #[command(about = "Export connections without credential values")]
    Export(ConnectionsExportArgs),
    #[command(about = "Diff current connections against a saved-connections snapshot")]
    Diff(ConnectionsDiffArgs),
    #[command(about = "Validate saved connections")]
    Validate(ConnectionsValidateArgs),
    #[command(about = "Create a connection from a JSON spec or direct parameters")]
    Create(ConnectionCreateArgs),
    #[command(about = "Create many connections from an SSH config template and a host list")]
    BatchCreate(ConnectionBatchCreateArgs),
    #[command(about = "Edit a connection from a JSON spec or direct parameters")]
    Edit(ConnectionEditArgs),
    #[command(about = "Delete a saved connection")]
    Delete(ConnectionDeleteArgs),
    #[command(about = "Rename a saved connection")]
    Rename(ConnectionRenameArgs),
    #[command(about = "Import a saved-connections snapshot")]
    Import(ConnectionsApplySnapshotArgs),
    #[command(name = "apply-snapshot")]
    #[command(about = "Apply a saved-connections sync snapshot")]
    ApplySnapshot(ConnectionsApplySnapshotArgs),
    #[command(about = "Add, remove, or rename connection groups")]
    Group(ConnectionsGroupCommand),
}

#[derive(Debug, Args)]
pub struct ConnectionShowArgs {
    #[arg(help = "Saved connection ID or unique name")]
    pub query: String,
    #[arg(long, help = "Print machine-readable JSON output")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ConnectionOpenArgs {
    #[arg(help = "Saved connection id or name")]
    pub query: String,
    #[arg(long, help = "Print machine-readable JSON output")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ConnectionSearchArgs {
    #[arg(help = "Text to match against connection fields")]
    pub query: String,
    #[arg(long, help = "Print machine-readable JSON output")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ConnectionCreateArgs {
    #[arg(
        long = "spec",
        value_name = "PATH",
        help = "Path to a connection JSON spec"
    )]
    pub spec_path: Option<String>,
    #[command(flatten)]
    pub direct: ConnectionDirectArgs,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, Args)]
pub struct ConnectionEditArgs {
    #[arg(help = "Saved connection ID or unique name")]
    pub query: String,
    #[arg(
        long = "spec",
        value_name = "PATH",
        help = "Path to a connection JSON spec"
    )]
    pub spec_path: Option<String>,
    #[command(flatten)]
    pub direct: ConnectionDirectArgs,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, Args)]
pub struct ConnectionDirectArgs {
    #[arg(long, help = "Connection display name")]
    pub name: Option<String>,
    #[arg(long, help = "SSH host name or address")]
    pub host: Option<String>,
    #[arg(long = "user", alias = "username", help = "SSH username")]
    pub username: Option<String>,
    #[arg(long, help = "SSH port")]
    pub port: Option<u16>,
    #[arg(long, help = "Connection group")]
    pub group: Option<String>,
    #[arg(
        long,
        help = "Free-form connection notes; do not store passwords or keys"
    )]
    pub notes: Option<String>,
    #[arg(long, help = "Connection color")]
    pub color: Option<String>,
    #[arg(long = "tag", help = "Connection tag; repeat to set multiple tags")]
    pub tags: Vec<String>,
    #[arg(
        long,
        value_enum,
        help = "Choose authentication (default: agent on create, unchanged on edit). With Kerberos, changes the fallback unless --clear-kerberos is set"
    )]
    pub auth: Option<ConnectionAuthArg>,
    #[arg(
        long,
        help = "Stop preferring Kerberos and use the selected or existing fallback directly"
    )]
    pub clear_kerberos: bool,
    #[arg(
        long,
        value_name = "ID_OR_NAME",
        help = "Shared SSH login credential ID or name for --auth login-credential"
    )]
    pub login_credential: Option<String>,
    #[arg(
        long,
        value_name = "ID_OR_NAME",
        conflicts_with = "clear_totp_credential",
        help = "Use an existing TOTP credential by id or name"
    )]
    pub totp_credential: Option<String>,
    #[arg(long, help = "Remove the connection's TOTP credential binding")]
    pub clear_totp_credential: bool,
    #[arg(
        long,
        conflicts_with = "password_env",
        help = "Read password from stdin"
    )]
    pub password_stdin: bool,
    #[arg(
        long = "password-env",
        value_name = "VAR",
        help = "Read password from environment variable"
    )]
    pub password_env: Option<String>,
    #[arg(
        long,
        help = "Persist the provided password through the connection store"
    )]
    pub save_password: Option<bool>,
    #[arg(long, help = "Private key path for key or certificate auth")]
    pub key_path: Option<String>,
    #[arg(long, help = "Certificate path for certificate auth")]
    pub cert_path: Option<String>,
    #[arg(
        long,
        conflicts_with = "passphrase_env",
        help = "Read key passphrase from stdin"
    )]
    pub passphrase_stdin: bool,
    #[arg(
        long = "passphrase-env",
        value_name = "VAR",
        help = "Read key passphrase from environment variable"
    )]
    pub passphrase_env: Option<String>,
    #[arg(long, help = "Enable or disable SSH agent forwarding")]
    pub agent_forwarding: Option<bool>,
    #[arg(long, help = "Enable older SSH algorithms for this connection only")]
    pub legacy_ssh_compatibility: Option<bool>,
    #[arg(long, help = "Command to run after connecting")]
    pub post_connect_command: Option<String>,
    #[arg(long, help = "Remote directory to open for this connection")]
    pub default_project_directory: Option<String>,
    #[arg(long, help = "Local command to run before connecting")]
    pub pre_connect_command: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
#[value(rename_all = "kebab-case")]
pub enum ConnectionAuthArg {
    Agent,
    Password,
    Key,
    Certificate,
    EmptyPassword,
    LoginCredential,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
#[value(rename_all = "kebab-case")]
pub enum ConnectionBatchDuplicateArg {
    /// Leave the existing connection untouched.
    Skip,
    /// Append a numeric suffix until the display name is free.
    Rename,
}

impl ConnectionBatchDuplicateArg {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "skip" => Some(Self::Skip),
            "rename" => Some(Self::Rename),
            _ => None,
        }
    }
}

#[derive(Debug, Args)]
#[command(
    long_about = "Create saved connections from an OpenSSH-style template plus one data line per host.\n\
Data lines look like [user@]host[:port][?name=…&group=…&profile=…&tags=a,b]; the template owns shared user, port, identity and ProxyCommand settings."
)]
pub struct ConnectionBatchCreateArgs {
    #[arg(long = "spec", value_name = "PATH", help = "Path to a batch JSON spec")]
    pub spec_path: Option<String>,
    #[arg(
        long = "template-file",
        value_name = "PATH",
        conflicts_with = "spec_path",
        help = "Path to the SSH config template text"
    )]
    pub template_path: Option<String>,
    #[arg(
        long = "data-file",
        value_name = "PATH",
        conflicts_with = "spec_path",
        help = "Path to the per-host data list"
    )]
    pub data_path: Option<String>,
    #[arg(
        long,
        value_enum,
        default_value = "skip",
        help = "Behavior when a generated display name already exists"
    )]
    pub duplicate: ConnectionBatchDuplicateArg,
    #[arg(
        long,
        conflicts_with = "password_env",
        help = "Read password from stdin when the template has no IdentityFile/CertificateFile"
    )]
    pub password_stdin: bool,
    #[arg(
        long = "password-env",
        value_name = "VAR",
        help = "Read password from an environment variable when the template has no IdentityFile/CertificateFile"
    )]
    pub password_env: Option<String>,
    #[arg(
        long,
        help = "Private key path used when the template has no IdentityFile/CertificateFile"
    )]
    pub key_path: Option<String>,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, Args)]
pub struct ConnectionDeleteArgs {
    #[arg(help = "Saved connection ID or unique name")]
    pub query: String,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, Args)]
pub struct ConnectionRenameArgs {
    #[arg(help = "Saved connection ID or unique name")]
    pub query: String,
    #[arg(help = "New connection name")]
    pub name: String,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, Args)]
pub struct ConnectionsApplySnapshotArgs {
    #[arg(help = "Path to a saved-connections snapshot JSON file")]
    pub path: String,
    #[arg(long, value_enum, default_value_t = ConnectionsApplyStrategy::Skip, help = "Conflict strategy for existing connections")]
    pub strategy: ConnectionsApplyStrategy,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
#[value(rename_all = "kebab-case")]
pub enum ConnectionsApplyStrategy {
    Skip,
    Replace,
    Merge,
}

#[derive(Debug, Args)]
pub struct ConnectionsGroupCommand {
    #[command(subcommand)]
    pub action: ConnectionsGroupAction,
}

#[derive(Debug, Subcommand)]
pub enum ConnectionsGroupAction {
    #[command(about = "Create a connection group")]
    Add(ConnectionsGroupNameArgs),
    #[command(about = "Remove a connection group")]
    Remove(ConnectionsGroupNameArgs),
    #[command(about = "Rename a connection group")]
    Rename(ConnectionsGroupRenameArgs),
}

#[derive(Debug, Args)]
pub struct ConnectionsGroupNameArgs {
    #[arg(help = "Group name")]
    pub name: String,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, Args)]
pub struct ConnectionsGroupRenameArgs {
    #[arg(help = "Existing group name")]
    pub old_name: String,
    #[arg(help = "New group name")]
    pub new_name: String,
    #[command(flatten)]
    pub write: WriteArgs,
}

#[derive(Debug, Args)]
pub struct ConnectionsExportArgs {
    #[arg(long, value_enum, default_value_t = ConnectionsExportFormat::Sync, help = "Export format")]
    pub format: ConnectionsExportFormat,
    #[arg(
        short = 'o',
        long = "output",
        value_name = "PATH",
        help = "Write exported output to a standalone file instead of stdout"
    )]
    pub output: Option<String>,
    #[arg(long, help = "Print machine-readable JSON output")]
    pub json: bool,
}

#[derive(Debug, Args)]
pub struct ConnectionsDiffArgs {
    #[arg(help = "Path to a saved-connections snapshot JSON file")]
    pub path: String,
    #[arg(long, help = "Print machine-readable JSON output")]
    pub json: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
#[value(rename_all = "kebab-case")]
pub enum ConnectionsExportFormat {
    Sync,
    RawSafe,
    SshConfig,
}

#[derive(Debug, Args)]
pub struct ConnectionsValidateArgs {
    #[arg(long, help = "Treat validation warnings as failures")]
    pub strict: bool,
    #[arg(long, help = "Print machine-readable JSON output")]
    pub json: bool,
}
