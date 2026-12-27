use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow, bail};
use oxideterm_ssh_launch::config::host_patterns_match;
pub(crate) use oxideterm_ssh_launch::config::{split_ssh_words, strip_comment};

use crate::ssh_paths::{default_ssh_dir, expand_home_path, user_ssh_dir};
use crate::{
    ConnectionStore, ConnectionX11ForwardingMode, ConnectionX11ForwardingOptions, SecretString,
    SshAlgorithmPreferences,
};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SshConfigHost {
    pub alias: String,
    pub hostname: Option<String>,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub connect_timeout_seconds: Option<u64>,
    pub keep_alive_interval_seconds: Option<u32>,
    pub keep_alive_count_max: Option<u32>,
    pub compression: Option<bool>,
    /// Explicit algorithm lists from this host's OpenSSH directives.
    pub ssh_algorithms: SshAlgorithmPreferences,
    pub identities: crate::SshIdentities,
    pub gssapi_authentication: bool,
    pub gssapi_server_identity: Option<String>,
    pub gssapi_delegate_credentials: bool,
    pub identity_agent: Option<String>,
    pub agent_forwarding: bool,
    pub agent_forwarding_socket: Option<String>,
    pub x11_forwarding: ConnectionX11ForwardingOptions,
    pub proxy_chain: Vec<SshConfigProxyHop>,
    pub proxy_command: Option<Vec<SecretString>>,
    pub remote_command: Option<SecretString>,
    pub already_imported: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SshConfigProxyHop {
    pub host: String,
    pub user: Option<String>,
    pub port: Option<u16>,
    pub identities: crate::SshIdentities,
    pub requires_proxy_command: bool,
    pub gssapi_authentication: bool,
    pub gssapi_server_identity: Option<String>,
    pub gssapi_delegate_credentials: bool,
    pub identity_agent: Option<String>,
    pub agent_forwarding: bool,
    pub agent_forwarding_socket: Option<String>,
    /// Explicit algorithm lists for this hop, independent of the destination.
    pub ssh_algorithms: SshAlgorithmPreferences,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SshBatchImportResult {
    pub imported: Vec<String>,
    pub skipped: Vec<String>,
    pub errors: Vec<SshConfigImportError>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SshConfigImportError {
    pub alias: String,
    pub message: String,
}

#[derive(Clone, Debug, Default)]
struct SshHostBlock {
    patterns: Vec<String>,
    options: SshHostOptions,
}

#[derive(Clone, Debug, Default)]
struct SshHostOptions {
    hostname: Option<String>,
    user: Option<String>,
    port: Option<u16>,
    connect_timeout_seconds: Option<u64>,
    keep_alive_interval_seconds: Option<u32>,
    keep_alive_count_max: Option<u32>,
    compression: Option<String>,
    ssh_algorithms: SshAlgorithmPreferences,
    identity_files: Vec<String>,
    certificate_files: Vec<String>,
    identities_only: Option<String>,
    gssapi_authentication: Option<String>,
    gssapi_server_identity: Option<String>,
    gssapi_delegate_credentials: Option<String>,
    identity_agent: Option<String>,
    forward_agent: Option<String>,
    forward_x11: Option<String>,
    forward_x11_trusted: Option<String>,
    forward_x11_timeout: Option<String>,
    proxy_jump: Option<String>,
    proxy_command: Option<Vec<SecretString>>,
    remote_command: Option<SecretString>,
}

const MAX_PROXY_JUMP_DEPTH: usize = 16;

pub fn default_ssh_config_path() -> PathBuf {
    ssh_config_path_in_dirs(default_ssh_dir(), user_ssh_dir())
}

fn ssh_config_path_in_dirs(ssh_dir: PathBuf, user_dir: PathBuf) -> PathBuf {
    let preferred = ssh_dir.join("config");
    // An existing portable config, including an empty one, owns host selection.
    // Only absence selects the user's config; an access error must not switch profiles.
    if preferred.try_exists().unwrap_or(true) {
        preferred
    } else {
        user_dir.join("config")
    }
}

pub fn list_ssh_config_hosts(existing_names: &HashSet<String>) -> Result<Vec<SshConfigHost>> {
    let path = default_ssh_config_path();
    list_ssh_config_hosts_from_path(&path, existing_names)
}

pub fn list_ssh_config_hosts_from_path(
    path: &Path,
    existing_names: &HashSet<String>,
) -> Result<Vec<SshConfigHost>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let blocks = parse_ssh_config_file(path)?;
    list_hosts(&blocks, existing_names)
}

fn list_hosts(
    blocks: &[SshHostBlock],
    existing_names: &HashSet<String>,
) -> Result<Vec<SshConfigHost>> {
    let index = HostIndex::new(blocks);
    let existing_names = existing_names
        .iter()
        .map(|name| name.to_lowercase())
        .collect::<HashSet<_>>();
    let mut hosts = Vec::new();
    let mut seen_aliases = HashSet::new();
    for block in blocks {
        for alias in &block.patterns {
            if alias.starts_with('!') {
                continue;
            }
            if !seen_aliases.insert(alias.to_lowercase()) {
                continue;
            }
            if alias_contains_pattern(&alias) {
                continue;
            }
            if !index.declared.contains(&alias.to_ascii_lowercase()) {
                continue;
            }
            let Ok(mut host) = resolve_host(alias, &|name| index.options(name)) else {
                continue;
            };
            host.already_imported = existing_names.contains(&alias.to_lowercase());
            hosts.push(host);
        }
    }
    Ok(hosts)
}

pub fn resolve_ssh_config_alias(alias: &str) -> Result<Option<SshConfigHost>> {
    let path = default_ssh_config_path();
    if !path.exists() {
        return Ok(None);
    }
    let blocks = parse_ssh_config_file(&path)?;
    resolve_ssh_config_alias_from_blocks(alias, &blocks)
}

pub fn resolve_proxy_command(
    command: SecretString,
    alias: &str,
    hostname: &str,
    user: Option<&str>,
    port: Option<u16>,
) -> Vec<SecretString> {
    // Tokenize directly into zeroizing owners before expanding OpenSSH placeholders.
    split_ssh_words(command.expose_secret())
        .into_iter()
        .map(SecretString::from)
        .map(|word| {
            SecretString::new(expand_proxy_command_tokens(
                word.expose_secret(),
                alias,
                hostname,
                user,
                port,
            ))
        })
        .collect()
}

/// Resolve one immutable snapshot of the file and its includes, then commit once.
pub fn import_ssh_config_hosts(
    store: &mut ConnectionStore,
    selected: Option<&[String]>,
    use_agent: bool,
) -> Result<SshBatchImportResult> {
    let path = default_ssh_config_path();
    if !path.try_exists()? {
        return Ok(SshBatchImportResult::default());
    }
    import_hosts_from_path(store, &path, selected, use_agent)
}

fn import_hosts_from_path(
    store: &mut ConnectionStore,
    path: &Path,
    selected: Option<&[String]>,
    use_agent: bool,
) -> Result<SshBatchImportResult> {
    let blocks = parse_ssh_config_file(path)?;
    let index = HostIndex::new(&blocks);
    let mut names = HashSet::new();
    for conn in store.connections() {
        names.insert(conn.name.to_ascii_lowercase());
        if conn.tags.iter().any(|tag| tag == crate::SSH_CONFIG_TAG)
            && let Some(policy) = &conn.options.ssh_config_auth
        {
            names.insert(policy.alias.to_ascii_lowercase());
        }
    }
    let mut pending = Vec::new();
    let mut result = SshBatchImportResult::default();
    let mut reserve = |alias: &str| {
        let key = alias.to_ascii_lowercase();
        if !index.declared.contains(&key) || !names.insert(key) {
            result.skipped.push(alias.to_string());
            return;
        }
        match resolve_host(alias, &|name| index.options(name))
            .and_then(|host| crate::saved_connection_from_ssh_host_with_policy(host, use_agent))
        {
            Ok(row) => {
                pending.push(row);
                result.imported.push(alias.to_string());
            }
            Err(_) => result.errors.push(SshConfigImportError {
                alias: alias.to_owned(),
                message: "Unsupported or invalid SSH config entry".into(),
            }),
        }
    };
    if let Some(aliases) = selected {
        for alias in aliases {
            reserve(alias);
        }
    } else {
        for alias in blocks.iter().flat_map(|block| &block.patterns) {
            if !alias.starts_with('!') && !alias_contains_pattern(alias) {
                reserve(alias);
            }
        }
    }
    store.save_ssh_config_batch(pending)?;
    Ok(result)
}

pub fn import_ssh_config_alias_with_policy(
    store: &mut ConnectionStore,
    alias: &str,
    use_agent: bool,
) -> Result<bool> {
    let outcome = import_ssh_config_hosts(store, Some(&[alias.to_owned()]), use_agent)?;
    anyhow::ensure!(
        outcome.errors.is_empty(),
        "Unsupported or invalid SSH config entry"
    );
    Ok(!outcome.imported.is_empty())
}

/// Resolves and imports one literal SSH config alias as one store transaction.
pub fn import_ssh_config_alias(store: &mut ConnectionStore, alias: &str) -> Result<bool> {
    import_ssh_config_alias_with_policy(store, alias, false)
}

/// Returns whether text can represent one literal SSH config alias.
pub fn is_literal_ssh_config_alias_query(query: &str) -> bool {
    !query.is_empty()
        && !query
            .chars()
            .any(|character| character.is_whitespace() || matches!(character, '@' | ':'))
}

/// Resolves a case-insensitive query to the canonical alias stored in the SSH config.
pub fn canonical_ssh_config_alias<'a>(hosts: &'a [SshConfigHost], query: &str) -> Option<&'a str> {
    if !is_literal_ssh_config_alias_query(query) {
        return None;
    }
    hosts
        .iter()
        .find(|host| host.alias.eq_ignore_ascii_case(query))
        .map(|host| host.alias.as_str())
}

