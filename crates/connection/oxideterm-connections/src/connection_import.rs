use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::Read,
    path::Path,
};

use chrono::Utc;
use encoding_rs::Encoding;
use quick_xml::{
    Reader,
    events::{BytesStart, Event},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use uuid::Uuid;
use zeroize::Zeroizing;

use oxideterm_remote_desktop::RemoteDesktopProtocol;

use crate::{
    CONFIG_VERSION, ConnectionOptions, ConnectionStore, SaveRemoteDesktopProfileRequest, SavedAuth,
    SavedConnection, SavedProxyHop, SavedUpstreamProxyPolicy, SshAlgorithmPreferences,
};

const DEFAULT_IMPORTED_GROUP: &str = "Imported";

pub(crate) mod ai_import;
mod csv;
mod cyberduck;
mod export;
mod filezilla;
mod mobaxterm;
mod mremoteng;
mod putty;
mod rdm;
mod royalts;
mod superputty;
mod tabby;
mod transmit;
mod winscp;
mod xml;
mod xterminal;
mod zoc;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionImportSource {
    #[serde(rename = "securecrt")]
    SecureCrt,
    Xshell,
    Termius,
    #[serde(rename = "mobaxterm")]
    MobaXterm,
    #[serde(rename = "windterm")]
    WindTerm,
    Electerm,
    FinalShell,
    #[serde(rename = "xterminal")]
    XTerminal,
    Tabby,
    #[serde(rename = "winscp")]
    WinScp,
    #[serde(rename = "remote_desktop_manager")]
    RemoteDesktopManager,
    Putty,
    #[serde(rename = "royal_ts")]
    RoyalTs,
    #[serde(rename = "mremoteng")]
    MRemoteNg,
    #[serde(rename = "superputty")]
    SuperPutty,
    #[serde(rename = "filezilla")]
    FileZilla,
    Cyberduck,
    Transmit,
    Zoc,
    Csv,
    #[serde(rename = "ai_smart_import")]
    AiSmartImport,
}

impl ConnectionImportSource {
    pub fn tag(self) -> &'static str {
        match self {
            Self::SecureCrt => "securecrt",
            Self::Xshell => "xshell",
            Self::Termius => "termius",
            Self::MobaXterm => "mobaxterm",
            Self::WindTerm => "windterm",
            Self::Electerm => "electerm",
            Self::FinalShell => "finalshell",
            Self::XTerminal => "xterminal",
            Self::Tabby => "tabby",
            Self::WinScp => "winscp",
            Self::RemoteDesktopManager => "rdm",
            Self::Putty => "putty",
            Self::RoyalTs => "royal_ts",
            Self::MRemoteNg => "mremoteng",
            Self::SuperPutty => "superputty",
            Self::FileZilla => "filezilla",
            Self::Cyberduck => "cyberduck",
            Self::Transmit => "transmit",
            Self::Zoc => "zoc",
            Self::Csv => "csv",
            Self::AiSmartImport => "ai_smart_import",
        }
    }

    pub fn default_group(self) -> &'static str {
        match self {
            Self::SecureCrt => "Imported/SecureCRT",
            Self::Xshell => "Imported/Xshell",
            Self::Termius => "Imported/Termius",
            Self::MobaXterm => "Imported/MobaXterm",
            Self::WindTerm => "Imported/WindTerm",
            Self::Electerm => "Imported/Electerm",
            Self::FinalShell => "Imported/FinalShell",
            Self::XTerminal => "Imported/XTerminal",
            Self::Tabby => "Imported/Tabby",
            Self::WinScp => "Imported/WinSCP",
            Self::RemoteDesktopManager => "Imported/Remote Desktop Manager",
            Self::Putty => "Imported/PuTTY",
            Self::RoyalTs => "Imported/Royal TS",
            Self::MRemoteNg => "Imported/mRemoteNG",
            Self::SuperPutty => "Imported/SuperPuTTY",
            Self::FileZilla => "Imported/FileZilla",
            Self::Cyberduck => "Imported/Cyberduck",
            Self::Transmit => "Imported/Transmit",
            Self::Zoc => "Imported/ZOC",
            Self::Csv => "Imported/CSV",
            Self::AiSmartImport => "Imported/AI",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionImportDuplicateStrategy {
    Skip,
    Rename,
}

impl ConnectionImportDuplicateStrategy {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Skip => "skip",
            Self::Rename => "rename",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ImportedConnectionProtocol {
    #[default]
    Ssh,
    Rdp,
    Vnc,
    Sftp,
    Ftp,
    Ftps,
}

impl ImportedConnectionProtocol {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Ssh => "ssh",
            Self::Rdp => "rdp",
            Self::Vnc => "vnc",
            Self::Sftp => "sftp",
            Self::Ftp => "ftp",
            Self::Ftps => "ftps",
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            Self::Ssh | Self::Sftp => 22,
            Self::Ftp | Self::Ftps => 21,
            Self::Rdp => 3389,
            Self::Vnc => 5900,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ImportedConnectionAuthType {
    Password,
    Key,
    Certificate,
    Agent,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportedProxyHopDraft {
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth_type: ImportedConnectionAuthType,
    pub key_path: Option<String>,
    pub cert_path: Option<String>,
    #[serde(default)]
    pub agent_forwarding: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ImportedConnectionDraft {
    pub id: String,
    pub source: ConnectionImportSource,
    pub source_path: String,
    pub name: String,
    pub group: Option<String>,
    #[serde(default)]
    pub protocol: ImportedConnectionProtocol,
    pub host: String,
    pub port: u16,
    pub username: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_remote_path: Option<String>,
    pub auth_type: ImportedConnectionAuthType,
    pub key_path: Option<String>,
    pub cert_path: Option<String>,
    #[serde(default)]
    pub proxy_chain: Vec<ImportedProxyHopDraft>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub unsupported_fields: Vec<String>,
    #[serde(default)]
    pub duplicate: bool,
    #[serde(default)]
    pub importable: bool,
    #[serde(default)]
    pub has_saved_password: bool,
    #[serde(default)]
    pub has_password: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionImportPreview {
    pub source: ConnectionImportSource,
    pub total: usize,
    pub importable: usize,
    pub duplicates: usize,
    pub warnings: usize,
    pub errors: Vec<ConnectionImportErrorInfo>,
    pub drafts: Vec<ImportedConnectionDraft>,
    #[serde(default)]
    pub master_password_required: bool,
    #[serde(default)]
    pub saved_passwords_matched: usize,
    #[serde(default)]
    pub notices: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionImportErrorInfo {
    pub source_path: String,
    pub message: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionImportApplyRequest {
    pub source: ConnectionImportSource,
    pub paths: Vec<String>,
    pub selected_draft_ids: Vec<String>,
    pub duplicate_strategy: ConnectionImportDuplicateStrategy,
    pub target_group: Option<String>,
    #[serde(skip)]
    pub master_password: Option<crate::SecretString>,
}

impl std::fmt::Debug for ConnectionImportApplyRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ConnectionImportApplyRequest")
            .field("source", &self.source)
            .field("paths", &self.paths)
            .field("selected_draft_ids", &self.selected_draft_ids)
            .field("duplicate_strategy", &self.duplicate_strategy)
            .field("target_group", &self.target_group)
            .field(
                "master_password",
                &self.master_password.as_ref().map(|_| "[redacted secret]"),
            )
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionImportApplyResult {
    pub imported: usize,
    pub skipped: usize,
    pub renamed: usize,
    pub errors: Vec<ConnectionImportErrorInfo>,
}

#[derive(Debug, Error)]
pub enum ConnectionImportError {
    #[error("No import paths were provided")]
    EmptyPaths,
    #[error("Unsupported or unreadable import path: {0}")]
    InvalidPath(String),
    #[error("Failed to read {path}: {message}")]
    Read { path: String, message: String },
    #[error("Failed to parse {path}: {message}")]
    Parse { path: String, message: String },
    #[error(transparent)]
    Store(#[from] anyhow::Error),
}

pub fn preview_connection_import(
    source: ConnectionImportSource,
    paths: &[String],
    existing_names: &HashSet<String>,
) -> Result<ConnectionImportPreview, ConnectionImportError> {
    preview_connection_import_with_password(source, paths, existing_names, None)
}

pub fn preview_connection_import_with_password(
    source: ConnectionImportSource,
    paths: &[String],
    existing_names: &HashSet<String>,
    master_password: Option<&crate::SecretString>,
) -> Result<ConnectionImportPreview, ConnectionImportError> {
    collect_connection_import(source, paths, existing_names, None, master_password)
        .map(|(preview, _)| preview)
}

fn collect_connection_import(
    source: ConnectionImportSource,
    paths: &[String],
    existing_names: &HashSet<String>,
    selected_ids: Option<&HashSet<String>>,
    master_password: Option<&crate::SecretString>,
) -> Result<
    (
        ConnectionImportPreview,
        HashMap<String, xterminal::Credential>,
    ),
    ConnectionImportError,
> {
    if paths.is_empty() {
        return Err(ConnectionImportError::EmptyPaths);
    }

    let mut drafts = Vec::new();
    let mut errors = Vec::new();
    let mut credentials = HashMap::new();
    let mut master_password_required = false;
    let mut saved_passwords_matched = 0usize;
    let mut notices = Vec::new();
    if source == ConnectionImportSource::XTerminal {
        xterminal::collect(
            paths,
            selected_ids,
            &mut drafts,
            &mut errors,
            &mut credentials,
        );
    } else if source == ConnectionImportSource::MobaXterm {
        let moba = mobaxterm::collect(
            paths,
            selected_ids,
            master_password,
            &mut drafts,
            &mut errors,
            &mut credentials,
        );
        master_password_required = moba.master_password_required;
        saved_passwords_matched = moba.saved_passwords_matched;
        notices = moba.notices;
    } else if source == ConnectionImportSource::RemoteDesktopManager {
        rdm::collect(
            paths,
            selected_ids,
            &mut drafts,
            &mut errors,
            &mut credentials,
        );
        saved_passwords_matched = drafts.iter().filter(|d| d.has_saved_password).count();
    } else {
        for path in paths {
            match parse_import_path(source, Path::new(path)) {
                Ok(mut parsed) => {
                    // A bookmark can share its endpoint and name with a different folder or path.
                    let mut occurrences = HashMap::new();
                    for draft in &mut parsed {
                        let count = occurrences.entry(draft.id.clone()).or_insert(0usize);
                        if *count > 0 {
                            draft.id.push_str(&format!(":{count}"));
                        }
                        *count += 1;
                    }
                    drafts.append(&mut parsed);
                }
                Err(error) => errors.push(ConnectionImportErrorInfo {
                    source_path: path.clone(),
                    message: error.to_string(),
                }),
            }
        }
    }

    for draft in &mut drafts {
        draft.has_password |= draft.has_saved_password;
        draft.duplicate = existing_names.contains(&draft.name);
        draft.importable &= !draft.host.trim().is_empty() && draft.port > 0;
    }

    Ok((
        ConnectionImportPreview {
            source,
            total: drafts.len(),
            importable: drafts.iter().filter(|draft| draft.importable).count(),
            duplicates: drafts.iter().filter(|draft| draft.duplicate).count(),
            warnings: drafts.iter().map(|draft| draft.warnings.len()).sum(),
            errors,
            drafts,
            master_password_required,
            saved_passwords_matched,
            notices,
        },
        credentials,
    ))
}

#[derive(Default)]
pub struct StagedImportPasswords(HashMap<String, Zeroizing<String>>);

impl std::fmt::Debug for StagedImportPasswords {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StagedImportPasswords")
            .field("count", &self.len())
            .finish()
    }
}

impl StagedImportPasswords {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn insert(&mut self, id: String, password: Zeroizing<String>) {
        self.0.insert(id, password);
    }
    pub fn get(&self, id: &str) -> Option<&Zeroizing<String>> {
        self.0.get(id)
    }
    pub fn clear(&mut self) {
        self.0.clear();
    }
    pub fn contains_key(&self, id: &str) -> bool {
        self.0.contains_key(id)
    }
}

fn collect_existing_names(store: &ConnectionStore) -> HashSet<String> {
    store
        .connections()
        .iter()
        .map(|connection| connection.name.clone())
        .chain(
            store
                .remote_desktop_profiles()
                .iter()
                .map(|profile| profile.name.clone()),
        )
        .chain(
            store
                .standalone_sftp_profiles()
                .iter()
                .map(|p| p.name.clone()),
        )
        .chain(store.ftp_profiles().iter().map(|p| p.name.clone()))
        .collect::<HashSet<_>>()
}

pub fn refresh_preview_duplicates(preview: &mut ConnectionImportPreview, store: &ConnectionStore) {
    let names = collect_existing_names(store);
    for draft in &mut preview.drafts {
        draft.duplicate = names.contains(&draft.name);
    }
    preview.duplicates = preview.drafts.iter().filter(|d| d.duplicate).count();
}

pub fn apply_connection_import(
    store: &mut ConnectionStore,
    request: ConnectionImportApplyRequest,
) -> Result<ConnectionImportApplyResult, ConnectionImportError> {
    let existing_names = collect_existing_names(store);
    let selected_ids = request
        .selected_draft_ids
        .iter()
        .cloned()
        .collect::<HashSet<_>>();
    let (preview, credentials) = collect_connection_import(
        request.source,
        &request.paths,
        &existing_names,
        Some(&selected_ids),
        request.master_password.as_ref(),
    )?;
    persist_import(
        store,
        &preview.drafts,
        selected_ids,
        request.duplicate_strategy,
        request.target_group.as_deref(),
        credentials,
        preview.errors,
    )
}

pub fn apply_imported_drafts(
    store: &mut ConnectionStore,
    drafts: &[ImportedConnectionDraft],
    selected_draft_ids: &[String],
    duplicate_strategy: ConnectionImportDuplicateStrategy,
    target_group: Option<&str>,
    staged_passwords: Option<&StagedImportPasswords>,
) -> Result<ConnectionImportApplyResult, ConnectionImportError> {
    let selected = selected_draft_ids.iter().cloned().collect::<HashSet<_>>();
    let credentials = selected
        .iter()
        .filter_map(|id| {
            let password = staged_passwords?.get(id)?;
            Some((
                id.clone(),
                xterminal::Credential::Password(crate::SecretString::from(password.clone())),
            ))
        })
        .collect();
    persist_import(
        store,
        drafts,
        selected,
        duplicate_strategy,
        target_group,
        credentials,
        Vec::new(),
    )
}

fn persist_import(
    store: &mut ConnectionStore,
    drafts: &[ImportedConnectionDraft],
    selected_ids: HashSet<String>,
    duplicate_strategy: ConnectionImportDuplicateStrategy,
    target_group: Option<&str>,
    mut credentials: HashMap<String, xterminal::Credential>,
    mut errors: Vec<ConnectionImportErrorInfo>,
) -> Result<ConnectionImportApplyResult, ConnectionImportError> {
    let mut existing_names = collect_existing_names(store);
    let mut skipped = 0usize;
    let mut renamed = 0usize;
    let mut connections = Vec::new();
    let mut managed_keys = Vec::new();
    let mut remote_desktop_requests = Vec::new();
    let mut transfer_requests = Vec::new();

    for draft in drafts {
        if !selected_ids.contains(&draft.id) {
            continue;
        }
        if !draft.importable {
            errors.push(ConnectionImportErrorInfo {
                source_path: draft.source_path.clone(),
                message: "Connection draft is not importable".to_string(),
            });
            continue;
        }

        let mut name = draft.name.clone();
        if existing_names.contains(&name) {
            match duplicate_strategy {
                ConnectionImportDuplicateStrategy::Skip => {
                    skipped += 1;
                    continue;
                }
                ConnectionImportDuplicateStrategy::Rename => {
                    name = unique_import_name(&name, &existing_names);
                    renamed += 1;
                }
            }
        }

        let group = normalized_import_group(target_group, draft.group.as_ref(), draft.source);
        match draft.protocol {
            ImportedConnectionProtocol::Ssh => {
                let mut connection = imported_draft_to_saved_connection(draft, name, group);
                if let Some(credential) = credentials.remove(&draft.id) {
                    connection.auth =
                        credential.into_saved_auth(&connection.name, &mut managed_keys)?;
                }
                existing_names.insert(connection.name.clone());
                connections.push(connection);
            }
            ImportedConnectionProtocol::Rdp | ImportedConnectionProtocol::Vnc => {
                let protocol = match draft.protocol {
                    ImportedConnectionProtocol::Rdp => RemoteDesktopProtocol::Rdp,
                    ImportedConnectionProtocol::Vnc => RemoteDesktopProtocol::Vnc,
                    _ => unreachable!(),
                };
                let password = credentials
                    .remove(&draft.id)
                    .and_then(xterminal::Credential::into_password);
                existing_names.insert(name.clone());
                remote_desktop_requests.push(SaveRemoteDesktopProfileRequest {
                    name,
                    group,
                    protocol,
                    host: draft.host.clone(),
                    port: draft.port,
                    username: (!draft.username.trim().is_empty()).then(|| draft.username.clone()),
                    domain: draft.domain.clone(),
                    notes: draft.note.clone(),
                    credential: password,
                    ..SaveRemoteDesktopProfileRequest::default()
                });
            }
            ImportedConnectionProtocol::Sftp
            | ImportedConnectionProtocol::Ftp
            | ImportedConnectionProtocol::Ftps => {
                existing_names.insert(name.clone());
                transfer_requests.push((draft, name, group));
            }
        }
    }

    let mut imported = connections.len();
    if imported > 0 {
        store.upsert_imported_connections_and_managed_keys_transaction(
            connections,
            managed_keys,
            Vec::new(),
            |_| Ok(()),
        )?;
    }
    for rd_request in remote_desktop_requests {
        let source_name = rd_request.name.clone();
        match store.upsert_remote_desktop_profile(rd_request) {
            Ok(_) => imported += 1,
            Err(error) => errors.push(ConnectionImportErrorInfo {
                source_path: source_name,
                message: error.to_string(),
            }),
        }
    }

    for (draft, name, group) in transfer_requests {
        let source_path = draft.source_path.clone();
        let password = credentials
            .remove(&draft.id)
            .and_then(xterminal::Credential::into_password);
        match save_transfer(store, draft.clone(), name, group, password) {
            Ok(()) => imported += 1,
            Err(error) => errors.push(ConnectionImportErrorInfo {
                source_path,
                message: error.to_string(),
            }),
        }
    }
    Ok(ConnectionImportApplyResult {
        imported,
        skipped,
        renamed,
        errors,
    })
}

fn save_transfer(
    store: &mut ConnectionStore,
    draft: ImportedConnectionDraft,
    name: String,
    group: Option<String>,
    password: Option<crate::SecretString>,
) -> anyhow::Result<()> {
    use crate::{
        FtpProfile, FtpSecurity, SaveFtpProfileRequest, SaveStandaloneSftpProfileRequest,
        StandaloneSftpTransferMode,
    };
    if draft.protocol == ImportedConnectionProtocol::Sftp {
        store.upsert_standalone_sftp_profile(SaveStandaloneSftpProfileRequest {
            id: None,
            name,
            group,
            notes: draft.note,
            icon: None,
            color: None,
            icon_background_color: None,
            host: draft.host,
            port: draft.port,
            username: draft.username,
            auth: match password {
                Some(password) => SavedAuth::Password {
                    empty_password: false,
                    keychain_id: None,
                    plaintext_password: Some(password),
                },
                None => imported_auth_to_saved(
                    draft.auth_type,
                    draft.key_path.as_ref(),
                    draft.cert_path.as_ref(),
                ),
            },
            connect_timeout_seconds: crate::DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS,
            proxy_chain: draft
                .proxy_chain
                .iter()
                .map(imported_proxy_hop_to_saved)
                .collect(),
            upstream_proxy: SavedUpstreamProxyPolicy::UseGlobal,
            proxy_command: None,
            identity_agent: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: SshAlgorithmPreferences::default(),
            initial_remote_path: draft.initial_remote_path,
            transfer_mode: StandaloneSftpTransferMode::LocalRemote,
            secondary_endpoint: None,
            pre_connect_command: None,
        })?;
    } else {
        let security = match draft.protocol {
            ImportedConnectionProtocol::Ftp => FtpSecurity::Plain,
            // OxideTerm's FTP transport supports plain FTP and explicit FTPS.
            ImportedConnectionProtocol::Ftps => FtpSecurity::ExplicitTls,
            _ => unreachable!(),
        };
        let mut profile = FtpProfile::new(name, draft.host, draft.username, security);
        profile.port = draft.port;
        profile.group = group;
        profile.notes = draft.note;
        profile.initial_path = draft.initial_remote_path.unwrap_or_default();
        store.upsert_ftp_profile(SaveFtpProfileRequest {
            profile,
            password,
            clear_password: false,
        })?;
    }
    Ok(())
}

fn parse_import_path(
    source: ConnectionImportSource,
    path: &Path,
) -> Result<Vec<ImportedConnectionDraft>, ConnectionImportError> {
    match source {
        ConnectionImportSource::SecureCrt => parse_securecrt_path(path),
        ConnectionImportSource::Xshell => parse_xshell_path(path),
        ConnectionImportSource::Termius => parse_termius_path(path),
        ConnectionImportSource::MobaXterm => {
            unreachable!("MobaXterm is collected through mobaxterm::collect")
        }
        ConnectionImportSource::WindTerm => parse_windterm_path(path),
        ConnectionImportSource::Electerm => parse_electerm_path(path),
        ConnectionImportSource::FinalShell => parse_finalshell_path(path),
        ConnectionImportSource::XTerminal => {
            unreachable!("XTerminal imports a set of selected files")
        }
        ConnectionImportSource::Tabby => tabby::parse_path(path),
        ConnectionImportSource::WinScp => winscp::parse_path(path),
        ConnectionImportSource::RemoteDesktopManager => {
            unreachable!("RemoteDesktopManager is collected through rdm::collect")
        }
        ConnectionImportSource::Putty => putty::parse_path(path),
        ConnectionImportSource::RoyalTs => royalts::parse_path(path),
        ConnectionImportSource::MRemoteNg => mremoteng::parse_path(path),
        ConnectionImportSource::SuperPutty => superputty::parse_path(path),
        ConnectionImportSource::FileZilla => filezilla::parse_path(path),
        ConnectionImportSource::Cyberduck => cyberduck::parse_path(path),
        ConnectionImportSource::Transmit => transmit::parse_path(path),
        ConnectionImportSource::Zoc => zoc::parse_path(path),
        ConnectionImportSource::Csv => csv::parse_path(path),
        ConnectionImportSource::AiSmartImport => {
            Err(export::invalid(path, "Use smart import inspection"))
        }
    }
}

fn parse_securecrt_path(
    path: &Path,
) -> Result<Vec<ImportedConnectionDraft>, ConnectionImportError> {
    if path.is_dir() {
        return parse_directory(path, |file, root| parse_securecrt_file(file, Some(root)));
    }
    if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("xml"))
    {
        return parse_securecrt_xml_file(path);
    }
    parse_securecrt_file(path, None).map(|draft| vec![draft])
}

fn parse_xshell_path(path: &Path) -> Result<Vec<ImportedConnectionDraft>, ConnectionImportError> {
    if path.is_dir() {
        let root = if path.join("Sessions").is_dir() {
            path.join("Sessions")
        } else {
            path.to_path_buf()
        };
        return parse_directory(&root, |file, base| {
            if !is_xshell_session_file(file) {
                return Err(ConnectionImportError::Parse {
                    path: file.display().to_string(),
                    message: "Skipped non-session file".to_string(),
                });
            }
            parse_xshell_file(file, Some(base))
        });
    }
    if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("xts"))
    {
        return parse_xshell_archive(path);
    }
    parse_xshell_file(path, None).map(|draft| vec![draft])
}

fn is_xshell_session_file(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("xsh") || ext.eq_ignore_ascii_case("xrdp"))
}

fn parse_termius_path(path: &Path) -> Result<Vec<ImportedConnectionDraft>, ConnectionImportError> {
    if path.is_dir() {
        return Err(ConnectionImportError::InvalidPath(
            path.display().to_string(),
        ));
    }
    parse_termius_file(path)
}

fn parse_windterm_path(path: &Path) -> Result<Vec<ImportedConnectionDraft>, ConnectionImportError> {
    if path.is_dir() {
        return Err(ConnectionImportError::InvalidPath(
            path.display().to_string(),
        ));
    }
    parse_windterm_file(path)
}

fn parse_electerm_path(path: &Path) -> Result<Vec<ImportedConnectionDraft>, ConnectionImportError> {
    if path.is_dir() {
        return Err(ConnectionImportError::InvalidPath(
            path.display().to_string(),
        ));
    }
    parse_electerm_file(path)
}

fn parse_finalshell_path(
    path: &Path,
) -> Result<Vec<ImportedConnectionDraft>, ConnectionImportError> {
    if !path.is_dir() {
        return Err(ConnectionImportError::InvalidPath(
            path.display().to_string(),
        ));
    }
    let conn_root = if path.join("conn").is_dir() {
        path.join("conn")
    } else {
        path.to_path_buf()
    };
    parse_finalshell_directory(&conn_root)
}

fn parse_directory<F>(
    root: &Path,
    mut parse_file: F,
) -> Result<Vec<ImportedConnectionDraft>, ConnectionImportError>
where
    F: FnMut(&Path, &Path) -> Result<ImportedConnectionDraft, ConnectionImportError>,
{
    let mut drafts = Vec::new();
    visit_files(root, &mut |path| match parse_file(path, root) {
        Ok(draft) => {
            drafts.push(draft);
            Ok(())
        }
        Err(ConnectionImportError::Parse { .. }) => Ok(()),
        Err(error) => Err(error),
    })?;
    Ok(drafts)
}

fn visit_files<F>(root: &Path, visit: &mut F) -> Result<(), ConnectionImportError>
where
    F: FnMut(&Path) -> Result<(), ConnectionImportError>,
{
    for entry in fs::read_dir(root).map_err(|error| ConnectionImportError::Read {
        path: root.display().to_string(),
        message: error.to_string(),
    })? {
        let entry = entry.map_err(|error| ConnectionImportError::Read {
            path: root.display().to_string(),
            message: error.to_string(),
        })?;
        let path = entry.path();
        if path.is_dir() {
            visit_files(&path, visit)?;
        } else if path.is_file() {
            visit(&path)?;
        }
    }
    Ok(())
}

fn read_text_file(path: &Path) -> Result<String, ConnectionImportError> {
    let bytes = fs::read(path).map_err(|error| ConnectionImportError::Read {
        path: path.display().to_string(),
        message: error.to_string(),
    })?;
    Ok(decode_import_text(&bytes))
}

fn read_sensitive_text_file(path: &Path) -> Result<Zeroizing<String>, ConnectionImportError> {
    let bytes = Zeroizing::new(fs::read(path).map_err(|error| ConnectionImportError::Read {
        path: path.display().to_string(),
        message: error.to_string(),
    })?);
    // The decoded source may contain third-party credentials and is wiped after parsing.
    Ok(Zeroizing::new(decode_import_text(bytes.as_slice())))
}

fn decode_import_text(bytes: &[u8]) -> String {
    if let Some((encoding, bom_len)) = Encoding::for_bom(bytes) {
        let (decoded, _, _) = encoding.decode(&bytes[bom_len..]);
        return decoded.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(value) => value.to_string(),
        Err(_) => {
            // Several Windows terminal tools export Chinese paths or sessions as GBK.
            let (decoded, _, _) = encoding_rs::GBK.decode(bytes);
            decoded.into_owned()
        }
    }
}

#[derive(Default)]
struct IgnoredSensitiveField;

impl<'de> Deserialize<'de> for IgnoredSensitiveField {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        // Consume secret-bearing values without allocating a second owned copy.
        serde::de::IgnoredAny::deserialize(deserializer)?;
        Ok(Self)
    }
}

#[derive(Default)]
struct CollectionPresence(bool);

impl<'de> Deserialize<'de> for CollectionPresence {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct PresenceVisitor;

        impl<'de> serde::de::Visitor<'de> for PresenceVisitor {
            type Value = CollectionPresence;

            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("an array or object")
            }

            fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::SeqAccess<'de>,
            {
                let mut present = false;
                while sequence.next_element::<serde::de::IgnoredAny>()?.is_some() {
                    present = true;
                }
                Ok(CollectionPresence(present))
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: serde::de::MapAccess<'de>,
            {
                let mut present = false;
                while map
                    .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                    .is_some()
                {
                    present = true;
                }
                Ok(CollectionPresence(present))
            }

            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(CollectionPresence(false))
            }

            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(CollectionPresence(false))
            }
        }

        deserializer.deserialize_any(PresenceVisitor)
    }
}

fn deserialize_optional_port<'de, D>(deserializer: D) -> Result<Option<u16>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct PortVisitor;

    impl<'de> serde::de::Visitor<'de> for PortVisitor {
        type Value = Option<u16>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("a valid TCP port as a number or string")
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_u64<E>(self, value: u64) -> Result<Self::Value, E> {
            Ok(u16::try_from(value).ok().filter(|port| *port > 0))
        }

        fn visit_i64<E>(self, value: i64) -> Result<Self::Value, E> {
            Ok(u16::try_from(value).ok().filter(|port| *port > 0))
        }

        fn visit_str<E>(self, value: &str) -> Result<Self::Value, E> {
            Ok(value.parse::<u16>().ok().filter(|port| *port > 0))
        }

        fn visit_string<E>(self, value: String) -> Result<Self::Value, E>
        where
            E: serde::de::Error,
        {
            self.visit_str(&value)
        }
    }

    deserializer.deserialize_any(PortVisitor)
}

#[derive(Default)]
struct SecureCrtXmlFrame {
    name: String,
    fields: BTreeMap<String, String>,
    warnings: Vec<String>,
    unsupported_fields: Vec<String>,
}

enum SecureCrtXmlCapture {
    Safe(String),
    Secret(String),
    Proxy(String),
    Ignored,
}

fn parse_securecrt_xml_file(
    path: &Path,
) -> Result<Vec<ImportedConnectionDraft>, ConnectionImportError> {
    let content = read_sensitive_text_file(path)?;
    let mut reader = Reader::from_str(content.as_str());
    reader.config_mut().trim_text(true);
    let mut buffer = Vec::new();
    let mut stack = Vec::<SecureCrtXmlFrame>::new();
    let mut capture = None;
    let mut captured_value = String::new();
    let mut drafts = Vec::new();

    loop {
        match reader
            .read_event_into(&mut buffer)
            .map_err(|error| ConnectionImportError::Parse {
                path: path.display().to_string(),
                message: format!("Invalid SecureCRT XML: {error}"),
            })? {
            Event::Start(event) if event.name().as_ref() == b"key" => {
                stack.push(SecureCrtXmlFrame {
                    name: securecrt_xml_name(&reader, &event)?.unwrap_or_default(),
                    ..SecureCrtXmlFrame::default()
                });
            }
            Event::Start(event) if is_securecrt_xml_value(event.name().as_ref()) => {
                capture = securecrt_xml_name(&reader, &event)?.map(classify_securecrt_xml_field);
                captured_value.clear();
            }
            Event::Empty(event) if is_securecrt_xml_value(event.name().as_ref()) => {
                if let (Some(frame), Some(field)) =
                    (stack.last_mut(), securecrt_xml_name(&reader, &event)?)
                {
                    finish_securecrt_xml_field(frame, classify_securecrt_xml_field(field), "");
                }
            }
            Event::Text(event) => {
                if matches!(capture, Some(SecureCrtXmlCapture::Safe(_))) {
                    let value = reader.decoder().decode(event.as_ref()).map_err(|error| {
                        ConnectionImportError::Parse {
                            path: path.display().to_string(),
                            message: format!("Invalid SecureCRT XML text: {error}"),
                        }
                    })?;
                    let value = quick_xml::escape::unescape(&value).map_err(|error| {
                        ConnectionImportError::Parse {
                            path: path.display().to_string(),
                            message: format!("Invalid SecureCRT XML entity: {error}"),
                        }
                    })?;
                    captured_value.push_str(&value);
                }
            }
            Event::CData(event) => {
                if matches!(capture, Some(SecureCrtXmlCapture::Safe(_))) {
                    let value = reader.decoder().decode(event.as_ref()).map_err(|error| {
                        ConnectionImportError::Parse {
                            path: path.display().to_string(),
                            message: format!("Invalid SecureCRT XML CDATA: {error}"),
                        }
                    })?;
                    captured_value.push_str(&value);
                }
            }
            Event::End(event) if is_securecrt_xml_value(event.name().as_ref()) => {
                if let (Some(frame), Some(field)) = (stack.last_mut(), capture.take()) {
                    finish_securecrt_xml_field(frame, field, captured_value.trim());
                }
                captured_value.clear();
            }
            Event::End(event) if event.name().as_ref() == b"key" => {
                if let Some(frame) = stack.pop()
                    && let Some(draft) = securecrt_xml_frame_to_draft(path, frame, &stack)
                {
                    drafts.push(draft);
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buffer.clear();
    }

    if drafts.is_empty() {
        return Err(ConnectionImportError::Parse {
            path: path.display().to_string(),
            message: "No SSH sessions found in SecureCRT XML export".to_string(),
        });
    }
    Ok(drafts)
}

fn is_securecrt_xml_value(name: &[u8]) -> bool {
    matches!(name, b"string" | b"dword")
}

fn securecrt_xml_name(
    reader: &Reader<&[u8]>,
    event: &BytesStart<'_>,
) -> Result<Option<String>, ConnectionImportError> {
    for attribute in event.attributes() {
        let attribute = attribute.map_err(|error| ConnectionImportError::Parse {
            path: "SecureCRT XML".to_string(),
            message: format!("Invalid XML attribute: {error}"),
        })?;
        if attribute.key.as_ref() == b"name" {
            let value = attribute
                .decode_and_unescape_value(reader.decoder())
                .map_err(|error| ConnectionImportError::Parse {
                    path: "SecureCRT XML".to_string(),
                    message: format!("Invalid XML attribute value: {error}"),
                })?;
            return Ok(Some(value.into_owned()));
        }
    }
    Ok(None)
}

fn classify_securecrt_xml_field(name: String) -> SecureCrtXmlCapture {
    let normalized = normalize_key(&name);
    if looks_like_secret_key(&normalized) {
        SecureCrtXmlCapture::Secret(name)
    } else if looks_like_proxy_key(&normalized) {
        SecureCrtXmlCapture::Proxy(name)
    } else if is_imported_connection_field(&normalized) {
        SecureCrtXmlCapture::Safe(name)
    } else {
        // Unrelated XML settings are skipped so embedded scripts never become owned strings.
        SecureCrtXmlCapture::Ignored
    }
}

fn finish_securecrt_xml_field(
    frame: &mut SecureCrtXmlFrame,
    field: SecureCrtXmlCapture,
    value: &str,
) {
    match field {
        SecureCrtXmlCapture::Safe(name) => {
            frame.fields.insert(normalize_key(&name), value.to_string());
        }
        SecureCrtXmlCapture::Secret(name) => {
            frame.warnings.push("Password was not imported".to_string());
            frame.unsupported_fields.push(name);
        }
        SecureCrtXmlCapture::Proxy(name) => {
            frame
                .warnings
                .push("Proxy/jump setting was not imported".to_string());
            frame.unsupported_fields.push(name);
        }
        SecureCrtXmlCapture::Ignored => {}
    }
}

fn securecrt_xml_frame_to_draft(
    path: &Path,
    frame: SecureCrtXmlFrame,
    ancestors: &[SecureCrtXmlFrame],
) -> Option<ImportedConnectionDraft> {
    let sessions_index = ancestors
        .iter()
        .position(|ancestor| ancestor.name == "Sessions")?;
    let protocol = pick_field(&frame.fields, &["protocolname", "protocol"])?;
    if !protocol.eq_ignore_ascii_case("ssh2") && !protocol.eq_ignore_ascii_case("ssh") {
        return None;
    }
    let host = pick_field(&frame.fields, &["hostname", "host"])?;
    if host.trim().is_empty() {
        return None;
    }
    let username = pick_field(&frame.fields, &["username", "user"])
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(whoami::username);
    let port = pick_field(&frame.fields, &["ssh2port", "port"])
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|port| *port > 0)
        .unwrap_or(22);
    let name = if frame.name.trim().is_empty() {
        host.clone()
    } else {
        frame.name.trim().to_string()
    };
    let group_segments = ancestors[sessions_index + 1..]
        .iter()
        .map(|ancestor| ancestor.name.as_str())
        .filter(|segment| !segment.trim().is_empty())
        .collect::<Vec<_>>();
    let group = group_from_segments(group_segments.iter().copied())
        .or_else(|| Some(DEFAULT_IMPORTED_GROUP.to_string()));
    let key_path = pick_field(
        &frame.fields,
        &[
            "identityfilename",
            "identityfilenamev2",
            "keyfile",
            "keypath",
        ],
    );
    let cert_path = pick_field(&frame.fields, &["certificatefile", "certificatepath"]);
    let auth_type = if cert_path.is_some() {
        ImportedConnectionAuthType::Certificate
    } else if key_path.is_some() {
        ImportedConnectionAuthType::Key
    } else {
        ImportedConnectionAuthType::Password
    };
    let virtual_name = group_segments
        .iter()
        .copied()
        .chain(std::iter::once(name.as_str()))
        .collect::<Vec<_>>()
        .join("/");
    let mut draft = ImportedConnectionDraft {
        id: String::new(),
        source: ConnectionImportSource::SecureCrt,
        source_path: format!("{}:{virtual_name}", path.display()),
        name,
        group,
        protocol: ImportedConnectionProtocol::Ssh,
        host,
        port,
        username,
        domain: None,
        initial_remote_path: None,
        auth_type,
        key_path,
        cert_path,
        proxy_chain: Vec::new(),
        tags: vec![ConnectionImportSource::SecureCrt.tag().to_string()],
        warnings: dedupe(frame.warnings),
        unsupported_fields: dedupe(frame.unsupported_fields),
        duplicate: false,
        importable: true,
        has_password: false,
        note: None,
        has_saved_password: false,
    };
    draft.id = draft_id(&draft);
    Some(draft)
}

fn parse_securecrt_file(
    path: &Path,
    root: Option<&Path>,
) -> Result<ImportedConnectionDraft, ConnectionImportError> {
    let content = read_sensitive_text_file(path)?;
    let mut fields = BTreeMap::new();
    let mut warnings = Vec::new();
    let mut unsupported_fields = Vec::new();

    for line in content.lines() {
        let Some((key, raw_value)) = parse_securecrt_setting(line) else {
            continue;
        };
        let normalized = normalize_key(&key);
        if looks_like_secret_key(&normalized) {
            warnings.push("Password was not imported".to_string());
            unsupported_fields.push(key);
            continue;
        }
        if looks_like_proxy_key(&normalized) {
            warnings.push("Proxy/jump setting was not imported".to_string());
            unsupported_fields.push(key);
            continue;
        }
        if is_imported_connection_field(&normalized) {
            fields.insert(normalized, unquote(raw_value));
        }
    }

    draft_from_fields(
        ConnectionImportSource::SecureCrt,
        path,
        root,
        fields,
        warnings,
        unsupported_fields,
    )
}

fn parse_xshell_file(
    path: &Path,
    root: Option<&Path>,
) -> Result<ImportedConnectionDraft, ConnectionImportError> {
    let content = read_text_file(path)?;
    parse_xshell_content(&content, path, root)
}

fn parse_xshell_content(
    content: &str,
    path: &Path,
    root: Option<&Path>,
) -> Result<ImportedConnectionDraft, ConnectionImportError> {
    let mut fields = BTreeMap::new();
    let mut warnings = Vec::new();
    let mut unsupported_fields = Vec::new();

    for line in content.lines() {
        let Some((key, value)) = parse_plain_setting(line) else {
            continue;
        };
        let normalized = normalize_key(&key);
        if looks_like_secret_key(&normalized) {
            warnings.push("Password was not imported".to_string());
            unsupported_fields.push(key);
            continue;
        }
        if looks_like_proxy_key(&normalized) {
            warnings.push("Proxy/jump setting was not imported".to_string());
            unsupported_fields.push(key);
            continue;
        }
        fields.insert(normalized, value);
    }

    let is_xrdp = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("xrdp"));
    let protocol = match pick_field(&fields, &["protocol"]) {
        Some(protocol) if protocol.eq_ignore_ascii_case("ssh") => ImportedConnectionProtocol::Ssh,
        Some(protocol) if protocol.eq_ignore_ascii_case("rdp") => ImportedConnectionProtocol::Rdp,
        Some(protocol) => {
            return Err(ConnectionImportError::Parse {
                path: path.display().to_string(),
                message: format!("Unsupported Xshell protocol: {protocol}"),
            });
        }
        None if is_xrdp => ImportedConnectionProtocol::Rdp,
        None => ImportedConnectionProtocol::Ssh,
    };

    if protocol == ImportedConnectionProtocol::Rdp {
        let host = pick_field(&fields, &["hostname", "host", "address"]).ok_or_else(|| {
            ConnectionImportError::Parse {
                path: path.display().to_string(),
                message: "Missing host".to_string(),
            }
        })?;
        let raw_port = pick_field(&fields, &["port"]);
        let port = raw_port
            .as_deref()
            .and_then(|value| value.parse::<u16>().ok())
            .filter(|port| *port > 0)
            .unwrap_or_else(|| {
                if raw_port.is_some() {
                    warnings.push("Invalid port; defaulted to 3389".to_string());
                }
                3389
            });
        let raw_username = pick_field(&fields, &["username", "user", "loginname", "account"]);
        let raw_domain = pick_field(&fields, &["domain"]);
        let (username, domain) = match (raw_username, raw_domain) {
            (Some(user), Some(domain)) => (user, Some(domain)),
            (Some(user), None) => {
                if let Some((dom, name)) = user.split_once('\\')
                    && !dom.is_empty()
                    && !name.is_empty()
                {
                    (name.to_string(), Some(dom.to_string()))
                } else {
                    (user, None)
                }
            }
            (None, domain) => (String::new(), domain),
        };
        let name = pick_field(&fields, &["name", "sessionname", "label"])
            .unwrap_or_else(|| file_stem(path));
        let mut draft = ImportedConnectionDraft {
            id: String::new(),
            source: ConnectionImportSource::Xshell,
            source_path: path.display().to_string(),
            name,
            group: group_from_path(path, root).or_else(|| Some(DEFAULT_IMPORTED_GROUP.to_string())),
            protocol: ImportedConnectionProtocol::Rdp,
            host,
            port,
            username,
            domain,
            initial_remote_path: None,
            auth_type: ImportedConnectionAuthType::Password,
            key_path: None,
            cert_path: None,
            proxy_chain: Vec::new(),
            tags: vec![ConnectionImportSource::Xshell.tag().to_string()],
            warnings: dedupe(warnings),
            unsupported_fields: dedupe(unsupported_fields),
            duplicate: false,
            importable: true,
            has_password: false,
            note: None,
            has_saved_password: false,
        };
        draft.id = draft_id(&draft);
        return Ok(draft);
    }

    draft_from_fields(
        ConnectionImportSource::Xshell,
        path,
        root,
        fields,
        warnings,
        unsupported_fields,
    )
}

fn parse_xshell_archive(
    path: &Path,
) -> Result<Vec<ImportedConnectionDraft>, ConnectionImportError> {
    let file = fs::File::open(path).map_err(|error| ConnectionImportError::Read {
        path: path.display().to_string(),
        message: error.to_string(),
    })?;
    let mut archive = zip::ZipArchive::new(file).map_err(|error| ConnectionImportError::Parse {
        path: path.display().to_string(),
        message: format!("Invalid Xshell archive: {error}"),
    })?;

    let mut drafts = Vec::new();
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| ConnectionImportError::Parse {
                path: path.display().to_string(),
                message: format!("Failed to read Xshell archive entry: {error}"),
            })?;
        if entry.is_dir() {
            continue;
        }

        let entry_path = decode_import_text(entry.name_raw()).replace('\\', "/");
        let entry_lower = entry_path.to_ascii_lowercase();
        if !entry_lower.ends_with(".xsh") && !entry_lower.ends_with(".xrdp") {
            continue;
        }

        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(|error| ConnectionImportError::Read {
                path: format!("{}:{entry_path}", path.display()),
                message: error.to_string(),
            })?;
        let content = decode_import_text(&bytes);
        let virtual_path = Path::new(&entry_path);
        match parse_xshell_content(&content, virtual_path, Some(Path::new("Xshell/Sessions"))) {
            Ok(mut draft) => {
                draft.source_path = format!("{}:{entry_path}", path.display());
                draft.group = xshell_archive_group(&entry_path)
                    .or_else(|| Some(DEFAULT_IMPORTED_GROUP.to_string()));
                draft.id = draft_id(&draft);
                drafts.push(draft);
            }
            Err(ConnectionImportError::Parse { .. }) => {}
            Err(error) => return Err(error),
        }
    }

    if drafts.is_empty() {
        return Err(ConnectionImportError::Parse {
            path: path.display().to_string(),
            message: "No SSH sessions found in Xshell archive".to_string(),
        });
    }
    Ok(drafts)
}

