fn arch_to_target(arch: &str) -> Result<&'static str, AgentError> {
    match arch {
        "x86_64" | "amd64" => Ok("x86_64-linux-musl"),
        "aarch64" | "arm64" => Ok("aarch64-linux-musl"),
        other => Err(AgentError::UnsupportedArch(other.to_string())),
    }
}

async fn probe_remote_install(
    handle: &SshConnectionHandle,
    remote_path: &str,
) -> RemoteAgentInstallState {
    let command = format!(
        "{} --version 2>/dev/null || echo 'NOT_FOUND'",
        shell_path_arg(remote_path)
    );
    match handle
        .run_command(&command, Duration::from_secs(5), 2048)
        .await
    {
        Ok(output) => parse_remote_version_output(output.trim()),
        Err(_) => RemoteAgentInstallState::Missing,
    }
}

fn parse_remote_version_output(output: &str) -> RemoteAgentInstallState {
    let trimmed = output.trim();
    if trimmed.is_empty() || trimmed.contains("NOT_FOUND") {
        return RemoteAgentInstallState::Missing;
    }

    let mut parts = trimmed.split_whitespace();
    let _binary_name = parts.next();
    let version = parts.next().unwrap_or(trimmed).to_string();
    let mut compatibility_version = LEGACY_AGENT_COMPATIBILITY_VERSION;
    let mut saw_compat_marker = false;
    while let Some(part) = parts.next() {
        if part == "compat" {
            saw_compat_marker = true;
            compatibility_version = parts
                .next()
                .and_then(|raw| raw.parse::<u32>().ok())
                .unwrap_or(INVALID_AGENT_COMPATIBILITY_VERSION);
            break;
        }
    }
    if !saw_compat_marker {
        compatibility_version = LEGACY_AGENT_COMPATIBILITY_VERSION;
    }

    if compatibility_version == CURRENT_AGENT_COMPATIBILITY_VERSION {
        RemoteAgentInstallState::Current
    } else {
        RemoteAgentInstallState::Incompatible(RemoteAgentVersionInfo {
            version,
            compatibility_version,
        })
    }
}

const ENCODED_AGENT_SUFFIX: &str = ".b64";
const ELF_MAGIC: &[u8; 4] = b"\x7fELF";

/// Verified remote-agent binary contributed by an enabled `manifest-only` plugin.
///
/// The host never executes this binary locally; it is only hashed, validated as
/// a Linux ELF executable, and uploaded to the remote SSH target on demand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginRemoteAgentBinary {
    pub plugin_id: String,
    pub target: String,
    pub compatibility_version: u32,
    pub path: PathBuf,
    pub sha256: String,
}

#[derive(Debug, Clone)]
struct ResolvedAgentBinary {
    path: PathBuf,
    expected_sha256: Option<String>,
}

static PLUGIN_REMOTE_AGENTS: LazyLock<StdRwLock<Vec<PluginRemoteAgentBinary>>> =
    LazyLock::new(|| StdRwLock::new(Vec::new()));

/// Replace the active set of plugin-provided remote agent binaries.
pub fn set_plugin_remote_agents(binaries: Vec<PluginRemoteAgentBinary>) {
    let mut guard = PLUGIN_REMOTE_AGENTS
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    *guard = binaries;
}

pub fn has_plugin_remote_agents() -> bool {
    let guard = PLUGIN_REMOTE_AGENTS
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    !guard.is_empty()
}

fn resolve_agent_binary(target: &str) -> Result<ResolvedAgentBinary, AgentError> {
    let file_name = format!("oxideterm-agent-{target}");
    if let Some(dir) = std::env::var_os("OXIDETERM_AGENT_DIR")
        && let Ok(path) = resolve_agent_binary_in_dirs(&file_name, [PathBuf::from(dir)])
    {
        return Ok(ResolvedAgentBinary {
            path,
            expected_sha256: None,
        });
    }

    if let Some(plugin_binary) = resolve_plugin_remote_agent_binary(target) {
        return Ok(plugin_binary);
    }

    if let Ok(path) = resolve_agent_binary_in_dirs(&file_name, fallback_agent_resource_dirs()) {
        return Ok(ResolvedAgentBinary {
            path,
            expected_sha256: None,
        });
    }

    Err(AgentError::BinaryNotFound(format!(
        "agents/{file_name}; install the OxideTerm Remote Agent plugin, or set OXIDETERM_AGENT_DIR"
    )))
}

fn resolve_plugin_remote_agent_binary(target: &str) -> Option<ResolvedAgentBinary> {
    let guard = PLUGIN_REMOTE_AGENTS
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    guard.iter().find_map(|entry| {
        if entry.target == target
            && entry.compatibility_version == CURRENT_AGENT_COMPATIBILITY_VERSION
            && entry.path.is_file()
        {
            Some(ResolvedAgentBinary {
                path: entry.path.clone(),
                expected_sha256: Some(entry.sha256.clone()),
            })
        } else {
            None
        }
    })
}

fn resolve_agent_binary_in_dirs(
    file_name: &str,
    dirs: impl IntoIterator<Item = PathBuf>,
) -> Result<PathBuf, AgentError> {
    for dir in dirs {
        let candidate = dir.join(file_name);
        if candidate.exists() {
            return Ok(candidate);
        }
        let encoded_candidate = dir.join(format!("{file_name}{ENCODED_AGENT_SUFFIX}"));
        if encoded_candidate.exists() {
            return Ok(encoded_candidate);
        }
    }
    Err(AgentError::BinaryNotFound(format!(
        "agents/{file_name}; install the OxideTerm Remote Agent plugin, or set OXIDETERM_AGENT_DIR"
    )))
}