#[derive(Default)]
struct ListingInputs {
    files: Vec<(PathBuf, PathBuf, u64, std::time::SystemTime)>,
    includes: Vec<(PathBuf, String, Vec<PathBuf>)>,
}
impl ListingInputs {
    fn valid(&self, root: &Path) -> bool {
        self.files.first().is_some_and(|file| file.0 == root)
            && self.files.iter().all(|(path, canonical, len, modified)| {
                path.canonicalize().is_ok_and(|p| p == *canonical)
                    && fs::metadata(path)
                        .is_ok_and(|m| m.len() == *len && m.modified().ok() == Some(*modified))
            })
            && self
                .includes
                .iter()
                .all(|(base, pattern, files)| expand_include_path(base, pattern) == *files)
    }
}

/// Window-local display cache. Never use a cached row to open a connection:
/// agent paths, proxy arguments, and remote commands are resolved on demand.
#[derive(Default)]
pub struct SshConfigListing {
    inputs: ListingInputs,
    rows: Vec<SshConfigHost>,
}
impl SshConfigListing {
    pub fn load(&mut self, names: &HashSet<String>) -> Result<Vec<SshConfigHost>> {
        self.load_path(&default_ssh_config_path(), names)
    }
    fn load_path(&mut self, path: &Path, names: &HashSet<String>) -> Result<Vec<SshConfigHost>> {
        if !path.try_exists()? {
            *self = Self::default();
            return Ok(Vec::new());
        }
        if !self.inputs.valid(path) {
            *self = Self::default();
            let mut inputs = Some(ListingInputs::default());
            let blocks = parse_with_inputs(path, &mut inputs)?;
            let hosts = list_hosts(&blocks, &HashSet::new())?;
            self.rows = hosts
                .into_iter()
                .map(|host| SshConfigHost {
                    alias: host.alias,
                    hostname: host.hostname,
                    user: host.user,
                    port: host.port,
                    ..Default::default()
                })
                .collect();
            self.inputs = inputs.unwrap_or_default();
        }
        let imported = names
            .iter()
            .map(|s| s.to_lowercase())
            .collect::<HashSet<_>>();
        let mut rows = self.rows.clone();
        for row in &mut rows {
            row.already_imported = imported.contains(&row.alias.to_lowercase());
        }
        Ok(rows)
    }
}

fn parse_ssh_config_file(path: &Path) -> Result<Vec<SshHostBlock>> {
    parse_with_inputs(path, &mut None)
}
fn parse_with_inputs(path: &Path, inputs: &mut Option<ListingInputs>) -> Result<Vec<SshHostBlock>> {
    // Includes are parsed in place because an included Host block changes the
    // active context for the lines that follow it, just as textual inclusion does.
    let mut blocks = vec![SshHostBlock::default()];
    let mut active_files = HashSet::new();
    let mut current_block = 0;
    parse_ssh_config_file_into(
        path,
        &mut active_files,
        &mut blocks,
        &mut current_block,
        inputs,
    )?;
    Ok(blocks)
}

fn parse_ssh_config_file_into(
    path: &Path,
    active_files: &mut HashSet<PathBuf>,
    blocks: &mut Vec<SshHostBlock>,
    current_block: &mut usize,
    inputs: &mut Option<ListingInputs>,
) -> Result<()> {
    let original = path;
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if let Some(stamps) = inputs.as_mut() {
        if let Some((len, modified)) = fs::metadata(&path)
            .ok()
            .and_then(|m| Some((m.len(), m.modified().ok()?)))
        {
            stamps
                .files
                .push((original.to_owned(), path.clone(), len, modified));
        } else {
            *inputs = None;
        }
    }
    if !active_files.insert(path.clone()) {
        bail!(
            "recursive SSH config Include detected at {}",
            path.display()
        );
    }
    let source =
        fs::read_to_string(&path).with_context(|| format!("failed to read {}", path.display()))?;
    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));

    for raw_line in source.lines() {
        if let Some(remote_command) = remote_command_value(raw_line) {
            if blocks[*current_block].options.remote_command.is_none() {
                // Keep imported commands redacted until the existing persisted
                // post-connect field takes ownership of the resolved value.
                blocks[*current_block].options.remote_command = Some(SecretString::new(
                    (!remote_command.eq_ignore_ascii_case("none"))
                        .then_some(remote_command)
                        .unwrap_or_default(),
                ));
            }
            continue;
        }
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        // Split only the directive boundary. '=' inside paths or command arguments is data.
        let end = line
            .find(|c: char| c.is_whitespace() || c == '=')
            .unwrap_or(line.len());
        let tail = line[end..].trim_start();
        let mut words = vec![line[..end].to_owned()];
        words.extend(split_ssh_words(
            tail.strip_prefix('=').unwrap_or(tail).trim_start(),
        ));
        let (keyword, values) = words.split_first().expect("words is known to be non-empty");
        let key = keyword.to_ascii_lowercase();
        if key == "include" {
            for pattern in values {
                let paths = expand_include_path(base_dir, pattern);
                if let Some(stamps) = inputs.as_mut() {
                    stamps
                        .includes
                        .push((base_dir.to_owned(), pattern.clone(), paths.clone()));
                }
                for include_path in paths {
                    parse_ssh_config_file_into(
                        &include_path,
                        active_files,
                        blocks,
                        current_block,
                        inputs,
                    )?;
                }
            }
            continue;
        }
        if key == "host" {
            blocks.push(SshHostBlock {
                patterns: values.to_vec(),
                options: SshHostOptions::default(),
            });
            *current_block = blocks.len() - 1;
            continue;
        }
        if key == "match" {
            // Match supports runtime predicates such as exec and canonical host.
            // Do not leak its conditional options into the preceding Host block.
            blocks.push(SshHostBlock {
                patterns: vec!["!__oxideterm_unsupported_match__".to_string()],
                options: SshHostOptions::default(),
            });
            *current_block = blocks.len() - 1;
            continue;
        }

        apply_option(&mut blocks[*current_block].options, &key, values);
    }
    active_files.remove(&path);
    Ok(())
}