fn parse_termius_file(path: &Path) -> Result<Vec<ImportedConnectionDraft>, ConnectionImportError> {
    let content = read_text_file(path)?;
    let value: serde_json::Value =
        serde_json::from_str(&content).map_err(|error| ConnectionImportError::Parse {
            path: path.display().to_string(),
            message: error.to_string(),
        })?;

    let mut drafts = Vec::new();
    collect_termius_drafts(path, &value, None, &mut drafts);
    if drafts.is_empty() {
        return Err(ConnectionImportError::Parse {
            path: path.display().to_string(),
            message: "No hosts found in Termius export".to_string(),
        });
    }
    Ok(drafts)
}

fn parse_windterm_file(path: &Path) -> Result<Vec<ImportedConnectionDraft>, ConnectionImportError> {
    let content = read_text_file(path)?;
    let values: Vec<serde_json::Value> =
        serde_json::from_str(&content).map_err(|error| ConnectionImportError::Parse {
            path: path.display().to_string(),
            message: error.to_string(),
        })?;
    let mut drafts = Vec::new();

    for value in values {
        let serde_json::Value::Object(map) = value else {
            continue;
        };
        let protocol = pick_json_string(&map, &["session.protocol"]).unwrap_or_default();
        if !protocol.eq_ignore_ascii_case("ssh") {
            continue;
        }
        let target = pick_json_string(&map, &["session.target"]).unwrap_or_default();
        let (host, username) = parse_windterm_target(&target);
        if host.is_empty() {
            continue;
        }
        let name = pick_json_string(&map, &["session.label"]).unwrap_or_else(|| host.clone());
        let port = pick_json_u16(&map, &["session.port"]).unwrap_or(22);
        let group = pick_json_string(&map, &["session.group"])
            .and_then(|value| group_from_segments(value.split('>')));

        let mut unsupported_fields = Vec::new();
        collect_secret_json_keys(&map, &mut unsupported_fields);
        let warnings = if unsupported_fields.is_empty() {
            Vec::new()
        } else {
            vec!["Password was not imported".to_string()]
        };
        let mut draft = ImportedConnectionDraft {
            id: String::new(),
            source: ConnectionImportSource::WindTerm,
            source_path: path.display().to_string(),
            name,
            group: group.or_else(|| Some(DEFAULT_IMPORTED_GROUP.to_string())),
            protocol: ImportedConnectionProtocol::Ssh,
            host,
            port,
            username,
            domain: None,
            initial_remote_path: None,
            auth_type: ImportedConnectionAuthType::Password,
            key_path: None,
            cert_path: None,
            proxy_chain: Vec::new(),
            tags: vec![ConnectionImportSource::WindTerm.tag().to_string()],
            warnings: dedupe(warnings),
            unsupported_fields: dedupe(unsupported_fields),
            duplicate: false,
            importable: true,
            has_password: false,
            note: None,
            has_saved_password: false,
        };
        draft.id = draft_id(&draft);
        drafts.push(draft);
    }

    if drafts.is_empty() {
        return Err(ConnectionImportError::Parse {
            path: path.display().to_string(),
            message: "No SSH sessions found in WindTerm export".to_string(),
        });
    }
    Ok(drafts)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ElectermBookmarksFile {
    #[serde(default)]
    bookmark_groups: Vec<ElectermBookmarkGroup>,
    #[serde(default)]
    bookmarks: Vec<ElectermBookmark>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ElectermBookmarkGroup {
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    bookmark_ids: Vec<String>,
    #[serde(default)]
    bookmark_group_ids: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ElectermBookmark {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    host: String,
    #[serde(default)]
    username: String,
    #[serde(default)]
    auth_type: String,
    #[serde(default, deserialize_with = "deserialize_optional_port")]
    port: Option<u16>,
    #[serde(default, rename = "type")]
    session_type: String,
    #[serde(default)]
    enable_ssh: Option<bool>,
    #[serde(default)]
    use_ssh_agent: bool,
    #[serde(default)]
    password: Option<IgnoredSensitiveField>,
    #[serde(default)]
    passphrase: Option<IgnoredSensitiveField>,
    #[serde(default)]
    private_key: Option<IgnoredSensitiveField>,
    #[serde(default)]
    certificate: Option<IgnoredSensitiveField>,
    #[serde(default)]
    proxy: Option<IgnoredSensitiveField>,
    #[serde(default)]
    ssh_tunnels: CollectionPresence,
    #[serde(default)]
    connection_hoppings: CollectionPresence,
}

fn parse_electerm_file(path: &Path) -> Result<Vec<ImportedConnectionDraft>, ConnectionImportError> {
    let content = read_sensitive_text_file(path)?;
    let trimmed = content.trim_start();
    let file = if trimmed.starts_with('[') {
        ElectermBookmarksFile {
            bookmark_groups: Vec::new(),
            bookmarks: serde_json::from_str(trimmed).map_err(|error| {
                ConnectionImportError::Parse {
                    path: path.display().to_string(),
                    message: format!("Invalid Electerm bookmarks JSON: {error}"),
                }
            })?,
        }
    } else {
        serde_json::from_str(trimmed).map_err(|error| ConnectionImportError::Parse {
            path: path.display().to_string(),
            message: format!("Invalid Electerm bookmarks JSON: {error}"),
        })?
    };
    let groups_by_id = file
        .bookmark_groups
        .into_iter()
        .map(|group| (group.id.clone(), group))
        .collect::<HashMap<_, _>>();
    let bookmark_groups = electerm_bookmark_group_map(&groups_by_id);
    let mut drafts = file
        .bookmarks
        .into_iter()
        .filter_map(|bookmark| {
            electerm_bookmark_to_draft(path, bookmark, &groups_by_id, &bookmark_groups)
        })
        .collect::<Vec<_>>();

    if drafts.is_empty() {
        return Err(ConnectionImportError::Parse {
            path: path.display().to_string(),
            message: "No SSH bookmarks found in Electerm export".to_string(),
        });
    }
    drafts.sort_by(|left, right| left.source_path.cmp(&right.source_path));
    Ok(drafts)
}

fn electerm_bookmark_group_map(
    groups: &HashMap<String, ElectermBookmarkGroup>,
) -> HashMap<String, String> {
    let mut bookmark_groups = HashMap::new();
    for (group_id, group) in groups {
        for bookmark_id in &group.bookmark_ids {
            bookmark_groups
                .entry(bookmark_id.clone())
                .or_insert_with(|| group_id.clone());
        }
    }
    bookmark_groups
}

fn electerm_group_segments(
    group_id: &str,
    groups: &HashMap<String, ElectermBookmarkGroup>,
) -> Option<Vec<String>> {
    let mut child_to_parent = HashMap::<&str, &str>::new();
    for (parent_id, group) in groups {
        for child_id in &group.bookmark_group_ids {
            child_to_parent
                .entry(child_id.as_str())
                .or_insert(parent_id.as_str());
        }
    }

    let mut segments = Vec::new();
    let mut visited = HashSet::new();
    let mut current = group_id;
    while visited.insert(current) {
        let group = groups.get(current)?;
        if !group.title.trim().is_empty() {
            segments.push(group.title.trim().to_string());
        }
        let Some(parent_id) = child_to_parent.get(current) else {
            break;
        };
        current = parent_id;
    }
    segments.reverse();
    (!segments.is_empty()).then_some(segments)
}

fn electerm_bookmark_to_draft(
    path: &Path,
    bookmark: ElectermBookmark,
    groups: &HashMap<String, ElectermBookmarkGroup>,
    bookmark_groups: &HashMap<String, String>,
) -> Option<ImportedConnectionDraft> {
    if !bookmark.session_type.eq_ignore_ascii_case("ssh") || bookmark.enable_ssh == Some(false) {
        return None;
    }
    let host = bookmark.host.trim().to_string();
    if host.is_empty() {
        return None;
    }
    let name = if bookmark.title.trim().is_empty() {
        host.clone()
    } else {
        bookmark.title.trim().to_string()
    };
    let username = if bookmark.username.trim().is_empty() {
        whoami::username()
    } else {
        bookmark.username.trim().to_string()
    };
    let group_segments = bookmark_groups
        .get(&bookmark.id)
        .and_then(|group_id| electerm_group_segments(group_id, groups));
    let group = group_segments
        .as_ref()
        .and_then(|segments| group_from_segments(segments.iter().map(String::as_str)))
        .or_else(|| Some(DEFAULT_IMPORTED_GROUP.to_string()));
    let mut warnings = Vec::new();
    let mut unsupported_fields = Vec::new();

    if bookmark.password.is_some() || bookmark.passphrase.is_some() {
        warnings.push("Password was not imported".to_string());
    }
    if bookmark.password.is_some() {
        unsupported_fields.push("password".to_string());
    }
    if bookmark.passphrase.is_some() {
        unsupported_fields.push("passphrase".to_string());
    }
    if bookmark.private_key.is_some() || bookmark.certificate.is_some() {
        warnings.push("Private key material was not imported".to_string());
    }
    if bookmark.private_key.is_some() {
        unsupported_fields.push("privateKey".to_string());
    }
    if bookmark.certificate.is_some() {
        unsupported_fields.push("certificate".to_string());
    }
    if bookmark.proxy.is_some() || bookmark.connection_hoppings.0 {
        warnings.push("Proxy/jump setting was not imported".to_string());
    }
    if bookmark.proxy.is_some() {
        unsupported_fields.push("proxy".to_string());
    }
    if bookmark.connection_hoppings.0 {
        unsupported_fields.push("connectionHoppings".to_string());
    }
    if bookmark.ssh_tunnels.0 {
        warnings.push("Port forwarding settings were not imported".to_string());
        unsupported_fields.push("sshTunnels".to_string());
    }
    let auth_type = if bookmark.auth_type.eq_ignore_ascii_case("agent")
        || (bookmark.auth_type.trim().is_empty() && bookmark.use_ssh_agent)
    {
        ImportedConnectionAuthType::Agent
    } else {
        // Secret-backed Electerm auth falls back to OxideTerm's normal credential prompt.
        ImportedConnectionAuthType::Password
    };
    let source_suffix = if bookmark.id.is_empty() {
        name.clone()
    } else {
        bookmark.id
    };
    let mut draft = ImportedConnectionDraft {
        id: String::new(),
        source: ConnectionImportSource::Electerm,
        source_path: format!("{}:{source_suffix}", path.display()),
        name,
        group,
        protocol: ImportedConnectionProtocol::Ssh,
        host,
        port: bookmark.port.unwrap_or(22),
        username,
        domain: None,
        initial_remote_path: None,
        auth_type,
        key_path: None,
        cert_path: None,
        proxy_chain: Vec::new(),
        tags: vec![ConnectionImportSource::Electerm.tag().to_string()],
        warnings: dedupe(warnings),
        unsupported_fields: dedupe(unsupported_fields),
        duplicate: false,
        importable: true,
        has_password: false,
        note: None,
        has_saved_password: false,
    };
    draft.id = draft_id(&draft);
    Some(draft)
}

#[derive(Deserialize)]
struct FinalShellFolder {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    parent_id: Option<String>,
    #[serde(default)]
    delete_time: u64,
}

#[derive(Deserialize)]
struct FinalShellConnection {
    #[serde(default)]
    name: String,
    #[serde(default)]
    host: String,
    #[serde(default, deserialize_with = "deserialize_optional_port")]
    port: Option<u16>,
    #[serde(default)]
    user_name: Option<String>,
    #[serde(default)]
    parent_id: Option<String>,
    #[serde(default)]
    conection_type: Option<i64>,
    #[serde(default)]
    delete_time: u64,
    #[serde(default)]
    password: Option<IgnoredSensitiveField>,
    #[serde(default)]
    secret_key_id: Option<String>,
    #[serde(default)]
    proxy_id: Option<String>,
    #[serde(default)]
    port_forwarding_list: CollectionPresence,
}

fn parse_finalshell_directory(
    root: &Path,
) -> Result<Vec<ImportedConnectionDraft>, ConnectionImportError> {
    let mut files = Vec::new();
    visit_files(root, &mut |path| {
        files.push(path.to_path_buf());
        Ok(())
    })?;
    files.sort();

    let mut folders = HashMap::new();
    for path in files.iter().filter(|path| {
        path.file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("folder.json"))
    }) {
        let Ok(folder) = read_sensitive_json::<FinalShellFolder>(path) else {
            continue;
        };
        if folder.delete_time == 0 && !folder.id.trim().is_empty() {
            folders.insert(folder.id.clone(), folder);
        }
    }

    let mut drafts = Vec::new();
    for path in files.iter().filter(|path| {
        path.file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with("_connect_config.json"))
    }) {
        let Ok(connection) = read_sensitive_json::<FinalShellConnection>(path) else {
            continue;
        };
        if let Some(draft) = finalshell_connection_to_draft(path, connection, &folders) {
            drafts.push(draft);
        }
    }

    if drafts.is_empty() {
        return Err(ConnectionImportError::Parse {
            path: root.display().to_string(),
            message: "No SSH connections found in FinalShell conn directory".to_string(),
        });
    }
    Ok(drafts)
}

fn read_sensitive_json<T>(path: &Path) -> Result<T, ConnectionImportError>
where
    T: for<'de> Deserialize<'de>,
{
    let content = read_sensitive_text_file(path)?;
    serde_json::from_str(content.as_str()).map_err(|error| ConnectionImportError::Parse {
        path: path.display().to_string(),
        message: format!("Invalid FinalShell JSON: {error}"),
    })
}

fn finalshell_group_segments(
    parent_id: &str,
    folders: &HashMap<String, FinalShellFolder>,
) -> Option<Vec<String>> {
    if parent_id.trim().is_empty() || matches!(parent_id, "root" | "0") {
        return None;
    }
    let mut segments = Vec::new();
    let mut visited = HashSet::new();
    let mut current = parent_id;
    while visited.insert(current) {
        let folder = folders.get(current)?;
        if !folder.name.trim().is_empty() {
            segments.push(folder.name.trim().to_string());
        }
        let Some(parent_id) = folder.parent_id.as_deref() else {
            break;
        };
        if parent_id.trim().is_empty() || matches!(parent_id, "root" | "0") {
            break;
        }
        current = parent_id;
    }
    segments.reverse();
    (!segments.is_empty()).then_some(segments)
}

fn finalshell_connection_to_draft(
    path: &Path,
    connection: FinalShellConnection,
    folders: &HashMap<String, FinalShellFolder>,
) -> Option<ImportedConnectionDraft> {
    if connection.delete_time != 0 || connection.conection_type != Some(100) {
        return None;
    }
    let host = connection.host.trim().to_string();
    if host.is_empty() {
        return None;
    }
    let name = if connection.name.trim().is_empty() {
        host.clone()
    } else {
        connection.name.trim().to_string()
    };
    let username = connection
        .user_name
        .as_deref()
        .map(str::trim)
        .filter(|username| !username.is_empty())
        .map(str::to_string)
        .unwrap_or_else(whoami::username);
    let group_segments = connection
        .parent_id
        .as_deref()
        .and_then(|parent_id| finalshell_group_segments(parent_id, folders));
    let group = group_segments
        .as_ref()
        .and_then(|segments| group_from_segments(segments.iter().map(String::as_str)))
        .or_else(|| Some(DEFAULT_IMPORTED_GROUP.to_string()));
    let mut warnings = Vec::new();
    let mut unsupported_fields = Vec::new();
    if connection.password.is_some() {
        warnings.push("Password was not imported".to_string());
        unsupported_fields.push("password".to_string());
    }
    if connection
        .secret_key_id
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty())
    {
        warnings.push("Private key reference was not imported".to_string());
        unsupported_fields.push("secret_key_id".to_string());
    }
    if connection
        .proxy_id
        .as_deref()
        .is_some_and(|value| !value.trim().is_empty() && value != "0")
    {
        warnings.push("Proxy/jump setting was not imported".to_string());
        unsupported_fields.push("proxy_id".to_string());
    }
    if connection.port_forwarding_list.0 {
        warnings.push("Port forwarding settings were not imported".to_string());
        unsupported_fields.push("port_forwarding_list".to_string());
    }
    let mut draft = ImportedConnectionDraft {
        id: String::new(),
        source: ConnectionImportSource::FinalShell,
        source_path: path.display().to_string(),
        name,
        group,
        protocol: ImportedConnectionProtocol::Ssh,
        host,
        port: connection.port.unwrap_or(22),
        username,
        domain: None,
        initial_remote_path: None,
        auth_type: ImportedConnectionAuthType::Password,
        key_path: None,
        cert_path: None,
        proxy_chain: Vec::new(),
        tags: vec![ConnectionImportSource::FinalShell.tag().to_string()],
        warnings: dedupe(warnings),
        unsupported_fields: dedupe(unsupported_fields),
        duplicate: false,
        importable: true,
        has_password: false,
        note: None,
        has_saved_password: false,
    };
    draft.id = draft_id(&draft);
    Some(draft)
}