fn fallback_agent_resource_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        // Legacy app-bundle and developer fallback locations when no plugin
        // provides the remote-agent binary.
        dirs.push(exe_dir.join("../Resources/agents"));
        dirs.push(exe_dir.join("resources/agents"));
        dirs.push(exe_dir.join("agents"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("crates/app/oxideterm-gpui-app/resources/agents"));
        dirs.push(cwd.join("tauri版本代码/src-tauri/agents"));
    }
    dirs
}

async fn upload_agent(
    handle: &SshConnectionHandle,
    router: &NodeRouter,
    node_id: &NodeId,
    remote_path: &str,
    binary: &ResolvedAgentBinary,
) -> Result<(), AgentError> {
    let remote_dir = remote_path
        .rsplit_once('/')
        .map(|(dir, _)| dir)
        .ok_or_else(|| AgentError::Ssh(format!("Invalid remote agent path: {remote_path}")))?;
    handle
        .run_command(
            &format!("mkdir -p -- {}", shell_path_arg(remote_dir)),
            Duration::from_secs(30),
            2048,
        )
        .await
        .map_err(|error| AgentError::ExecFailed(error.to_string()))?;

    let sftp = router.acquire_sftp(node_id).await?;
    let sftp = sftp.lock().await;
    let payload = read_agent_binary_payload(binary).await?;
    sftp.write_content(remote_path, &payload)
        .await
        .map_err(|error| AgentError::Upload(error.to_string()))?;
    handle
        .run_command(
            &format!("chmod +x -- {}", shell_path_arg(remote_path)),
            Duration::from_secs(30),
            2048,
        )
        .await
        .map_err(|error| AgentError::ExecFailed(error.to_string()))?;
    Ok(())
}

async fn read_agent_binary_payload(binary: &ResolvedAgentBinary) -> Result<Vec<u8>, AgentError> {
    let payload = read_agent_binary_payload_from_path(&binary.path).await?;
    if let Some(expected_sha256) = &binary.expected_sha256 {
        if !payload.starts_with(ELF_MAGIC) {
            return Err(AgentError::LocalIo(format!(
                "remote agent plugin binary is not a valid Linux ELF executable: {}",
                binary.path.display()
            )));
        }
        let actual_sha256 = sha256_hex(&payload);
        if !actual_sha256.eq_ignore_ascii_case(expected_sha256) {
            return Err(AgentError::LocalIo(format!(
                "remote agent plugin binary checksum mismatch for {}",
                binary.path.display()
            )));
        }
    }
    Ok(payload)
}

async fn read_agent_binary_payload_from_path(binary_path: &PathBuf) -> Result<Vec<u8>, AgentError> {
    let payload = tokio::fs::read(binary_path)
        .await
        .map_err(|error| AgentError::LocalIo(error.to_string()))?;
    if binary_path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.ends_with(ENCODED_AGENT_SUFFIX))
    {
        // Legacy AppImages stored remote agents as base64 text so appimagetool
        // would not reject foreign-architecture ELF files.
        let encoded = String::from_utf8(payload)
            .map_err(|error| AgentError::LocalIo(format!("decode bundled agent text: {error}")))?;
        return base64::engine::general_purpose::STANDARD
            .decode(encoded.trim())
            .map_err(|error| {
                AgentError::LocalIo(format!("decode bundled agent payload: {error}"))
            });
    }
    Ok(payload)
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(bytes);
    let mut output = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = std::fmt::Write::write_fmt(&mut output, format_args!("{byte:02x}"));
    }
    output
}

fn shell_single_quote(value: &str) -> String {
    value.replace('\'', "'\\''")
}

fn shell_path_arg(value: &str) -> String {
    if value == "~" {
        "~".to_string()
    } else if let Some(rest) = value.strip_prefix("~/") {
        if rest.is_empty() {
            "~".to_string()
        } else {
            // Preserve Tauri's HOME expansion for the fixed remote-agent path,
            // but quote the suffix so a future path change cannot inject shell
            // syntax into install/probe/chmod commands.
            format!("~/'{}'", shell_single_quote(rest))
        }
    } else {
        format!("'{}'", shell_single_quote(value))
    }
}

async fn handshake_agent(transport: &AgentTransport) -> Result<SysInfoResult, AgentError> {
    transport
        .call_with_timeout("sys/ping", serde_json::json!({}), 10)
        .await
        .map_err(|error| AgentError::Handshake(format!("Ping failed: {error}")))?;
    let info_value = transport
        .call_with_timeout("sys/info", serde_json::json!({}), 10)
        .await
        .map_err(|error| AgentError::Handshake(format!("sys/info failed: {error}")))?;
    let info: SysInfoResult = serde_json::from_value(info_value)
        .map_err(|error| AgentError::Handshake(format!("Invalid sys/info response: {error}")))?;
    if info.compatibility_version != CURRENT_AGENT_COMPATIBILITY_VERSION {
        return Err(AgentError::Handshake(format!(
            "Agent compatibility mismatch: got {}, expected {}",
            info.compatibility_version, CURRENT_AGENT_COMPATIBILITY_VERSION
        )));
    }
    Ok(info)
}