fn apply_option(options: &mut SshHostOptions, key: &str, values: &[String]) {
    let Some(value) = values.first() else {
        return;
    };
    let algorithm_list = match key {
        "kexalgorithms" => Some(&mut options.ssh_algorithms.kex),
        "hostkeyalgorithms" => Some(&mut options.ssh_algorithms.host_key),
        "ciphers" => Some(&mut options.ssh_algorithms.cipher),
        "macs" => Some(&mut options.ssh_algorithms.mac),
        _ => None,
    };
    if let Some(algorithms) = algorithm_list {
        if algorithms.is_empty() {
            *algorithms = value.split(',').map(str::to_string).collect();
        }
        return;
    }
    match key {
        // OpenSSH keeps the first obtained value for these scalar options.
        "hostname" if options.hostname.is_none() => options.hostname = Some(value.clone()),
        "user" if options.user.is_none() => options.user = Some(value.clone()),
        "port" if options.port.is_none() => options.port = value.parse::<u16>().ok(),
        "connecttimeout" if options.connect_timeout_seconds.is_none() => {
            options.connect_timeout_seconds =
                value.parse::<u64>().ok().filter(|seconds| *seconds > 0)
        }
        "serveraliveinterval" if options.keep_alive_interval_seconds.is_none() => {
            options.keep_alive_interval_seconds =
                value.parse::<u32>().ok().filter(|seconds| *seconds > 0)
        }
        "serveralivecountmax" if options.keep_alive_count_max.is_none() => {
            options.keep_alive_count_max = value.parse::<u32>().ok().filter(|count| *count > 0)
        }
        "compression" if options.compression.is_none() => options.compression = Some(value.clone()),
        "identityfile" => options.identity_files.push(value.clone()),
        "certificatefile" => options.certificate_files.push(value.clone()),
        "identitiesonly" if options.identities_only.is_none() => {
            options.identities_only = Some(value.clone())
        }
        "gssapiauthentication" if options.gssapi_authentication.is_none() => {
            options.gssapi_authentication = Some(value.clone())
        }
        "gssapiserveridentity" if options.gssapi_server_identity.is_none() => {
            options.gssapi_server_identity = Some(value.clone())
        }
        "gssapidelegatecredentials" if options.gssapi_delegate_credentials.is_none() => {
            options.gssapi_delegate_credentials = Some(value.clone())
        }
        "identityagent" if options.identity_agent.is_none() => {
            options.identity_agent = Some(value.clone())
        }
        "forwardagent" if options.forward_agent.is_none() => {
            options.forward_agent = Some(value.clone())
        }
        "forwardx11" if options.forward_x11.is_none() => options.forward_x11 = Some(value.clone()),
        "forwardx11trusted" if options.forward_x11_trusted.is_none() => {
            options.forward_x11_trusted = Some(value.clone())
        }
        "forwardx11timeout" if options.forward_x11_timeout.is_none() => {
            options.forward_x11_timeout = Some(value.clone())
        }
        "proxyjump" if options.proxy_jump.is_none() && options.proxy_command.is_none() => {
            options.proxy_jump = Some(value.clone())
        }
        "proxycommand" if options.proxy_jump.is_none() && options.proxy_command.is_none() => {
            // Keep command words secret-bearing and structured so runtime execution never
            // needs to reinterpret the user's SSH config through a system shell.
            options.proxy_command = Some(if value.eq_ignore_ascii_case("none") {
                Vec::new()
            } else {
                values.iter().cloned().map(SecretString::new).collect()
            })
        }
        _ => {}
    }
}

fn merge_first_options(base: &mut SshHostOptions, update: &SshHostOptions) {
    // OpenSSH takes the first value. Never copy an already resolved option again.
    fn fill<T: Clone>(slot: &mut Option<T>, value: &Option<T>) {
        if slot.is_none() {
            slot.clone_from(value);
        }
    }
    fill(&mut base.hostname, &update.hostname);
    fill(&mut base.user, &update.user);
    fill(&mut base.port, &update.port);
    fill(
        &mut base.connect_timeout_seconds,
        &update.connect_timeout_seconds,
    );
    fill(
        &mut base.keep_alive_interval_seconds,
        &update.keep_alive_interval_seconds,
    );
    fill(&mut base.keep_alive_count_max, &update.keep_alive_count_max);
    fill(&mut base.compression, &update.compression);
    base.identity_files
        .extend(update.identity_files.iter().cloned());
    base.certificate_files
        .extend(update.certificate_files.iter().cloned());
    fill(&mut base.identities_only, &update.identities_only);
    fill(
        &mut base.gssapi_authentication,
        &update.gssapi_authentication,
    );
    fill(
        &mut base.gssapi_server_identity,
        &update.gssapi_server_identity,
    );
    fill(
        &mut base.gssapi_delegate_credentials,
        &update.gssapi_delegate_credentials,
    );
    fill(&mut base.identity_agent, &update.identity_agent);
    fill(&mut base.forward_agent, &update.forward_agent);
    fill(&mut base.forward_x11, &update.forward_x11);
    fill(&mut base.forward_x11_trusted, &update.forward_x11_trusted);
    fill(&mut base.forward_x11_timeout, &update.forward_x11_timeout);
    fill(&mut base.remote_command, &update.remote_command);
    for (base, update) in [
        (&mut base.ssh_algorithms.kex, &update.ssh_algorithms.kex),
        (
            &mut base.ssh_algorithms.host_key,
            &update.ssh_algorithms.host_key,
        ),
        (
            &mut base.ssh_algorithms.cipher,
            &update.ssh_algorithms.cipher,
        ),
        (&mut base.ssh_algorithms.mac, &update.ssh_algorithms.mac),
    ] {
        if base.is_empty() {
            base.clone_from(update);
        }
    }
    if base.proxy_jump.is_none() && base.proxy_command.is_none() {
        base.proxy_jump = update.proxy_jump.clone();
        base.proxy_command = update.proxy_command.clone();
    }
}

fn resolve_ssh_config_alias_from_blocks(
    alias: &str,
    blocks: &[SshHostBlock],
) -> Result<Option<SshConfigHost>> {
    let literal_alias_exists = blocks.iter().any(|block| {
        block
            .patterns
            .iter()
            .any(|pattern| !pattern.starts_with('!') && pattern.eq_ignore_ascii_case(alias))
    });
    if !literal_alias_exists {
        return Ok(None);
    }

    resolve_ssh_config_host(alias, blocks).map(Some)
}

fn resolve_ssh_config_host(alias: &str, blocks: &[SshHostBlock]) -> Result<SshConfigHost> {
    resolve_host(alias, &|name| resolve_options(name, blocks))
}

fn resolve_host(
    alias: &str,
    options_for: &dyn Fn(&str) -> SshHostOptions,
) -> Result<SshConfigHost> {
    let options = options_for(alias);
    let hostname = options
        .hostname
        .as_deref()
        .map(|value| expand_connection_tokens(value, alias, options.user.as_deref(), options.port));
    let resolved_hostname = hostname.as_deref().unwrap_or(alias);
    let identities = resolve_identities(
        &options,
        alias,
        resolved_hostname,
        options.user.as_deref(),
        options.port,
    )?;
    let gssapi_authentication = options
        .gssapi_authentication
        .as_deref()
        .map(parse_yes_no)
        .transpose()?
        .unwrap_or(false);
    let gssapi_server_identity = options
        .gssapi_server_identity
        .as_deref()
        .map(|value| expand_connection_tokens(value, alias, options.user.as_deref(), options.port));
    let gssapi_delegate_credentials = options
        .gssapi_delegate_credentials
        .as_deref()
        .map(parse_yes_no)
        .transpose()?
        .unwrap_or(false);
    let identity_agent = options
        .identity_agent
        .as_deref()
        .map(|value| {
            expand_agent_selector(
                value,
                alias,
                resolved_hostname,
                options.user.as_deref(),
                options.port,
            )
        })
        .transpose()?;
    let (agent_forwarding, agent_forwarding_socket) = resolve_forward_agent(
        options.forward_agent.as_deref(),
        alias,
        resolved_hostname,
        options.user.as_deref(),
        options.port,
    )?;
    let x11_forwarding = resolve_x11_forwarding(&options)?;
    let mut proxy_chain = Vec::new();
    let mut active_aliases = HashSet::from([alias.to_ascii_lowercase()]);
    let mut emitted_aliases = HashSet::new();
    append_proxy_jump_chain(
        alias,
        &options,
        options_for,
        &mut active_aliases,
        &mut emitted_aliases,
        &mut proxy_chain,
        0,
    )?;
    let proxy_command = options
        .proxy_command
        .as_ref()
        .filter(|words| !words.is_empty())
        .map(|words| {
            words
                .iter()
                .map(|word| {
                    SecretString::new(expand_proxy_command_tokens(
                        word.expose_secret(),
                        alias,
                        resolved_hostname,
                        options.user.as_deref(),
                        options.port,
                    ))
                })
                .collect()
        });
    let remote_command = options.remote_command.as_ref().map(|command| {
        if command.is_empty() {
            SecretString::default()
        } else {
            SecretString::new(expand_remote_command_tokens(
                command.expose_secret(),
                alias,
                resolved_hostname,
                options.user.as_deref(),
                options.port,
                options.proxy_jump.as_deref(),
            ))
        }
    });

    let compression = options
        .compression
        .as_deref()
        .map(parse_yes_no)
        .transpose()?;

    Ok(SshConfigHost {
        alias: alias.to_string(),
        hostname,
        user: options.user,
        port: options.port,
        connect_timeout_seconds: options.connect_timeout_seconds,
        keep_alive_interval_seconds: options.keep_alive_interval_seconds,
        keep_alive_count_max: options.keep_alive_count_max,
        compression,
        ssh_algorithms: options.ssh_algorithms,
        identities,
        gssapi_authentication,
        gssapi_server_identity,
        gssapi_delegate_credentials,
        identity_agent,
        agent_forwarding,
        agent_forwarding_socket,
        x11_forwarding,
        proxy_chain,
        proxy_command,
        remote_command,
        already_imported: false,
    })
}