fn draft_from_fields(
    source: ConnectionImportSource,
    path: &Path,
    root: Option<&Path>,
    fields: BTreeMap<String, String>,
    mut warnings: Vec<String>,
    unsupported_fields: Vec<String>,
) -> Result<ImportedConnectionDraft, ConnectionImportError> {
    let host =
        pick_field(&fields, &["hostname", "host", "address", "ssh2hostname"]).ok_or_else(|| {
            ConnectionImportError::Parse {
                path: path.display().to_string(),
                message: "Missing host".to_string(),
            }
        })?;
    let username = pick_field(
        &fields,
        &["username", "user", "loginname", "account", "userid"],
    )
    .unwrap_or_else(whoami::username);
    let raw_port = pick_field(&fields, &["port", "sshport"]);
    let port = raw_port
        .as_deref()
        .and_then(|value| value.parse::<u16>().ok())
        .unwrap_or_else(|| {
            if raw_port.is_some() {
                warnings.push("Invalid port; defaulted to 22".to_string());
            }
            22
        });
    let name =
        pick_field(&fields, &["name", "sessionname", "label"]).unwrap_or_else(|| file_stem(path));
    let key_path = pick_field(
        &fields,
        &[
            "identityfilename",
            "identityfilenamev2",
            "privatekey",
            "privatekeypath",
            "keyfile",
            "keypath",
            "publickeyfile",
        ],
    );
    let cert_path = pick_field(&fields, &["certificatefile", "certificatepath", "certpath"]);
    let auth_type = if cert_path.is_some() {
        ImportedConnectionAuthType::Certificate
    } else if key_path.is_some() {
        ImportedConnectionAuthType::Key
    } else {
        ImportedConnectionAuthType::Password
    };
    let mut draft = ImportedConnectionDraft {
        id: String::new(),
        source,
        source_path: path.display().to_string(),
        name,
        group: group_from_path(path, root).or_else(|| Some(DEFAULT_IMPORTED_GROUP.to_string())),
        protocol: ImportedConnectionProtocol::Ssh,
        host,
        port,
        username,
        domain: None,
        initial_remote_path: None,
        auth_type,
        key_path,
        cert_path,
        proxy_chain: Vec::new(),
        tags: vec![source.tag().to_string()],
        warnings: dedupe(warnings),
        unsupported_fields: dedupe(unsupported_fields),
        duplicate: false,
        importable: true,
        has_password: false,
        note: None,
        has_saved_password: false,
    };
    draft.id = draft_id(&draft);
    Ok(draft)
}