fn resolve_x11_forwarding(options: &SshHostOptions) -> Result<ConnectionX11ForwardingOptions> {
    let enabled = options
        .forward_x11
        .as_deref()
        .map(parse_yes_no)
        .transpose()?
        .unwrap_or(false);
    let trusted = options
        .forward_x11_trusted
        .as_deref()
        .map(parse_yes_no)
        .transpose()?
        .unwrap_or(false);
    let timeout = options
        .forward_x11_timeout
        .as_deref()
        .map(parse_ssh_time_seconds)
        .transpose()?
        .unwrap_or(crate::DEFAULT_X11_UNTRUSTED_TIMEOUT_SECONDS);
    Ok(ConnectionX11ForwardingOptions {
        enabled,
        mode: if trusted {
            ConnectionX11ForwardingMode::Trusted
        } else {
            ConnectionX11ForwardingMode::Untrusted
        },
        untrusted_timeout_seconds: timeout,
    })
}

pub(crate) fn parse_yes_no(value: &str) -> Result<bool> {
    if value.eq_ignore_ascii_case("yes") {
        Ok(true)
    } else if value.eq_ignore_ascii_case("no") {
        Ok(false)
    } else {
        bail!("invalid yes/no SSH option value")
    }
}

pub(crate) fn parse_ssh_time_seconds(value: &str) -> Result<u32> {
    let value = value.trim();
    if value.is_empty() {
        bail!("empty SSH time value");
    }
    let mut total = 0u64;
    let mut digits = String::new();
    for character in value.chars() {
        if character.is_ascii_digit() {
            digits.push(character);
            continue;
        }
        let amount = digits
            .parse::<u64>()
            .map_err(|_| anyhow!("invalid SSH time value"))?;
        digits.clear();
        let multiplier = match character.to_ascii_lowercase() {
            's' => 1,
            'm' => 60,
            'h' => 60 * 60,
            'd' => 24 * 60 * 60,
            'w' => 7 * 24 * 60 * 60,
            _ => bail!("unsupported SSH time unit"),
        };
        let seconds = amount
            .checked_mul(multiplier)
            .ok_or_else(|| anyhow!("SSH time value is too large"))?;
        total = total
            .checked_add(seconds)
            .ok_or_else(|| anyhow!("SSH time value is too large"))?;
    }
    if !digits.is_empty() {
        total = total
            .checked_add(
                digits
                    .parse::<u64>()
                    .map_err(|_| anyhow!("invalid SSH time value"))?,
            )
            .ok_or_else(|| anyhow!("SSH time value is too large"))?;
    }
    u32::try_from(total).map_err(|_| anyhow!("SSH time value is too large"))
}

fn append_proxy_jump_chain(
    alias: &str,
    options: &SshHostOptions,
    options_for: &dyn Fn(&str) -> SshHostOptions,
    active_aliases: &mut HashSet<String>,
    emitted_aliases: &mut HashSet<(String, Option<String>, u16)>,
    proxy_chain: &mut Vec<SshConfigProxyHop>,
    depth: usize,
) -> Result<()> {
    let Some(proxy_jump) = options
        .proxy_jump
        .as_deref()
        .filter(|value| !value.eq_ignore_ascii_case("none"))
    else {
        return Ok(());
    };

    for jump in proxy_jump
        .split(',')
        .map(str::trim)
        .filter(|jump| !jump.is_empty())
    {
        let jump = expand_connection_tokens(jump, alias, options.user.as_deref(), options.port);
        let target = parse_proxy_jump_target(&jump)?;
        let mut jump_options = options_for(&target.host);
        if let Some(user) = &target.user {
            jump_options.user = Some(user.clone());
        }
        if let Some(port) = target.port {
            jump_options.port = Some(port);
        }
        let target_key = (
            target.host.to_ascii_lowercase(),
            jump_options.user.clone(),
            jump_options.port.unwrap_or(22),
        );
        if !active_aliases.insert(target.host.to_ascii_lowercase()) {
            bail!("recursive ProxyJump alias detected");
        }
        if depth >= MAX_PROXY_JUMP_DEPTH || proxy_chain.len() >= MAX_PROXY_JUMP_DEPTH {
            bail!("ProxyJump chain exceeds {MAX_PROXY_JUMP_DEPTH} hops");
        }
        append_proxy_jump_chain(
            &target.host,
            &jump_options,
            options_for,
            active_aliases,
            emitted_aliases,
            proxy_chain,
            depth + 1,
        )?;
        active_aliases.remove(&target.host.to_ascii_lowercase());

        // An explicit multi-hop list can name a hop that an alias has already
        // expanded. Emit each logical alias once while preserving route order.
        if !emitted_aliases.insert(target_key) {
            continue;
        }
        if proxy_chain.len() >= MAX_PROXY_JUMP_DEPTH {
            bail!("ProxyJump chain exceeds {MAX_PROXY_JUMP_DEPTH} hops");
        }
        proxy_chain.push(resolved_proxy_jump_hop(target, jump_options)?);
    }
    Ok(())
}

fn resolved_proxy_jump_hop(
    target: ProxyJumpTarget,
    jump_options: SshHostOptions,
) -> Result<SshConfigProxyHop> {
    let jump_hostname = jump_options
        .hostname
        .as_deref()
        .map(|value| {
            expand_connection_tokens(
                value,
                &target.host,
                jump_options.user.as_deref(),
                jump_options.port,
            )
        })
        .unwrap_or_else(|| target.host.clone());
    let identities = resolve_identities(
        &jump_options,
        &target.host,
        &jump_hostname,
        jump_options.user.as_deref(),
        jump_options.port,
    )?;
    let jump_gssapi_authentication = jump_options
        .gssapi_authentication
        .as_deref()
        .map(parse_yes_no)
        .transpose()?
        .unwrap_or(false);
    let jump_gssapi_server_identity = jump_options.gssapi_server_identity.as_deref().map(|value| {
        expand_connection_tokens(
            value,
            &target.host,
            jump_options.user.as_deref(),
            jump_options.port,
        )
    });
    let jump_gssapi_delegate_credentials = jump_options
        .gssapi_delegate_credentials
        .as_deref()
        .map(parse_yes_no)
        .transpose()?
        .unwrap_or(false);
    let jump_identity_agent = jump_options
        .identity_agent
        .as_deref()
        .map(|value| {
            expand_agent_selector(
                value,
                &target.host,
                &jump_hostname,
                jump_options.user.as_deref(),
                jump_options.port,
            )
        })
        .transpose()?;
    let (jump_agent_forwarding, jump_agent_forwarding_socket) = resolve_forward_agent(
        jump_options.forward_agent.as_deref(),
        &target.host,
        &jump_hostname,
        jump_options.user.as_deref(),
        jump_options.port,
    )?;
    Ok(SshConfigProxyHop {
        host: jump_hostname,
        user: target.user.or(jump_options.user),
        port: target.port.or(jump_options.port),
        identities,
        requires_proxy_command: jump_options
            .proxy_command
            .as_ref()
            .is_some_and(|words| !words.is_empty()),
        gssapi_authentication: jump_gssapi_authentication,
        gssapi_server_identity: jump_gssapi_server_identity,
        gssapi_delegate_credentials: jump_gssapi_delegate_credentials,
        identity_agent: jump_identity_agent,
        agent_forwarding: jump_agent_forwarding,
        agent_forwarding_socket: jump_agent_forwarding_socket,
        ssh_algorithms: jump_options.ssh_algorithms,
    })
}

// Literal-only blocks are indexed once for an entire listing, including its
// recursive jump lookups. Mixed and negated patterns keep the full matcher.
struct HostIndex<'a> {
    blocks: &'a [SshHostBlock],
    declared: HashSet<String>,
    literals: HashMap<String, Vec<usize>>,
    patterns: Vec<usize>,
}
impl<'a> HostIndex<'a> {
    fn new(blocks: &'a [SshHostBlock]) -> Self {
        let mut result = Self {
            blocks,
            declared: HashSet::new(),
            literals: HashMap::new(),
            patterns: Vec::new(),
        };
        for (i, block) in blocks.iter().enumerate() {
            let complex = block.patterns.is_empty()
                || block
                    .patterns
                    .iter()
                    .any(|s| s.starts_with('!') || alias_contains_pattern(s));
            if complex {
                result.patterns.push(i);
            }
            for pattern in &block.patterns {
                if pattern.starts_with('!') || alias_contains_pattern(pattern) {
                    continue;
                }
                let key = pattern.to_ascii_lowercase();
                result.declared.insert(key.clone());
                if !complex {
                    result.literals.entry(key).or_default().push(i);
                }
            }
        }
        result
    }
    fn options(&self, alias: &str) -> SshHostOptions {
        let literal = self
            .literals
            .get(&alias.to_ascii_lowercase())
            .into_iter()
            .flatten()
            .copied();
        let mut ordered = self
            .patterns
            .iter()
            .copied()
            .filter(|&i| {
                let patterns = &self.blocks[i].patterns;
                patterns.is_empty() || host_patterns_match(patterns, alias)
            })
            .chain(literal)
            .collect::<Vec<_>>();
        ordered.sort_unstable();
        ordered.dedup();
        merged_options(ordered.into_iter().map(|i| &self.blocks[i]))
    }
}
fn resolve_options(alias: &str, blocks: &[SshHostBlock]) -> SshHostOptions {
    merged_options(
        blocks.iter().filter(|block| {
            block.patterns.is_empty() || host_patterns_match(&block.patterns, alias)
        }),
    )
}

fn merged_options<'a>(blocks: impl Iterator<Item = &'a SshHostBlock>) -> SshHostOptions {
    let mut resolved = SshHostOptions::default();
    for block in blocks {
        merge_first_options(&mut resolved, &block.options);
    }
    // OpenSSH list modifiers and patterns don't map to explicit OxideTerm
    // preferences. Keep their first-value precedence without importing them as names.
    let algorithms = &mut resolved.ssh_algorithms;
    for list in [
        &mut algorithms.kex,
        &mut algorithms.host_key,
        &mut algorithms.cipher,
        &mut algorithms.mac,
    ] {
        if !list.iter().all(|name| is_literal_ssh_algorithm(name)) {
            list.clear();
        }
    }
    resolved
}

pub(crate) fn is_literal_ssh_algorithm(name: &str) -> bool {
    name.as_bytes()
        .first()
        .is_some_and(u8::is_ascii_alphanumeric)
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'@' | b'+')
        })
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ProxyJumpTarget {
    host: String,
    user: Option<String>,
    port: Option<u16>,
}

fn parse_proxy_jump_target(value: &str) -> Result<ProxyJumpTarget> {
    let (user, host_port) = value
        .rsplit_once('@')
        .map(|(user, host)| (Some(user.to_string()), host))
        .unwrap_or((None, value));
    if host_port.is_empty() {
        bail!("empty ProxyJump host");
    }

    let (host, port) = if let Some(bracketed) = host_port.strip_prefix('[') {
        let (host, suffix) = bracketed
            .split_once(']')
            .ok_or_else(|| anyhow!("invalid bracketed ProxyJump host: {value}"))?;
        let port = suffix
            .strip_prefix(':')
            .filter(|value| !value.is_empty())
            .map(str::parse::<u16>)
            .transpose()
            .with_context(|| format!("invalid ProxyJump port in {value}"))?;
        (host.to_string(), port)
    } else if host_port.matches(':').count() == 1 {
        let (host, port) = host_port.rsplit_once(':').unwrap_or((host_port, ""));
        let port = (!port.is_empty())
            .then(|| port.parse::<u16>())
            .transpose()
            .with_context(|| format!("invalid ProxyJump port in {value}"))?;
        (host.to_string(), port)
    } else {
        (host_port.to_string(), None)
    };
    if host.is_empty() {
        bail!("empty ProxyJump host");
    }
    Ok(ProxyJumpTarget { host, user, port })
}

fn expand_connection_tokens(
    value: &str,
    alias: &str,
    user: Option<&str>,
    port: Option<u16>,
) -> String {
    let mut expanded = String::with_capacity(value.len());
    let mut characters = value.chars();
    while let Some(character) = characters.next() {
        if character != '%' {
            expanded.push(character);
            continue;
        }
        match characters.next() {
            Some('%') => expanded.push('%'),
            Some('h' | 'n') => expanded.push_str(alias),
            Some('r') => expanded.push_str(user.unwrap_or_default()),
            Some('p') => expanded.push_str(&port.unwrap_or(22).to_string()),
            Some(token) => {
                expanded.push('%');
                expanded.push(token);
            }
            None => expanded.push('%'),
        }
    }
    expanded
}

fn resolve_identities(
    options: &SshHostOptions,
    alias: &str,
    host: &str,
    user: Option<&str>,
    port: Option<u16>,
) -> Result<crate::SshIdentities> {
    let expand = |paths: &[String]| -> Result<Vec<String>> {
        let mut output = Vec::new();
        for path in paths {
            anyhow::ensure!(!path.trim().is_empty(), "Invalid SSH identity file");
            let value = expand_ssh_environment_variables(path)?;
            let value = if value.contains('%') {
                expand_agent_tokens(&value, alias, host, user, port)
            } else {
                value
            };
            let value = expand_home(&value);
            anyhow::ensure!(
                !value.is_empty() && !value.chars().any(char::is_control),
                "Invalid SSH identity file"
            );
            if !output.contains(&value) {
                output.push(value);
            }
        }
        Ok(output)
    };
    Ok(crate::SshIdentities {
        files: expand(&options.identity_files)?,
        certificates: expand(&options.certificate_files)?,
        identities_only: options
            .identities_only
            .as_deref()
            .map(parse_yes_no)
            .transpose()?
            .unwrap_or(false),
        ..Default::default()
    })
}

fn expand_agent_selector(
    value: &str,
    alias: &str,
    hostname: &str,
    user: Option<&str>,
    port: Option<u16>,
) -> Result<String> {
    if value.eq_ignore_ascii_case("none")
        || value == "SSH_AUTH_SOCK"
        || is_agent_environment_selector(value)
    {
        return Ok(value.to_string());
    }
    let value = expand_ssh_environment_variables(value)?;
    Ok(expand_home(&expand_agent_tokens(
        &value, alias, hostname, user, port,
    )))
}

fn is_agent_environment_selector(value: &str) -> bool {
    if let Some(variable) = value
        .strip_prefix("${")
        .and_then(|value| value.strip_suffix('}'))
    {
        return !variable.is_empty()
            && variable
                .chars()
                .all(|character| character == '_' || character.is_ascii_alphanumeric());
    }
    value.strip_prefix('$').is_some_and(|variable| {
        !variable.is_empty()
            && variable
                .chars()
                .all(|character| character == '_' || character.is_ascii_alphanumeric())
    })
}

fn resolve_forward_agent(
    value: Option<&str>,
    alias: &str,
    hostname: &str,
    user: Option<&str>,
    port: Option<u16>,
) -> Result<(bool, Option<String>)> {
    match value {
        Some(value) if value.eq_ignore_ascii_case("yes") => Ok((true, None)),
        Some(value) if value.eq_ignore_ascii_case("no") => Ok((false, None)),
        Some(value) => Ok((
            true,
            Some(expand_agent_selector(value, alias, hostname, user, port)?),
        )),
        None => Ok((false, None)),
    }
}