fn collect_termius_drafts(
    path: &Path,
    value: &serde_json::Value,
    group: Option<String>,
    drafts: &mut Vec<ImportedConnectionDraft>,
) {
    match value {
        serde_json::Value::Object(map) => {
            let next_group = map
                .get("group")
                .or_else(|| map.get("folder"))
                .or_else(|| map.get("folderName"))
                .and_then(value_as_string)
                .or(group);

            if let Some(host) = pick_json_string(map, &["hostname", "host", "address"]) {
                let username = pick_json_string(map, &["username", "user", "login"])
                    .unwrap_or_else(whoami::username);
                let port = pick_json_u16(map, &["port"]).unwrap_or(22);
                let name = pick_json_string(map, &["label", "name", "title"])
                    .unwrap_or_else(|| host.clone());
                let key_path =
                    pick_json_string(map, &["identityFile", "keyPath", "privateKeyPath"]);
                let cert_path = pick_json_string(map, &["certificateFile", "certPath"]);
                let mut warnings = Vec::new();
                let mut unsupported_fields = Vec::new();
                collect_secret_json_keys(map, &mut unsupported_fields);
                if !unsupported_fields.is_empty() {
                    warnings.push("Password was not imported".to_string());
                }
                let auth_type = if cert_path.is_some() {
                    ImportedConnectionAuthType::Certificate
                } else if key_path.is_some() {
                    ImportedConnectionAuthType::Key
                } else {
                    ImportedConnectionAuthType::Password
                };
                let mut draft = ImportedConnectionDraft {
                    id: String::new(),
                    source: ConnectionImportSource::Termius,
                    source_path: path.display().to_string(),
                    name,
                    group: next_group.or_else(|| Some(DEFAULT_IMPORTED_GROUP.to_string())),
                    protocol: ImportedConnectionProtocol::Ssh,
                    host,
                    port,
                    username,
                    domain: None,
                    initial_remote_path: None,
                    auth_type,
                    key_path,
                    cert_path,
                    proxy_chain: Vec::new(),
                    tags: vec![ConnectionImportSource::Termius.tag().to_string()],
                    warnings: dedupe(warnings),
                    unsupported_fields: dedupe(unsupported_fields),
                    duplicate: false,
                    importable: true,
                    has_password: false,
                    note: None,
                    has_saved_password: false,
                };
                draft.id = draft_id(&draft);
                drafts.push(draft);
                return;
            }

            for child in map.values() {
                collect_termius_drafts(path, child, next_group.clone(), drafts);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                collect_termius_drafts(path, item, group.clone(), drafts);
            }
        }
        _ => {}
    }
}