fn expand_agent_tokens(
    value: &str,
    alias: &str,
    hostname: &str,
    remote_user: Option<&str>,
    port: Option<u16>,
) -> String {
    let home = dirs::home_dir().unwrap_or_default();
    let local_user = whoami::username();
    #[cfg(unix)]
    let local_uid = {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(&home)
            .map(|metadata| metadata.uid().to_string())
            .unwrap_or_default()
    };
    #[cfg(not(unix))]
    let local_uid = String::new();

    let mut expanded = String::with_capacity(value.len());
    let mut characters = value.chars();
    while let Some(character) = characters.next() {
        if character != '%' {
            expanded.push(character);
            continue;
        }
        match characters.next() {
            Some('%') => expanded.push('%'),
            Some('d') => expanded.push_str(&home.to_string_lossy()),
            Some('h') => expanded.push_str(hostname),
            Some('i') => expanded.push_str(&local_uid),
            Some('n') => expanded.push_str(alias),
            Some('p') => expanded.push_str(&port.unwrap_or(22).to_string()),
            Some('r') => expanded.push_str(remote_user.unwrap_or(&local_user)),
            Some('u') => expanded.push_str(&local_user),
            Some(token) => {
                expanded.push('%');
                expanded.push(token);
            }
            None => expanded.push('%'),
        }
    }
    expanded
}

fn expand_ssh_environment_variables(value: &str) -> Result<String> {
    let mut expanded = String::with_capacity(value.len());
    let mut remaining = value;
    while let Some(start) = remaining.find("${") {
        expanded.push_str(&remaining[..start]);
        let variable_start = start + 2;
        let Some(variable_end) = remaining[variable_start..].find('}') else {
            bail!("unterminated environment variable in SSH agent selector");
        };
        let variable_end = variable_start + variable_end;
        let variable = &remaining[variable_start..variable_end];
        let value = std::env::var(variable)
            .with_context(|| format!("environment variable {variable} is not set"))?;
        expanded.push_str(&value);
        remaining = &remaining[variable_end + 1..];
    }
    expanded.push_str(remaining);
    Ok(expanded)
}

fn expand_proxy_command_tokens(
    value: &str,
    alias: &str,
    hostname: &str,
    user: Option<&str>,
    port: Option<u16>,
) -> String {
    let mut expanded = String::with_capacity(value.len());
    let mut characters = value.chars();
    while let Some(character) = characters.next() {
        if character != '%' {
            expanded.push(character);
            continue;
        }
        match characters.next() {
            Some('%') => expanded.push('%'),
            Some('h') => expanded.push_str(hostname),
            Some('n') => expanded.push_str(alias),
            Some('r') => expanded.push_str(user.unwrap_or_default()),
            Some('p') => expanded.push_str(&port.unwrap_or(22).to_string()),
            Some(token) => {
                expanded.push('%');
                expanded.push(token);
            }
            None => expanded.push('%'),
        }
    }
    expanded
}

fn expand_remote_command_tokens(
    value: &str,
    alias: &str,
    hostname: &str,
    remote_user: Option<&str>,
    port: Option<u16>,
    proxy_jump: Option<&str>,
) -> String {
    let home = dirs::home_dir().unwrap_or_default();
    let local_user = whoami::username();
    let local_hostname = whoami::fallible::hostname().unwrap_or_default();
    let short_local_hostname = local_hostname
        .split_once('.')
        .map(|(name, _)| name)
        .unwrap_or(&local_hostname);
    #[cfg(unix)]
    let local_uid = {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(&home)
            .map(|metadata| metadata.uid().to_string())
            .unwrap_or_default()
    };
    #[cfg(not(unix))]
    let local_uid = String::new();

    let mut expanded = String::with_capacity(value.len());
    let mut characters = value.chars();
    while let Some(character) = characters.next() {
        if character != '%' {
            expanded.push(character);
            continue;
        }
        match characters.next() {
            Some('%') => expanded.push('%'),
            Some('d') => expanded.push_str(&home.to_string_lossy()),
            Some('h') => expanded.push_str(hostname),
            Some('i') => expanded.push_str(&local_uid),
            Some('j') => expanded.push_str(proxy_jump.unwrap_or_default()),
            Some('k' | 'n') => expanded.push_str(alias),
            Some('L') => expanded.push_str(short_local_hostname),
            Some('l') => expanded.push_str(&local_hostname),
            Some('p') => expanded.push_str(&port.unwrap_or(22).to_string()),
            Some('r') => expanded.push_str(remote_user.unwrap_or_default()),
            Some('u') => expanded.push_str(&local_user),
            Some(token) => {
                expanded.push('%');
                expanded.push(token);
            }
            None => expanded.push('%'),
        }
    }
    expanded
}

fn remote_command_value(line: &str) -> Option<&str> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let keyword_end = line
        .find(|character: char| character.is_whitespace() || character == '=')
        .unwrap_or(line.len());
    if !line[..keyword_end].eq_ignore_ascii_case("remotecommand") {
        return None;
    }
    let value = line[keyword_end..].trim_start();
    let value = value.strip_prefix('=').unwrap_or(value).trim();
    (!value.is_empty()).then_some(value)
}

fn expand_include_path(base_dir: &Path, pattern: &str) -> Vec<PathBuf> {
    let pattern = expand_home(pattern);
    let path = PathBuf::from(&pattern);
    let path = if path.is_absolute() {
        path
    } else {
        base_dir.join(path)
    };
    let Some(file_name) = path.file_name().and_then(|name| name.to_str()) else {
        return Vec::new();
    };
    if !file_name.contains('*') {
        return path.exists().then_some(path).into_iter().collect();
    }
    let Some(parent) = path.parent() else {
        return Vec::new();
    };
    let prefix = file_name.split('*').next().unwrap_or_default();
    let suffix = file_name.rsplit('*').next().unwrap_or_default();
    let mut paths = fs::read_dir(parent)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .filter(|candidate| {
            candidate
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(prefix) && name.ends_with(suffix))
        })
        .collect::<Vec<_>>();
    paths.sort();
    paths
}

fn expand_home(value: &str) -> String {
    expand_home_path(value)
}

fn alias_contains_pattern(alias: &str) -> bool {
    alias.contains('*') || alias.contains('?')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portable_config_selection_reads_user_hosts_until_a_portable_config_exists() {
        let root = tempfile::tempdir().unwrap();
        let user_dir = root.path().join("profile/.ssh");
        let portable_dir = root.path().join("data/.ssh");
        fs::create_dir_all(&user_dir).unwrap();
        fs::write(
            user_dir.join("config"),
            "Host personal\n HostName personal.example\n",
        )
        .unwrap();
        let selected = ssh_config_path_in_dirs(portable_dir.clone(), user_dir.clone());
        assert_eq!(selected, user_dir.join("config"));
        let hosts = list_ssh_config_hosts_from_path(&selected, &HashSet::new()).unwrap();
        assert_eq!(
            hosts
                .iter()
                .map(|host| host.alias.as_str())
                .collect::<Vec<_>>(),
            ["personal"]
        );

        fs::create_dir_all(&portable_dir).unwrap();
        assert_eq!(
            ssh_config_path_in_dirs(portable_dir.clone(), user_dir.clone()),
            selected
        );
        fs::write(
            portable_dir.join("config"),
            "Host travel\n HostName travel.example\n",
        )
        .unwrap();
        let selected = ssh_config_path_in_dirs(portable_dir.clone(), user_dir.clone());
        assert_eq!(selected, portable_dir.join("config"));
        let hosts = list_ssh_config_hosts_from_path(&selected, &HashSet::new()).unwrap();
        assert_eq!(
            hosts
                .iter()
                .map(|host| host.alias.as_str())
                .collect::<Vec<_>>(),
            ["travel"]
        );

        fs::write(&selected, "").unwrap();
        assert_eq!(
            ssh_config_path_in_dirs(portable_dir, user_dir.clone()),
            selected
        );
        assert!(
            list_ssh_config_hosts_from_path(&selected, &HashSet::new())
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            ssh_config_path_in_dirs(user_dir.clone(), user_dir.clone()),
            user_dir.join("config")
        );
    }

    fn block(patterns: &[&str], options: SshHostOptions) -> SshHostBlock {
        SshHostBlock {
            patterns: patterns
                .iter()
                .map(|pattern| (*pattern).to_string())
                .collect(),
            options,
        }
    }

    #[test]
    fn ssh_words_keep_quoted_values() {
        assert_eq!(
            split_ssh_words(strip_comment("HostName \"dev box\" # comment")),
            vec!["HostName", "dev box"]
        );
        assert_eq!(
            split_ssh_words(r"IdentityFile C:\Users\alice\.ssh\id_ed25519"),
            vec!["IdentityFile", r"C:\Users\alice\.ssh\id_ed25519"]
        );
        assert_eq!(
            split_ssh_words(r"IdentityFile C:\Users\alice\My\ Key"),
            vec!["IdentityFile", r"C:\Users\alice\My Key"]
        );
    }

    #[test]
    fn file_parser_preserves_mixed_syntax_auth_policy_and_remote_command() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config");
        fs::write(
            &path,
            concat!(
                "Host=production\n",
                "HostName=prod.example.com\n",
                "Port=2200\n",
                "ConnectTimeout=120\n",
                "ServerAliveInterval=45\n",
                "ServerAliveCountMax=5\n",
                "Compression yes\n",
                "  User deploy\n",
                " IdentityFile = \"%n %h %p %r.pub\"\n",
                " IdentitiesOnly=yes\n",
                "  GSSAPIAuthentication yes\n",
                "  GSSAPIServerIdentity host/service.example.com@EXAMPLE.COM\n",
                "  GSSAPIDelegateCredentials yes\n",
                "  RemoteCommand printf '\"%h\" %n %p %r %% # preserved'\n",
                "Host *\n",
                " IdentityFile extra=key\n",
                " IdentitiesOnly no\n",
                "  ServerAliveInterval 90\n",
                "  ServerAliveCountMax 9\n",
                "  Compression no\n",
                "  RemoteCommand echo ignored\n",
            ),
        )
        .unwrap();

        let blocks = parse_ssh_config_file(&path).unwrap();
        let host = resolve_ssh_config_alias_from_blocks("production", &blocks)
            .unwrap()
            .unwrap();
        assert_eq!(host.hostname.as_deref(), Some("prod.example.com"));
        assert_eq!(host.port, Some(2200));
        assert_eq!(host.connect_timeout_seconds, Some(120));
        assert_eq!(host.keep_alive_interval_seconds, Some(45));
        assert_eq!(host.keep_alive_count_max, Some(5));
        assert_eq!(host.compression, Some(true));
        assert_eq!(
            host.identities.files,
            ["production prod.example.com 2200 deploy.pub", "extra=key"]
        );
        assert!(host.identities.identities_only);
        let saved = crate::saved_connection_from_ssh_host(host.clone()).unwrap();
        assert!(matches!(
            saved.auth.conventional_fallback(),
            crate::SavedAuth::Agent
        ));
        assert_eq!(saved.options.effective_keep_alive_interval_seconds(), 45);
        assert_eq!(saved.options.effective_keep_alive_count_max(), 5);
        assert!(saved.options.compression);
        assert_eq!(
            saved.options.effective_ssh_algorithms().compression,
            vec!["zlib@openssh.com", "zlib", "none"]
        );
        assert!(host.gssapi_authentication);
        assert_eq!(
            host.gssapi_server_identity.as_deref(),
            Some("host/service.example.com@EXAMPLE.COM")
        );
        assert!(host.gssapi_delegate_credentials);
        assert_eq!(
            host.remote_command
                .as_ref()
                .map(SecretString::expose_secret),
            Some("printf '\"prod.example.com\" production 2200 deploy % # preserved'")
        );
    }

    #[test]
    fn x11_host_options_preserve_safe_defaults_and_openssh_timeout_semantics() {
        for (enabled, trusted, timeout, expected) in [
            (
                Some("yes"),
                Some("yes"),
                Some("1h30m"),
                Some(ConnectionX11ForwardingOptions {
                    enabled: true,
                    mode: ConnectionX11ForwardingMode::Trusted,
                    untrusted_timeout_seconds: 5400,
                }),
            ),
            (
                None,
                None,
                None,
                Some(ConnectionX11ForwardingOptions {
                    enabled: false,
                    mode: ConnectionX11ForwardingMode::Untrusted,
                    untrusted_timeout_seconds: crate::DEFAULT_X11_UNTRUSTED_TIMEOUT_SECONDS,
                }),
            ),
            (
                Some("yes"),
                None,
                Some("0"),
                Some(ConnectionX11ForwardingOptions {
                    enabled: true,
                    mode: ConnectionX11ForwardingMode::Untrusted,
                    untrusted_timeout_seconds: 0,
                }),
            ),
            (Some("yes"), None, Some("18446744073709551615w"), None),
        ] {
            let options = SshHostOptions {
                forward_x11: enabled.map(str::to_string),
                forward_x11_trusted: trusted.map(str::to_string),
                forward_x11_timeout: timeout.map(str::to_string),
                ..SshHostOptions::default()
            };
            let result =
                resolve_ssh_config_host("workstation", &[block(&["workstation"], options)]);
            match expected {
                Some(expected) => assert_eq!(
                    result.unwrap().x11_forwarding,
                    expected,
                    "timeout {timeout:?}"
                ),
                None => assert!(result.is_err(), "overflowing timeout must reject the host"),
            }
        }
    }

    #[test]
    fn proxy_command_is_tokenized_before_connection_values_are_expanded() {
        let blocks = vec![block(
            &["edge"],
            SshHostOptions {
                hostname: Some("target host.example.com".to_string()),
                user: Some("operator".to_string()),
                port: Some(2200),
                proxy_command: Some(vec![
                    SecretString::new("cloudflared"),
                    SecretString::new("access"),
                    SecretString::new("ssh"),
                    SecretString::new("--hostname"),
                    SecretString::new("%h"),
                    SecretString::new("--original=%n"),
                ]),
                ..SshHostOptions::default()
            },
        )];

        let host = resolve_ssh_config_host("edge", &blocks).unwrap();
        let words = host
            .proxy_command
            .unwrap()
            .into_iter()
            .map(|word| word.expose_secret().to_string())
            .collect::<Vec<_>>();

        assert_eq!(
            words,
            [
                "cloudflared",
                "access",
                "ssh",
                "--hostname",
                "target host.example.com",
                "--original=edge",
            ]
        );
    }

    #[test]
    fn first_proxy_route_option_wins_between_jump_and_command() {
        let blocks = vec![
            block(
                &["edge"],
                SshHostOptions {
                    proxy_jump: Some("gateway".to_string()),
                    ..SshHostOptions::default()
                },
            ),
            block(
                &["*"],
                SshHostOptions {
                    proxy_command: Some(vec![SecretString::new("nc")]),
                    ..SshHostOptions::default()
                },
            ),
        ];

        let options = resolve_options("edge", &blocks);

        assert_eq!(options.proxy_jump.as_deref(), Some("gateway"));
        assert!(options.proxy_command.is_none());
    }

    #[test]
    fn proxy_command_none_disables_later_proxy_routes_without_creating_a_command() {
        let mut options = SshHostOptions::default();
        apply_option(&mut options, "proxycommand", &["none".to_string()]);
        apply_option(&mut options, "proxyjump", &["gateway".to_string()]);
        let host = resolve_ssh_config_host("edge", &[block(&["edge"], options)]).unwrap();

        assert!(host.proxy_command.is_none());
        assert!(host.proxy_chain.is_empty());
    }

    #[test]
    fn resolved_alias_import_skips_duplicates_and_writes_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        let config = dir.path().join("config");
        fs::write(&config,"Host production\n HostName prod.example.com\n User operator\n IdentityFile private\n ProxyJump admin@jump:2222\nHost jump\n IdentityFile %r-%p\nHost invalid\n IdentitiesOnly perhaps\n").unwrap();
        let mut store = ConnectionStore::load(&path).unwrap();
        let selected = [
            "production".to_owned(),
            "PRODUCTION".to_owned(),
            "invalid".to_owned(),
        ];
        let result = import_hosts_from_path(&mut store, &config, Some(&selected), true).unwrap();
        assert_eq!(result.imported, ["production"]);
        assert_eq!(result.skipped, ["PRODUCTION"]);
        assert_eq!(result.errors[0].alias, "invalid");
        let again =
            import_hosts_from_path(&mut store, &config, Some(&selected[..1]), false).unwrap();
        assert_eq!(again.skipped, ["production"]);
        let store = ConnectionStore::load(&path).unwrap();
        let row = &store.connections()[0];
        assert!(matches!(row.auth, crate::SavedAuth::Agent));
        assert!(matches!(row.proxy_chain[0].auth, crate::SavedAuth::Agent));
        assert_eq!(
            row.options.ssh_config_auth.as_ref().unwrap().hops[0]
                .identities
                .files,
            ["admin-2222"]
        );
        assert_eq!(store.connections().len(), 1);
        assert_eq!(store.connections()[0].host, "prod.example.com");
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn effective_options_use_first_matching_value_and_wildcard_defaults() {
        let blocks = vec![
            block(
                &["production-*"],
                SshHostOptions {
                    user: Some("deployer".to_string()),
                    port: Some(2200),
                    ..SshHostOptions::default()
                },
            ),
            block(
                &["*", "!production-admin"],
                SshHostOptions {
                    user: Some("fallback".to_string()),
                    identity_files: vec!["~/.ssh/id_default".to_string()],
                    ..SshHostOptions::default()
                },
            ),
            block(
                &["production-db"],
                SshHostOptions {
                    user: Some("late-value".to_string()),
                    port: Some(22),
                    ..SshHostOptions::default()
                },
            ),
        ];

        let resolved = resolve_options("production-db", &blocks);

        assert_eq!(resolved.user.as_deref(), Some("deployer"));
        assert_eq!(resolved.port, Some(2200));
        assert_eq!(resolved.identity_files, ["~/.ssh/id_default"]);
        assert!(!host_patterns_match(
            &["*".to_string(), "!production-admin".to_string()],
            "production-admin"
        ));
    }

    #[test]
    fn agent_options_keep_first_value_and_expand_connection_tokens() {
        let blocks = vec![
            block(
                &["production"],
                SshHostOptions {
                    hostname: Some("prod.example.com".to_string()),
                    user: Some("deployer".to_string()),
                    port: Some(2200),
                    identity_agent: Some("~/.ssh/agents/%n-%h-%r-%p.sock".to_string()),
                    forward_agent: Some("$FORWARDING_AGENT".to_string()),
                    ..SshHostOptions::default()
                },
            ),
            block(
                &["*"],
                SshHostOptions {
                    identity_agent: Some("none".to_string()),
                    forward_agent: Some("no".to_string()),
                    ..SshHostOptions::default()
                },
            ),
        ];

        let host = resolve_ssh_config_host("production", &blocks).unwrap();
        let expected_agent = dirs::home_dir()
            .unwrap()
            .join(".ssh/agents/production-prod.example.com-deployer-2200.sock");

        assert_eq!(host.identity_agent.as_deref(), expected_agent.to_str());
        assert!(host.agent_forwarding);
        assert_eq!(
            host.agent_forwarding_socket.as_deref(),
            Some("$FORWARDING_AGENT")
        );
    }

    #[test]
    fn identity_agent_none_and_forward_agent_no_remain_disabled() {
        let host = resolve_ssh_config_host(
            "disabled",
            &[block(
                &["disabled"],
                SshHostOptions {
                    identity_agent: Some("none".to_string()),
                    forward_agent: Some("no".to_string()),
                    ..SshHostOptions::default()
                },
            )],
        )
        .unwrap();

        assert_eq!(host.identity_agent.as_deref(), Some("none"));
        assert!(!host.agent_forwarding);
        assert!(host.agent_forwarding_socket.is_none());
    }

    #[test]
    fn proxy_jump_preserves_its_own_agent_options() {
        let blocks = vec![
            block(
                &["production"],
                SshHostOptions {
                    proxy_jump: Some("gateway".to_string()),
                    ..SshHostOptions::default()
                },
            ),
            block(
                &["gateway"],
                SshHostOptions {
                    hostname: Some("gateway.example.com".to_string()),
                    identity_agent: Some("SSH_AUTH_SOCK".to_string()),
                    forward_agent: Some("yes".to_string()),
                    ..SshHostOptions::default()
                },
            ),
        ];

        let host = resolve_ssh_config_host("production", &blocks).unwrap();

        assert_eq!(host.proxy_chain.len(), 1);
        assert_eq!(
            host.proxy_chain[0].identity_agent.as_deref(),
            Some("SSH_AUTH_SOCK")
        );
        assert!(host.proxy_chain[0].agent_forwarding);
    }

    #[test]
    fn proxy_jump_target_supports_user_port_and_ipv6() {
        assert_eq!(
            parse_proxy_jump_target("ops@jump.example.com:2200").unwrap(),
            ProxyJumpTarget {
                host: "jump.example.com".to_string(),
                user: Some("ops".to_string()),
                port: Some(2200),
            }
        );
        assert_eq!(
            parse_proxy_jump_target("[2001:db8::1]:2222").unwrap(),
            ProxyJumpTarget {
                host: "2001:db8::1".to_string(),
                user: None,
                port: Some(2222),
            }
        );
    }

    #[test]
    fn proxy_jump_aliases_expand_recursively_into_route_order() {
        let blocks = vec![
            block(
                &["production"],
                SshHostOptions {
                    proxy_jump: Some("edge".to_string()),
                    ..SshHostOptions::default()
                },
            ),
            block(
                &["edge"],
                SshHostOptions {
                    hostname: Some("edge.example.com".to_string()),
                    user: Some("edge-user".to_string()),
                    proxy_jump: Some("gateway".to_string()),
                    ..SshHostOptions::default()
                },
            ),
            block(
                &["gateway"],
                SshHostOptions {
                    hostname: Some("gateway.example.com".to_string()),
                    user: Some("gateway-user".to_string()),
                    ..SshHostOptions::default()
                },
            ),
        ];

        let host = resolve_ssh_config_host("production", &blocks).unwrap();

        assert_eq!(host.proxy_chain.len(), 2);
        assert_eq!(host.proxy_chain[0].host, "gateway.example.com");
        assert_eq!(host.proxy_chain[1].host, "edge.example.com");
    }

    #[test]
    fn recursive_proxy_jump_aliases_are_rejected() {
        let blocks = vec![
            block(
                &["production"],
                SshHostOptions {
                    proxy_jump: Some("edge".to_string()),
                    ..SshHostOptions::default()
                },
            ),
            block(
                &["edge"],
                SshHostOptions {
                    proxy_jump: Some("production".to_string()),
                    ..SshHostOptions::default()
                },
            ),
        ];

        let error = resolve_ssh_config_host("production", &blocks).unwrap_err();

        assert!(error.to_string().contains("recursive ProxyJump"));
    }

    #[test]
    fn include_is_parsed_in_the_active_host_context() {
        let directory = std::env::temp_dir().join(format!(
            "oxideterm-ssh-config-include-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("included.conf"), "Port 2201\n").unwrap();
        fs::write(
            directory.join("config"),
            "Host production\n  User deployer\n  Include included.conf\n  HostName prod.example.com\n",
        )
        .unwrap();

        let blocks = parse_ssh_config_file(&directory.join("config")).unwrap();
        let host = resolve_ssh_config_alias_from_blocks("production", &blocks)
            .unwrap()
            .unwrap();

        assert_eq!(host.hostname.as_deref(), Some("prod.example.com"));
        assert_eq!(host.user.as_deref(), Some("deployer"));
        assert_eq!(host.port, Some(2201));

        let mut listing = SshConfigListing::default();
        let path = directory.join("config");
        let rows = listing.load_path(&path, &HashSet::new()).unwrap();
        assert_eq!(rows[0].port, Some(2201));
        fs::write(
            directory.join("included.conf"),
            "Port 2202\nRemoteCommand private-input\n",
        )
        .unwrap();
        let rows = listing
            .load_path(&path, &HashSet::from(["PRODUCTION".into()]))
            .unwrap();
        assert_eq!(rows[0].port, Some(2202));
        assert!(rows[0].already_imported);
        assert!(rows[0].remote_command.is_none());
        let _ = fs::remove_dir_all(directory);
    }
}