fn imported_auth_to_saved(
    auth_type: ImportedConnectionAuthType,
    key_path: Option<&String>,
    cert_path: Option<&String>,
) -> SavedAuth {
    match auth_type {
        ImportedConnectionAuthType::Certificate => match (key_path, cert_path) {
            (Some(key_path), Some(cert_path)) => SavedAuth::Certificate {
                key_path: key_path.clone(),
                cert_path: cert_path.clone(),
                has_passphrase: false,
                passphrase_keychain_id: None,
                plaintext_passphrase: None,
            },
            (Some(key_path), None) => SavedAuth::Key {
                key_path: key_path.clone(),
                has_passphrase: false,
                passphrase_keychain_id: None,
                plaintext_passphrase: None,
            },
            _ => SavedAuth::Password {
                empty_password: false,

                keychain_id: None,
                plaintext_password: None,
            },
        },
        ImportedConnectionAuthType::Key => match key_path {
            Some(key_path) => SavedAuth::Key {
                key_path: key_path.clone(),
                has_passphrase: false,
                passphrase_keychain_id: None,
                plaintext_passphrase: None,
            },
            None => SavedAuth::Password {
                empty_password: false,

                keychain_id: None,
                plaintext_password: None,
            },
        },
        ImportedConnectionAuthType::Agent => SavedAuth::Agent,
        ImportedConnectionAuthType::Password => SavedAuth::Password {
            empty_password: false,

            keychain_id: None,
            plaintext_password: None,
        },
    }
}

fn imported_proxy_hop_to_saved(hop: &ImportedProxyHopDraft) -> SavedProxyHop {
    SavedProxyHop {
        saved_connection_id: None,
        totp_credential_id: None,
        host: hop.host.clone(),
        port: hop.port,
        username: hop.username.clone(),
        auth: imported_auth_to_saved(hop.auth_type, hop.key_path.as_ref(), hop.cert_path.as_ref()),
        agent_forwarding: hop.agent_forwarding,
        identity_agent: None,
        agent_forwarding_socket: None,
        legacy_ssh_compatibility: false,
        ssh_algorithms: SshAlgorithmPreferences::default(),
    }
}

fn imported_draft_to_saved_connection(
    draft: &ImportedConnectionDraft,
    name: String,
    group: Option<String>,
) -> SavedConnection {
    // The shared preview stays secret-free. Any opted-in credentials are staged separately.
    SavedConnection {
        id: Uuid::new_v4().to_string(),
        version: CONFIG_VERSION,
        name,
        group,
        notes: draft.note.clone(),
        host: draft.host.clone(),
        port: draft.port,
        username: draft.username.clone(),
        auth: imported_auth_to_saved(
            draft.auth_type,
            draft.key_path.as_ref(),
            draft.cert_path.as_ref(),
        ),
        proxy_chain: draft
            .proxy_chain
            .iter()
            .map(imported_proxy_hop_to_saved)
            .collect(),
        upstream_proxy: SavedUpstreamProxyPolicy::UseGlobal,
        proxy_command: None,
        options: ConnectionOptions::default(),
        created_at: Utc::now(),
        last_used_at: None,
        updated_at: Some(Utc::now()),
        color: None,
        icon_background_color: None,
        icon: None,
        tags: draft.tags.clone(),
        post_connect_command: None,
        privilege_credentials: Vec::new(),
    }
}

fn normalized_import_group(
    request_group: Option<&str>,
    draft_group: Option<&String>,
    source: ConnectionImportSource,
) -> Option<String> {
    request_group
        .and_then(|group| {
            let trimmed = group.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        })
        .or_else(|| draft_group.cloned())
        .or_else(|| Some(source.default_group().to_string()))
}

fn unique_import_name(base_name: &str, existing_names: &HashSet<String>) -> String {
    if !existing_names.contains(base_name) {
        return base_name.to_string();
    }
    let mut index = 2usize;
    loop {
        let candidate = format!("{} ({})", base_name, index);
        if !existing_names.contains(&candidate) {
            return candidate;
        }
        index += 1;
    }
}

fn parse_securecrt_setting(line: &str) -> Option<(String, &str)> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
        return None;
    }
    let (_, rest) = trimmed.split_once(':')?;
    let (key_part, value_part) = rest.split_once('=')?;
    Some((unquote(key_part.trim()), value_part.trim()))
}

fn parse_plain_setting(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('#')
        || trimmed.starts_with(';')
        || (trimmed.starts_with('[') && trimmed.ends_with(']'))
    {
        return None;
    }
    let (key, value) = trimmed.split_once('=')?;
    Some((key.trim().to_string(), unquote(value.trim())))
}

fn normalize_key(key: &str) -> String {
    key.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .flat_map(|ch| ch.to_lowercase())
        .collect()
}

fn looks_like_secret_key(key: &str) -> bool {
    key.contains("password")
        || key.contains("passphrase")
        || key.contains("credential")
        || key.contains("vault")
        || key.contains("ciphertext")
        || key.contains("secret")
}

fn looks_like_proxy_key(key: &str) -> bool {
    key.contains("proxy")
        || key.contains("firewall")
        || key.contains("jumphost")
        || key.contains("jumpserver")
        || key.contains("bastion")
        || key.contains("gateway")
        || key.contains("socks")
}

fn is_imported_connection_field(key: &str) -> bool {
    matches!(
        key,
        "protocolname"
            | "protocol"
            | "hostname"
            | "host"
            | "address"
            | "ssh2hostname"
            | "username"
            | "user"
            | "loginname"
            | "account"
            | "userid"
            | "port"
            | "sshport"
            | "ssh2port"
            | "name"
            | "sessionname"
            | "label"
            | "identityfilename"
            | "identityfilenamev2"
            | "privatekeypath"
            | "keyfile"
            | "keypath"
            | "publickeyfile"
            | "certificatefile"
            | "certificatepath"
            | "certpath"
    )
}

fn pick_field(fields: &BTreeMap<String, String>, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| fields.get(*key).filter(|value| !value.trim().is_empty()))
        .cloned()
}

fn pick_json_string(
    map: &serde_json::Map<String, serde_json::Value>,
    keys: &[&str],
) -> Option<String> {
    keys.iter()
        .find_map(|key| map.get(*key).and_then(value_as_string))
        .filter(|value| !value.trim().is_empty())
}

fn pick_json_u16(map: &serde_json::Map<String, serde_json::Value>, keys: &[&str]) -> Option<u16> {
    keys.iter().find_map(|key| match map.get(*key)? {
        serde_json::Value::Number(number) => {
            number.as_u64().and_then(|value| u16::try_from(value).ok())
        }
        serde_json::Value::String(value) => value.parse::<u16>().ok(),
        _ => None,
    })
}

fn value_as_string(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(value) => Some(value.clone()),
        _ => None,
    }
}

fn collect_secret_json_keys(
    map: &serde_json::Map<String, serde_json::Value>,
    unsupported_fields: &mut Vec<String>,
) {
    for key in map.keys() {
        if looks_like_secret_key(&normalize_key(key)) {
            unsupported_fields.push(key.clone());
        }
    }
}

fn group_from_path(path: &Path, root: Option<&Path>) -> Option<String> {
    let root = root?;
    let relative = path.strip_prefix(root).ok()?;
    let parent = relative.parent()?;
    if parent.as_os_str().is_empty() {
        return None;
    }
    Some(format!(
        "{}/{}",
        DEFAULT_IMPORTED_GROUP,
        parent
            .components()
            .map(|component| component.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/")
    ))
}

fn group_from_segments<'a>(segments: impl Iterator<Item = &'a str>) -> Option<String> {
    let normalized = segments
        .map(str::trim)
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>();
    if normalized.is_empty() {
        return None;
    }
    Some(format!(
        "{}/{}",
        DEFAULT_IMPORTED_GROUP,
        normalized.join("/")
    ))
}

fn xshell_archive_group(entry_path: &str) -> Option<String> {
    let parent = Path::new(entry_path).parent()?.to_string_lossy();
    let stripped = parent
        .strip_prefix("Xshell/Sessions/")
        .or_else(|| parent.strip_prefix("Xshell/"))
        .unwrap_or(&parent);
    group_from_segments(stripped.split('/'))
}

fn parse_windterm_target(target: &str) -> (String, String) {
    let trimmed = target.trim();
    if let Some((username, host)) = trimmed.rsplit_once('@') {
        let username = username.trim();
        let host = host.trim();
        if !username.is_empty() && !host.is_empty() {
            return (host.to_string(), username.to_string());
        }
    }
    (trimmed.to_string(), "root".to_string())
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().to_string())
        .unwrap_or_else(|| "Imported connection".to_string())
}

fn unquote(value: &str) -> String {
    let trimmed = value.trim();
    trimmed
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .unwrap_or(trimmed)
        .to_string()
}

fn dedupe(values: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    values
        .into_iter()
        .filter(|value| seen.insert(value.clone()))
        .collect()
}

fn draft_id(draft: &ImportedConnectionDraft) -> String {
    let mut hasher = Sha256::new();
    hasher.update(draft.source.tag().as_bytes());
    hasher.update(b"\0");
    hasher.update(draft.protocol.tag().as_bytes());
    hasher.update(b"\0");
    hasher.update(draft.source_path.as_bytes());
    hasher.update(b"\0");
    hasher.update(draft.name.as_bytes());
    hasher.update(b"\0");
    hasher.update(draft.host.as_bytes());
    hasher.update(b"\0");
    hasher.update(draft.username.as_bytes());
    format!("{:x}", hasher.finalize())
}

#[cfg(test)]
mod tests {
    use std::{
        io::Write,
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    use super::*;

    fn fixture_path(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests")
            .join("fixtures")
            .join("connection_import")
            .join(name)
    }

    fn temp_import_file(extension: &str, content: &str) -> PathBuf {
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("oxideterm-import-{id}.{extension}"));
        std::fs::write(&path, content).unwrap();
        path
    }

    #[test]
    fn import_previews_preserve_source_metadata_and_exclude_embedded_secrets() {
        use ImportedConnectionAuthType::{Key, Password};
        let legacy = temp_import_file(
            "json",
            r#"[{"id":"legacy","title":"Legacy","host":"legacy.example.com","username":"root","port":"2225","type":"ssh"}]"#,
        );
        let finalshell_rows = vec![(
            "FinalShell Gateway",
            "finalshell.example.com",
            2224,
            "admin",
            Some("Imported/Production"),
            Password,
        )];
        for (source, path, expected, warning_count, unsupported, secrets) in [
            (
                ConnectionImportSource::SecureCrt,
                fixture_path("securecrt/basic.ini"),
                vec![(
                    "basic",
                    "gpu.example.com",
                    2222,
                    "alice",
                    Some("Imported"),
                    Key,
                )],
                1,
                vec!["Password V2"],
                vec!["redacted-encrypted-value"],
            ),
            (
                ConnectionImportSource::SecureCrt,
                fixture_path("securecrt/export.xml"),
                vec![(
                    "Gateway",
                    "gateway.example.com",
                    2202,
                    "deploy",
                    Some("Imported/Production"),
                    Key,
                )],
                1,
                vec!["Password V2"],
                vec!["securecrt-secret-sentinel"],
            ),
            (
                ConnectionImportSource::Termius,
                fixture_path("termius/export.json"),
                vec![
                    (
                        "Inference A",
                        "gpu-a.example.com",
                        22,
                        "root",
                        Some("Imported"),
                        Key,
                    ),
                    (
                        "Inference B",
                        "gpu-b.example.com",
                        2200,
                        "ubuntu",
                        Some("Imported"),
                        Password,
                    ),
                ],
                1,
                vec!["encryptedPassword"],
                vec!["redacted-encrypted-value"],
            ),
            (
                ConnectionImportSource::MobaXterm,
                fixture_path("mobaxterm/bookmarks.mxtsessions"),
                vec![(
                    "Prod GPU",
                    "prod-gpu.example.com",
                    2200,
                    "deploy",
                    Some("Imported/Production/GPU"),
                    Password,
                )],
                1,
                vec!["ImgNum"],
                vec![],
            ),
            (
                ConnectionImportSource::WindTerm,
                fixture_path("windterm/user.sessions"),
                vec![(
                    "Wind Prod",
                    "wind.example.com",
                    2222,
                    "admin",
                    Some("Imported/Production/Edge"),
                    Password,
                )],
                0,
                vec![],
                vec![],
            ),
            (
                ConnectionImportSource::Electerm,
                fixture_path("electerm/bookmarks.json"),
                vec![(
                    "Electerm Gateway",
                    "electerm.example.com",
                    2223,
                    "ops",
                    Some("Imported/Production/Edge"),
                    Password,
                )],
                4,
                vec![
                    "passphrase",
                    "privateKey",
                    "connectionHoppings",
                    "sshTunnels",
                ],
                vec![
                    "electerm-private-key-sentinel",
                    "electerm-passphrase-sentinel",
                    "nested-secret-sentinel",
                ],
            ),
            (
                ConnectionImportSource::Electerm,
                legacy.clone(),
                vec![(
                    "Legacy",
                    "legacy.example.com",
                    2225,
                    "root",
                    Some("Imported"),
                    Password,
                )],
                0,
                vec![],
                vec![],
            ),
            (
                ConnectionImportSource::FinalShell,
                fixture_path("finalshell"),
                finalshell_rows.clone(),
                4,
                vec![
                    "password",
                    "secret_key_id",
                    "proxy_id",
                    "port_forwarding_list",
                ],
                vec!["finalshell-password-sentinel"],
            ),
            (
                ConnectionImportSource::FinalShell,
                fixture_path("finalshell/conn"),
                finalshell_rows,
                4,
                vec![
                    "password",
                    "secret_key_id",
                    "proxy_id",
                    "port_forwarding_list",
                ],
                vec!["finalshell-password-sentinel"],
            ),
        ] {
            let preview =
                preview_connection_import(source, &[path.display().to_string()], &HashSet::new())
                    .unwrap();
            assert_eq!(preview.total, expected.len(), "{path:?}");
            assert!(preview.errors.is_empty(), "{path:?}: {:?}", preview.errors);
            assert_eq!(
                preview
                    .drafts
                    .iter()
                    .map(|draft| (
                        draft.name.as_str(),
                        draft.host.as_str(),
                        draft.port,
                        draft.username.as_str(),
                        draft.group.as_deref(),
                        draft.auth_type,
                    ))
                    .collect::<Vec<_>>(),
                expected,
                "{path:?}"
            );
            assert_eq!(preview.warnings, warning_count, "{path:?}");
            assert_eq!(
                preview
                    .drafts
                    .iter()
                    .flat_map(|draft| draft.unsupported_fields.iter().map(String::as_str))
                    .collect::<Vec<_>>(),
                unsupported,
                "{path:?}"
            );
            if source == ConnectionImportSource::SecureCrt {
                assert!(
                    preview.drafts[0]
                        .warnings
                        .iter()
                        .any(|warning| warning == "Password was not imported")
                );
            }
            let serialized = serde_json::to_string(&preview).unwrap();
            let debug = format!("{preview:?}");
            for secret in secrets {
                assert!(!serialized.contains(secret), "{path:?}: serialized secret");
                assert!(!debug.contains(secret), "{path:?}: debug secret");
            }
        }
        fs::remove_file(legacy).unwrap();
    }

    #[test]
    fn previews_xshell_archive_sessions_with_entry_groups() {
        let path = temp_import_file("xts", "");
        {
            let file = std::fs::File::create(&path).unwrap();
            let mut archive = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            archive
                .start_file("Xshell/Sessions/Production/GPU/model.xsh", options)
                .unwrap();
            archive
                .write_all(
                    b"[CONNECTION]\nProtocol=SSH\nHost=archive.example.com\nPort=2201\n\n[AUTHENTICATION]\nUserName=ops\n",
                )
                .unwrap();
            archive.finish().unwrap();
        }

        let preview = preview_connection_import(
            ConnectionImportSource::Xshell,
            &[path.display().to_string()],
            &HashSet::new(),
        )
        .unwrap();

        let draft = &preview.drafts[0];
        assert_eq!(preview.total, 1);
        assert_eq!(draft.name, "model");
        assert_eq!(draft.host, "archive.example.com");
        assert_eq!(draft.username, "ops");
        assert_eq!(draft.group.as_deref(), Some("Imported/Production/GPU"));
        assert!(draft.source_path.contains("Production/GPU/model.xsh"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn xshell_preview_and_selected_imports_preserve_metadata_and_rename_conflicts() {
        let store_path = std::env::temp_dir().join(format!(
            "oxideterm-connection-import-test-{}.json",
            Uuid::new_v4()
        ));
        let mut store = ConnectionStore::load(store_path).unwrap();
        let path = fixture_path("xshell/model.xsh");
        let preview = preview_connection_import(
            ConnectionImportSource::Xshell,
            &[path.display().to_string()],
            &HashSet::new(),
        )
        .unwrap();
        let draft = &preview.drafts[0];
        assert_eq!(draft.name, "model");
        assert_eq!(draft.host, "10.0.0.8");
        assert_eq!(draft.username, "ubuntu");
        assert!(
            draft
                .warnings
                .iter()
                .any(|warning| warning == "Password was not imported")
        );
        let draft_id = draft.id.clone();

        let result = apply_connection_import(
            &mut store,
            ConnectionImportApplyRequest {
                source: ConnectionImportSource::Xshell,
                paths: vec![path.display().to_string()],
                selected_draft_ids: vec![draft_id.clone()],
                duplicate_strategy: ConnectionImportDuplicateStrategy::Rename,
                target_group: Some("Imported/Xshell".to_string()),
                master_password: None,
            },
        )
        .unwrap();
        assert_eq!(result.imported, 1);
        assert_eq!(store.connections()[0].name, "model");
        assert_eq!(store.connections()[0].host, "10.0.0.8");
        assert_eq!(store.connections()[0].username, "ubuntu");
        assert_eq!(
            store.connections()[0].group.as_deref(),
            Some("Imported/Xshell")
        );

        let result = apply_connection_import(
            &mut store,
            ConnectionImportApplyRequest {
                source: ConnectionImportSource::Xshell,
                paths: vec![path.display().to_string()],
                selected_draft_ids: vec![draft_id],
                duplicate_strategy: ConnectionImportDuplicateStrategy::Rename,
                target_group: Some("Imported/Xshell".to_string()),
                master_password: None,
            },
        )
        .unwrap();
        assert_eq!(result.imported, 1);
        assert_eq!(result.renamed, 1);
        assert!(
            store
                .connections()
                .iter()
                .any(|conn| conn.name == "model (2)")
        );
        let _ = fs::remove_file(store.path());
    }

    #[test]
    fn invalid_import_files_report_errors_without_producing_drafts() {
        for (source, extension, content, message) in [
            (
                ConnectionImportSource::Xshell,
                "xsh",
                "UserName=alice\n",
                "Missing host",
            ),
            (
                ConnectionImportSource::Termius,
                "json",
                "{",
                "EOF while parsing an object",
            ),
        ] {
            let path = temp_import_file(extension, content);
            let preview =
                preview_connection_import(source, &[path.display().to_string()], &HashSet::new())
                    .unwrap();
            fs::remove_file(&path).unwrap();
            assert!(preview.drafts.is_empty());
            let [error] = preview.errors.as_slice() else {
                panic!("expected one import error");
            };
            assert_eq!(error.source_path, path.display().to_string());
            assert!(error.message.contains(message), "{}", error.message);
        }
    }

    #[test]
    fn xshell_preview_reports_unsupported_fields_and_invalid_ports() {
        for (content, warning, unsupported) in [
            (
                "Host=gpu.invalid\nUserName=alice\nPort=abc\n",
                "Invalid port; defaulted to 22",
                vec![],
            ),
            (
                "Host=gpu.invalid\nUserName=alice\nProxyServer=jump.example.com\n",
                "Proxy/jump setting was not imported",
                vec!["ProxyServer"],
            ),
        ] {
            let path = temp_import_file("xsh", content);
            let preview = preview_connection_import(
                ConnectionImportSource::Xshell,
                &[path.display().to_string()],
                &HashSet::new(),
            )
            .unwrap();
            fs::remove_file(path).unwrap();
            let [draft] = preview.drafts.as_slice() else {
                panic!("expected one draft");
            };
            assert_eq!(
                (draft.host.as_str(), draft.username.as_str(), draft.port),
                ("gpu.invalid", "alice", 22)
            );
            assert!(draft.proxy_chain.is_empty());
            assert_eq!(draft.warnings, [warning]);
            assert_eq!(draft.unsupported_fields, unsupported);
        }
    }

    #[test]
    fn exported_bookmarks_preserve_hierarchy_and_omit_credentials() {
        use ConnectionImportSource::*;
        use ImportedConnectionProtocol::*;
        let root = tempfile::tempdir().unwrap();
        let cases = [
            (
                RoyalTs,
                "sites.json",
                r#"{"Objects":[{"Type":"RoyalFolder","Name":"Ops","Items":[{"Type":"RoyalVNCConnection","Name":"Screen","ComputerName":"mac","Password":"omit-me"},{"Type":"RoyalRDSConnection","ComputerName":"win"},{"Type":"RoyalSSHConnection","ComputerName":"shell"},{"Type":"RoyalFileTransferConnection","Protocol":"FTP","ComputerName":"files"}]}]}"#,
                vec![
                    ("Screen", Vnc, 5900, "Imported/Ops"),
                    ("win", Rdp, 3389, "Imported/Ops"),
                    ("shell", Ssh, 22, "Imported/Ops"),
                    ("files", Ftp, 21, "Imported/Ops"),
                ],
            ),
            (
                MRemoteNg,
                "confCons.xml",
                r#"<Connections><Node Type="Container" Name="Lab"><Node Type="Container" Name="EU"><Node Type="Connection" Name="Desk" Protocol="RDP" Hostname="pc" Username="sam" Domain="CORP" Port="3390" Password="omit-me"/><Node Type="Connection" Protocol="SSH2" Hostname="bastion"/></Node></Node></Connections>"#,
                vec![
                    ("Desk", Rdp, 3390, "Imported/Lab/EU"),
                    ("bastion", Ssh, 22, "Imported/Lab/EU"),
                ],
            ),
            (
                SuperPutty,
                "Sessions.XML",
                r#"<ArrayOfSessionData><SessionData SessionId="EU/Lab/Jump" Host="jump" Port="2200" Proto="SSH" Username="admin" ExtraArgs="-pw omit-me"/></ArrayOfSessionData>"#,
                vec![("Jump", Ssh, 2200, "Imported/EU/Lab")],
            ),
            (
                SuperPutty,
                "mtputty.xml",
                r#"<Servers><Node Type="0"><DisplayName>US</DisplayName><Node Type="1"><DisplayName>DB</DisplayName><ServerName>db</ServerName><Password>omit-me</Password></Node></Node></Servers>"#,
                vec![("DB", Ssh, 22, "Imported/US")],
            ),
            (
                FileZilla,
                "sitemanager.xml",
                r#"<FileZilla3><Servers><Folder>Ops &amp; IT<Folder>West<Server><Host>box</Host><Protocol>1</Protocol><User>dev</User><Keyfile>/id</Keyfile><RemoteDir>1 0 3 srv 5 my 数据</RemoteDir><Pass encoding="base64">omit-me</Pass><Name>Data</Name></Server><Server><Host>pub</Host><Protocol>0</Protocol><RemoteDir>/public</RemoteDir></Server><Server><Host>safe</Host><Protocol>4</Protocol></Server></Folder></Folder></Servers></FileZilla3>"#,
                vec![
                    ("Data", Sftp, 22, "Imported/Ops & IT/West"),
                    ("pub", Ftp, 21, "Imported/Ops & IT/West"),
                    ("safe", Ftps, 21, "Imported/Ops & IT/West"),
                ],
            ),
            (
                Cyberduck,
                "site.duck",
                r#"<?xml version="1.0"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict><key>Nickname</key><string>Lake</string><key>Protocol</key><string>sftp</string><key>Hostname</key><string>lake</string><key>Port</key><integer>2222</integer><key>Path</key><string>/lake</string><key>Password</key><data>omit-me</data></dict></plist>"#,
                vec![("Lake", Sftp, 2222, "")],
            ),
            (
                Transmit,
                "favorites.plist",
                r#"<plist><dict><key>collections</key><array><dict><key>name</key><string>Backup</string><key>favorites</key><array><dict><key>address</key><string>nas</string><key>protocol</key><string>FTPS</string><key>initialPath</key><string>/nightly</string><key>password</key><string>omit-me</string></dict></array></dict></array></dict></plist>"#,
                vec![("nas", Ftps, 21, "Imported/Backup")],
            ),
            (
                Zoc,
                "hosts.ini",
                "[Old]\nHost=old\nDevice=Telnet\n[Build]\nConnect=build:2022\nConnectionType=SSH\nUser=ci\nFolder=Lab/CI\nKeyFile=/key\nEncryptedPassword=omit-me",
                vec![("Build", Ssh, 2022, "Imported/Lab/CI")],
            ),
        ];
        for (source, file, text, expected) in cases {
            let dir = root.path().join(file.to_owned() + ".d");
            fs::create_dir(&dir).unwrap();
            let path = dir.join(file);
            fs::write(&path, text).unwrap();
            let input = if matches!(source, Cyberduck | SuperPutty) {
                dir
            } else {
                path
            };
            let preview =
                preview_connection_import(source, &[input.display().to_string()], &HashSet::new())
                    .unwrap();
            assert!(!format!("{preview:?}").contains("omit-me"));
            assert!(!serde_json::to_string(&preview).unwrap().contains("omit-me"));
            assert_eq!(
                preview
                    .drafts
                    .iter()
                    .map(|d| (
                        d.name.as_str(),
                        d.protocol,
                        d.port,
                        d.group.as_deref().unwrap_or("")
                    ))
                    .collect::<Vec<_>>(),
                expected,
                "{file}: {:?}",
                preview.errors
            );
            let first = &preview.drafts[0];
            assert_eq!(first.warnings, ["Password was not imported"], "{file}");
            match source {
                MRemoteNg => assert_eq!(first.domain.as_deref(), Some("CORP")),
                FileZilla => {
                    assert_eq!(first.initial_remote_path.as_deref(), Some("/srv/my 数据"));
                    assert_eq!(
                        preview.drafts[1].initial_remote_path.as_deref(),
                        Some("/public")
                    );
                    assert_eq!(first.key_path.as_deref(), Some("/id"));
                }
                Cyberduck => assert_eq!(first.initial_remote_path.as_deref(), Some("/lake")),
                Transmit => assert_eq!(first.initial_remote_path.as_deref(), Some("/nightly")),
                Zoc => assert_eq!(first.key_path.as_deref(), Some("/key")),
                _ => {}
            }
        }
    }

    #[test]
    fn csv_selection_persists_transfer_profiles_and_detects_cross_store_duplicates() {
        use crate::FtpSecurity;
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("records.csv");
        let db = root.path().join("store.json");
        fs::write(&file,concat!(
            "\u{feff}Title,Folder,TYPE,Address,Port,User,Auth_Type,Private_Key,Remote_Path,Tags,Password\r\n",
            "\"Ops, \"\"A\"\"\",Lab,ssh,jump,,sam,agent,,,\"one,two\",\"omit-me\r\nsecond\"\r\n",
            "Files,Lab/EU,sftp,box,2222,dev,key,/id,/srv,,\n",
            "Public,Web,ftp,pub,,guest,,,/pub,,\n",
            "TLS,Web,ftps,secure,990,alice,,,/drop,,\n",
            "Explicit,,ftps,other,,bob,,,,,\n",
            "Desktop,,rdp,win,,sam,,,,,\n",
            "View,,vnc,mac,,sam,,,,,\n",
        )).unwrap();
        let mut store = ConnectionStore::load(db.clone()).unwrap();
        let paths = vec![file.display().to_string()];
        let source = ConnectionImportSource::Csv;
        let preview = preview_connection_import(source, &paths, &HashSet::new()).unwrap();
        assert!(!format!("{preview:?}").contains("omit-me"));
        assert!(!serde_json::to_string(&preview).unwrap().contains("omit-me"));
        assert_eq!(preview.drafts[0].warnings, ["Password was not imported"]);
        let request = ConnectionImportApplyRequest {
            source,
            paths,
            selected_draft_ids: preview.drafts.iter().map(|d| d.id.clone()).collect(),
            duplicate_strategy: ConnectionImportDuplicateStrategy::Skip,
            target_group: None,
            master_password: None,
        };
        let result = apply_connection_import(&mut store, request.clone()).unwrap();
        assert_eq!(result.imported, 7, "{:?}", result.errors);
        let mut store = ConnectionStore::load(db.clone()).unwrap();
        assert!(!fs::read_to_string(db).unwrap().contains("omit-me"));
        assert_eq!(store.connections()[0].name, "Ops, \"A\"");
        assert_eq!(store.connections()[0].tags, ["one", "two"]);
        assert!(matches!(store.connections()[0].auth, SavedAuth::Agent));
        let sftp = &store.standalone_sftp_profiles()[0];
        assert_eq!(
            (sftp.name.as_str(), sftp.username.as_str(), sftp.port),
            ("Files", "dev", 2222)
        );
        assert_eq!(sftp.group.as_deref(), Some("Imported/Lab/EU"));
        assert_eq!(sftp.initial_remote_path.as_deref(), Some("/srv"));
        assert!(matches!(&sftp.auth,SavedAuth::Key{key_path,..} if key_path=="/id"));
        for (name, security, port, user, path) in [
            ("Public", FtpSecurity::Plain, 21, "guest", "/pub"),
            ("TLS", FtpSecurity::ExplicitTls, 990, "alice", "/drop"),
            ("Explicit", FtpSecurity::ExplicitTls, 21, "bob", ""),
        ] {
            let ftp = store
                .ftp_profiles()
                .iter()
                .find(|f| f.name == name)
                .unwrap();
            assert_eq!(
                (
                    ftp.security,
                    ftp.port,
                    ftp.username.as_str(),
                    ftp.initial_path.as_str()
                ),
                (security, port, user, path)
            );
            assert_eq!(
                ftp.group.as_deref(),
                Some(if name == "Explicit" {
                    "Imported/CSV"
                } else {
                    "Imported/Web"
                })
            );
        }
        assert_eq!(
            apply_connection_import(&mut store, request)
                .unwrap()
                .skipped,
            7
        );
    }

    #[test]
    fn imports_tabby_winscp_rdm_putty_and_xshell_rdp_directory() {
        let root = tempfile::tempdir().unwrap();

        // 1. Tabby YAML: resolves group id, jumpHost chain, filters non-SSH, warns on password.
        let tabby_path = root.path().join("tabby.yaml");
        fs::write(
            &tabby_path,
            r#"
groups:
  - id: grp-prod
    name: Production/EU
profiles:
  - id: p-local
    type: local
    name: Local Shell
  - id: p-bastion
    type: ssh
    name: Bastion
    group: grp-prod
    options:
      host: bastion.example.com
      port: 2200
      user: jump
      auth: publicKey
      privateKeys:
        - /keys/bastion
      agentForward: true
  - id: p-app
    type: ssh
    name: App Server
    group: grp-prod
    options:
      host: 10.0.1.5
      user: deploy
      password: tabby-plaintext-secret
      jumpHost: p-bastion
"#,
        )
        .unwrap();
        let tabby_preview = preview_connection_import(
            ConnectionImportSource::Tabby,
            &[tabby_path.display().to_string()],
            &HashSet::new(),
        )
        .unwrap();
        assert_eq!(tabby_preview.drafts.len(), 2);
        let app = tabby_preview
            .drafts
            .iter()
            .find(|d| d.name == "App Server")
            .unwrap();
        assert_eq!(app.group.as_deref(), Some("Imported/Production/EU"));
        assert_eq!(app.proxy_chain.len(), 1);
        assert_eq!(app.proxy_chain[0].host, "bastion.example.com");
        assert_eq!(app.proxy_chain[0].port, 2200);
        assert!(app.proxy_chain[0].agent_forwarding);
        assert!(
            !format!("{tabby_preview:?}").contains("tabby-plaintext-secret"),
            "preview must never expose source password"
        );

        // 2. WinSCP .ini: decodes nested percent-encoded folder, skips FTP, keeps SFTP.
        let winscp_path = root.path().join("WinSCP.ini");
        fs::write(
            &winscp_path,
            "[Sessions\\Prod/DB%20Primary]\nHostName=db.example.com\nPortNumber=2222\nUserName=dba\nFSProtocol=5\nPublicKeyFile=C%3A%5Ckeys%5Cdb.ppk\n\n[Sessions\\LegacyFTP]\nHostName=ftp.example.com\nFSProtocol=2\n",
        )
        .unwrap();
        let winscp_preview = preview_connection_import(
            ConnectionImportSource::WinScp,
            &[winscp_path.display().to_string()],
            &HashSet::new(),
        )
        .unwrap();
        let [winscp_draft] = winscp_preview.drafts.as_slice() else {
            panic!("expected one SFTP site from WinSCP.ini");
        };
        assert_eq!(winscp_draft.name, "DB Primary");
        assert_eq!(winscp_draft.group.as_deref(), Some("Imported/Prod"));
        assert_eq!(winscp_draft.port, 2222);
        assert_eq!(winscp_draft.key_path.as_deref(), Some("C:\\keys\\db.ppk"));

        // 3. Remote Desktop Manager JSON: imports SSH + RDP (with domain) + VNC, stages secret out of preview.
        let rdm_path = root.path().join("rdm.json");
        fs::write(
            &rdm_path,
            r#"{
  "Connections": [
    {
      "ConnectionType": "Group",
      "Name": "Corp",
      "Connections": [
        {
          "ConnectionType": "SSHShell",
          "Name": "Linux Box",
          "Host": "linux.corp.local",
          "Port": 22,
          "Credentials": { "UserName": "ops", "SafePassword": "enc" }
        },
        {
          "ConnectionType": "RDPConfigured",
          "Name": "Win Jump",
          "Host": "win.corp.local:3390",
          "Credentials": { "UserName": "CORP\\alice", "Password": "rdm-secret-value" }
        },
        {
          "ConnectionType": "VNC",
          "Name": "Mac Build",
          "Host": "mac.corp.local"
        }
      ]
    }
  ]
}"#,
        )
        .unwrap();
        let rdm_preview = preview_connection_import(
            ConnectionImportSource::RemoteDesktopManager,
            &[rdm_path.display().to_string()],
            &HashSet::new(),
        )
        .unwrap();
        assert_eq!(rdm_preview.drafts.len(), 3);
        assert!(
            !format!("{rdm_preview:?}").contains("rdm-secret-value"),
            "RDM preview must not leak plaintext password"
        );
        let rdm_rdp = rdm_preview
            .drafts
            .iter()
            .find(|d| d.name == "Win Jump")
            .unwrap();
        assert_eq!(rdm_rdp.protocol, ImportedConnectionProtocol::Rdp);
        assert_eq!(rdm_rdp.port, 3390);
        assert_eq!(rdm_rdp.username, "alice");
        assert_eq!(rdm_rdp.domain.as_deref(), Some("CORP"));
        assert_eq!(rdm_rdp.group.as_deref(), Some("Imported/Corp"));
        assert!(rdm_rdp.has_saved_password);

        // 4. PuTTY .reg: hex port, unescaped path, user@host, skips Default%20Settings & serial, keeps dots in name.
        let putty_path = root.path().join("putty.reg");
        fs::write(
            &putty_path,
            "Windows Registry Editor Version 5.00\r\n\r\n[HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\Default%20Settings]\r\n\"HostName\"=\"ignored.local\"\r\n\r\n[HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\prod.eu.01]\r\n\"Protocol\"=\"ssh\"\r\n\"HostName\"=\"ops@10.0.0.5\"\r\n\"PortNumber\"=dword:000008ae\r\n\"PublicKeyFile\"=\"C:\\\\Users\\\\ops\\\\id.ppk\"\r\n\r\n[HKEY_CURRENT_USER\\Software\\SimonTatham\\PuTTY\\Sessions\\COM1]\r\n\"Protocol\"=\"serial\"\r\n\"HostName\"=\"COM1\"\r\n",
        )
        .unwrap();
        let putty_preview = preview_connection_import(
            ConnectionImportSource::Putty,
            &[putty_path.display().to_string()],
            &HashSet::new(),
        )
        .unwrap();
        let [putty_draft] = putty_preview.drafts.as_slice() else {
            panic!("expected one SSH session from putty.reg");
        };
        assert_eq!(putty_draft.name, "prod.eu.01");
        assert_eq!(putty_draft.host, "10.0.0.5");
        assert_eq!(putty_draft.username, "ops");
        assert_eq!(putty_draft.port, 2222);
        assert_eq!(
            putty_draft.key_path.as_deref(),
            Some("C:\\Users\\ops\\id.ppk")
        );

        // 5. Xshell whole-directory with nested Sessions/ tree + SSH + RDP (.xsh & .xrdp) applied to ConnectionStore.
        let xshell_root = root.path().join("Xshell");
        let win_dir = xshell_root.join("Sessions").join("Prod").join("Windows");
        fs::create_dir_all(&win_dir).unwrap();
        fs::write(
            xshell_root.join("Sessions").join("Prod").join("web.xsh"),
            "[CONNECTION]\nProtocol=SSH\nHost=web.prod.local\nPort=22\n[CONNECTION:AUTHENTICATION]\nUserName=ubuntu\n",
        )
        .unwrap();
        fs::write(
            win_dir.join("ad01.xsh"),
            "[CONNECTION]\nProtocol=RDP\nHost=ad01.prod.local\nPort=3389\n[CONNECTION:AUTHENTICATION]\nUserName=AD\\admin\n",
        )
        .unwrap();
        fs::write(
            win_dir.join("sql01.xrdp"),
            "[CONNECTION]\nHost=sql01.prod.local\nPort=3399\nUserName=sa\n",
        )
        .unwrap();
        fs::write(win_dir.join("readme.txt"), "not a session").unwrap();

        let xshell_preview = preview_connection_import(
            ConnectionImportSource::Xshell,
            &[xshell_root.display().to_string()],
            &HashSet::new(),
        )
        .unwrap();
        assert_eq!(xshell_preview.drafts.len(), 3);
        let ad01 = xshell_preview
            .drafts
            .iter()
            .find(|d| d.name == "ad01")
            .unwrap();
        assert_eq!(ad01.protocol, ImportedConnectionProtocol::Rdp);
        assert_eq!(ad01.group.as_deref(), Some("Imported/Prod/Windows"));
        assert_eq!(ad01.domain.as_deref(), Some("AD"));
        assert_eq!(ad01.username, "admin");

        let mut store = ConnectionStore::load(root.path().join("store.json")).unwrap();
        let applied = apply_connection_import(
            &mut store,
            ConnectionImportApplyRequest {
                source: ConnectionImportSource::Xshell,
                paths: vec![xshell_root.display().to_string()],
                selected_draft_ids: xshell_preview.drafts.iter().map(|d| d.id.clone()).collect(),
                duplicate_strategy: ConnectionImportDuplicateStrategy::Skip,
                target_group: None,
                master_password: None,
            },
        )
        .unwrap();
        assert_eq!(applied.imported, 3);
        assert_eq!(store.connections().len(), 1);
        assert_eq!(store.remote_desktop_profiles().len(), 2);
        assert!(
            store
                .remote_desktop_profiles()
                .iter()
                .any(|p| p.name == "ad01" && p.group.as_deref() == Some("Imported/Prod/Windows"))
        );
    }
}
