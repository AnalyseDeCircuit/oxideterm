#[cfg(windows)]
const MCP_STDIO_CREATE_NO_WINDOW: u32 = 0x08000000;

struct McpStdioRequestGuard {
    process: Arc<McpProcess>,
    request_id: u64,
    framing: McpStdioFraming,
    notify_server: bool,
    armed: bool,
}

struct McpPendingStdioRequest {
    request_id: u64,
    server_id: String,
    receiver: oneshot::Receiver<Result<Value, McpError>>,
    cancellation: McpStdioRequestGuard,
}

impl McpPendingStdioRequest {
    async fn wait(mut self) -> Result<Value, McpError> {
        let result = self.receiver.await;
        self.cancellation.disarm();
        result.unwrap_or_else(|_| {
            Err(McpError::Message(format!(
                "MCP server {} connection lost",
                self.server_id
            )))
        })
    }
}

impl McpStdioRequestGuard {
    fn new(
        process: Arc<McpProcess>,
        request_id: u64,
        framing: McpStdioFraming,
        notify_server: bool,
    ) -> Self {
        Self {
            process,
            request_id,
            framing,
            notify_server,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for McpStdioRequestGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let process = self.process.clone();
        let request_id = self.request_id;
        let framing = self.framing;
        let notify_server = self.notify_server;
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                // Only notify the server if this request was still pending when
                // its caller stopped waiting for the result.
                if process.pending.lock().await.remove(&request_id).is_none() {
                    return;
                }
                if !notify_server {
                    return;
                }
                let notification = serde_json::json!({
                    "jsonrpc": "2.0",
                    "method": "notifications/cancelled",
                    "params": {
                        "requestId": request_id,
                        "reason": "OxideTerm stopped waiting for the request"
                    }
                });
                let Ok(body) = serde_json::to_string(&notification) else {
                    return;
                };
                let mut stdin = process.stdin.lock().await;
                let _ = match framing {
                    McpStdioFraming::LineDelimited => write_line_message(&mut *stdin, &body).await,
                    McpStdioFraming::LegacyContentLength => {
                        write_framed_message(&mut *stdin, &body).await
                    }
                };
            });
        }
    }
}

impl McpProcessRegistry {
    async fn stop_all(&self) {
        #[cfg(test)]
        self.stop_all_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let ids = self
            .processes
            .lock()
            .await
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        for id in ids {
            let _ = self.close(&id).await;
        }
    }

    async fn spawn(
        &self,
        command: &str,
        args: &[String],
        env: &HashMap<String, String>,
    ) -> Result<String, McpError> {
        validate_mcp_command(command)?;
        validate_mcp_env(env)?;
        let server_id = format!("mcp-{}", uuid::Uuid::new_v4());

        let child_env = build_mcp_stdio_env(env);
        let resolved_command = resolve_mcp_command(command, &child_env)?;
        let mut cmd = Command::new(&resolved_command);
        configure_mcp_stdio_command(&mut cmd);
        cmd.args(args)
            .env_clear()
            .envs(child_env)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        let mut child = cmd.spawn().map_err(|error| {
            McpError::Message(format!("Failed to spawn MCP server '{command}': {error}"))
        })?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| McpError::Message("Failed to capture stdin".to_string()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| McpError::Message("Failed to capture stdout".to_string()))?;
        let stderr_task = if let Some(stderr) = child.stderr.take() {
            let sid = server_id.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stderr);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line).await {
                        Ok(0) | Err(_) => break,
                        Ok(_) => tracing::debug!("[MCP:{sid}] stderr: {}", line.trim_end()),
                    }
                }
            })
        } else {
            tokio::spawn(async {})
        };

        let pending = Arc::new(Mutex::new(HashMap::new()));
        let (notifications, _) = broadcast::channel(128);
        let reader_task = {
            let pending = pending.clone();
            let notifications = notifications.clone();
            let sid = server_id.clone();
            tokio::spawn(stdout_reader_loop(
                BufReader::new(stdout),
                pending,
                notifications,
                sid,
            ))
        };
        self.processes.lock().await.insert(
            server_id.clone(),
            Arc::new(McpProcess {
                child: Mutex::new(child),
                stdin: Mutex::new(stdin),
                next_id: AtomicU64::new(1),
                pending,
                notifications,
                reader_task,
                stderr_task,
                eof_shutdown: AtomicBool::new(false),
            }),
        );
        Ok(server_id)
    }

    async fn subscribe_notifications(
        &self,
        server_id: &str,
    ) -> Result<broadcast::Receiver<Value>, McpError> {
        self.processes
            .lock()
            .await
            .get(server_id)
            .map(|process| process.notifications.subscribe())
            .ok_or_else(|| McpError::Message(format!("MCP server {server_id} not found")))
    }

    async fn send_protocol_request(
        &self,
        server_id: &str,
        protocol: &McpProtocol,
        method: &str,
        params: Value,
    ) -> Result<Value, McpError> {
        let framing = protocol.stdio_framing;
        self.send_request_with_framing(server_id, method, params, MCP_REQUEST_TIMEOUT, framing)
            .await
    }

    async fn begin_protocol_request_until_completion(
        &self,
        server_id: &str,
        protocol: &McpProtocol,
        method: &str,
        params: Value,
    ) -> Result<McpPendingStdioRequest, McpError> {
        let framing = protocol.stdio_framing;
        let process = self
            .processes
            .lock()
            .await
            .get(server_id)
            .cloned()
            .ok_or_else(|| McpError::Message(format!("MCP server {server_id} not found")))?;
        let request_id = process.next_id.fetch_add(1, Ordering::Relaxed);
        let request = serde_json::json!({ "jsonrpc": "2.0", "id": request_id, "method": method, "params": params });
        let body = serde_json::to_string(&request)
            .map_err(|error| McpError::Message(error.to_string()))?;
        let (sender, receiver) = oneshot::channel();
        process.pending.lock().await.insert(request_id, sender);
        let write_result = {
            let mut stdin = process.stdin.lock().await;
            match framing {
                McpStdioFraming::LineDelimited => write_line_message(&mut *stdin, &body).await,
                McpStdioFraming::LegacyContentLength => {
                    write_framed_message(&mut *stdin, &body).await
                }
            }
        };
        if let Err(error) = write_result {
            process.pending.lock().await.remove(&request_id);
            return Err(error);
        }
        Ok(McpPendingStdioRequest {
            request_id,
            server_id: server_id.to_string(),
            receiver,
            cancellation: McpStdioRequestGuard::new(process, request_id, framing, true),
        })
    }

    async fn send_request_with_framing(
        &self,
        server_id: &str,
        method: &str,
        params: Value,
        timeout: Duration,
        framing: McpStdioFraming,
    ) -> Result<Value, McpError> {
        self.send_request_with_optional_timeout(
            server_id,
            method,
            params,
            Some(timeout),
            framing,
            true,
        )
        .await
    }

    async fn send_probe_request_with_framing(
        &self,
        server_id: &str,
        method: &str,
        params: Value,
        timeout: Duration,
        framing: McpStdioFraming,
    ) -> Result<Value, McpError> {
        // A modern probe may be sent to a legacy parser. Do not append a
        // modern cancellation message when the probe times out.
        self.send_request_with_optional_timeout(
            server_id,
            method,
            params,
            Some(timeout),
            framing,
            false,
        )
        .await
    }

    async fn send_request_with_optional_timeout(
        &self,
        server_id: &str,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
        framing: McpStdioFraming,
        notify_cancellation: bool,
    ) -> Result<Value, McpError> {
        let process = self
            .processes
            .lock()
            .await
            .get(server_id)
            .cloned()
            .ok_or_else(|| McpError::Message(format!("MCP server {server_id} not found")))?;
        let is_notification = method.starts_with("notifications/");
        let request_id = process.next_id.fetch_add(1, Ordering::Relaxed);
        let request = if is_notification {
            serde_json::json!({ "jsonrpc": "2.0", "method": method, "params": params })
        } else {
            serde_json::json!({ "jsonrpc": "2.0", "id": request_id, "method": method, "params": params })
        };
        let body = serde_json::to_string(&request)
            .map_err(|error| McpError::Message(error.to_string()))?;
        let rx = if is_notification {
            None
        } else {
            let (tx, rx) = oneshot::channel();
            process.pending.lock().await.insert(request_id, tx);
            Some(rx)
        };
        {
            let mut stdin = process.stdin.lock().await;
            let write_result = match framing {
                McpStdioFraming::LineDelimited => write_line_message(&mut *stdin, &body).await,
                McpStdioFraming::LegacyContentLength => {
                    write_framed_message(&mut *stdin, &body).await
                }
            };
            if let Err(error) = write_result {
                if !is_notification {
                    process.pending.lock().await.remove(&request_id);
                }
                return Err(error);
            }
        }
        let Some(rx) = rx else {
            return Ok(Value::Null);
        };
        let mut cancellation =
            McpStdioRequestGuard::new(process, request_id, framing, notify_cancellation);
        if let Some(timeout) = timeout {
            match tokio::time::timeout(timeout, rx).await {
                Ok(Ok(result)) => {
                    cancellation.disarm();
                    result
                }
                Ok(Err(_)) => {
                    cancellation.disarm();
                    Err(McpError::Message(format!(
                        "MCP server {server_id} connection lost"
                    )))
                }
                Err(_) => Err(McpError::Timeout(server_id.to_string())),
            }
        } else {
            let result = rx.await;
            cancellation.disarm();
            result.unwrap_or_else(|_| {
                Err(McpError::Message(format!(
                    "MCP server {server_id} connection lost"
                )))
            })
        }
    }

    async fn set_eof_shutdown(&self, server_id: &str, eof_shutdown: bool) {
        if let Some(process) = self.processes.lock().await.get(server_id) {
            process.eof_shutdown.store(eof_shutdown, Ordering::Release);
        }
    }

    async fn terminate_unnegotiated(&self, server_id: &str) {
        let process = self.processes.lock().await.remove(server_id);
        let Some(process) = process else {
            return;
        };
        // No protocol was negotiated, so shutdown traffic could use the wrong
        // framing and further confuse the subprocess.
        let _ = process.child.lock().await.kill().await;
        process.reader_task.abort();
        process.stderr_task.abort();
        for (_, sender) in process.pending.lock().await.drain() {
            let _ = sender.send(Err(McpError::Message(
                "MCP server was stopped during protocol negotiation".to_string(),
            )));
        }
    }

    async fn close(&self, server_id: &str) -> Result<(), McpError> {
        let process = self.processes.lock().await.remove(server_id);
        let Some(process) = process else {
            return Ok(());
        };
        let eof_shutdown = process.eof_shutdown.load(Ordering::Acquire);
        if !eof_shutdown {
            let id = process.next_id.fetch_add(1, Ordering::Relaxed);
            let (tx, rx) = oneshot::channel();
            process.pending.lock().await.insert(id, tx);
            let shutdown = format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"shutdown"}}"#);
            let write_ok = {
                let mut stdin = process.stdin.lock().await;
                write_framed_message(&mut *stdin, &shutdown).await.is_ok()
            };
            if write_ok {
                let _ = tokio::time::timeout(MCP_SHUTDOWN_TIMEOUT, rx).await;
            } else {
                process.pending.lock().await.remove(&id);
            }
            {
                let mut stdin = process.stdin.lock().await;
                let _ =
                    write_framed_message(&mut *stdin, r#"{"jsonrpc":"2.0","method":"exit"}"#).await;
            }
        } else {
            // Standards-compliant MCP stdio uses EOF as its portable graceful
            // shutdown signal in both supported protocol eras.
            let _ = process.stdin.lock().await.shutdown().await;
            let exited = {
                let mut child = process.child.lock().await;
                matches!(
                    tokio::time::timeout(MCP_SHUTDOWN_TIMEOUT, child.wait()).await,
                    Ok(Ok(_))
                )
            };
            if !exited {
                let _ = process.child.lock().await.kill().await;
            }
        }
        if !eof_shutdown {
            let _ = process.child.lock().await.kill().await;
        }
        process.reader_task.abort();
        process.stderr_task.abort();
        for (_, tx) in process.pending.lock().await.drain() {
            let _ = tx.send(Err(McpError::Message("MCP server closed".to_string())));
        }
        Ok(())
    }
}

// Only extensions that CreateProcessW or Rust's built-in batch launcher can
// execute directly on Windows. Non-launchable PATHEXT entries such as .ps1 or
// .vbs would fail with ERROR_BAD_EXE_FORMAT when passed to Command::new.
#[cfg(any(windows, test))]
const MCP_STDIO_WINDOWS_LAUNCHABLE_EXTS: &[&str] = &[".com", ".exe", ".bat", ".cmd"];

// Keep env_clear() isolation from host credentials and injection variables
// while preserving standard OS, user-profile, temp, TLS, and proxy variables
// required by Node.js, npm, Python, and cmd.exe child processes.
const MCP_STDIO_BASE_ENV_COMMON: &[&str] = &[
    "PATH",
    "HOME",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "ALL_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "all_proxy",
];

const MCP_STDIO_BASE_ENV_WINDOWS: &[&str] = &[
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "COMSPEC",
    "PATHEXT",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "PROGRAMFILES",
    "PROGRAMFILES(X86)",
    "COMMONPROGRAMFILES",
    "COMMONPROGRAMFILES(X86)",
    "TEMP",
    "TMP",
    "OS",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "PROCESSOR_IDENTIFIER",
];

const MCP_STDIO_BASE_ENV_UNIX: &[&str] = &[
    "USER",
    "LOGNAME",
    "SHELL",
    "TMPDIR",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_RUNTIME_DIR",
];

fn is_allowed_base_mcp_env(key: &str, is_windows: bool) -> bool {
    if is_windows {
        MCP_STDIO_BASE_ENV_COMMON
            .iter()
            .chain(MCP_STDIO_BASE_ENV_WINDOWS)
            .any(|allowed| allowed.eq_ignore_ascii_case(key))
    } else {
        MCP_STDIO_BASE_ENV_COMMON.contains(&key) || MCP_STDIO_BASE_ENV_UNIX.contains(&key)
    }
}

fn build_mcp_stdio_env(
    user_env: &HashMap<String, String>,
) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    build_mcp_stdio_env_from(std::env::vars_os(), user_env, cfg!(windows))
}

fn build_mcp_stdio_env_from(
    host_env: impl IntoIterator<Item = (std::ffi::OsString, std::ffi::OsString)>,
    user_env: &HashMap<String, String>,
    is_windows: bool,
) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let mut entries: Vec<(std::ffi::OsString, std::ffi::OsString)> = Vec::new();
    let mut index_by_key: HashMap<String, usize> = HashMap::new();
    let normalize = |key: &str| {
        if is_windows {
            key.to_ascii_uppercase()
        } else {
            key.to_string()
        }
    };

    for (key, value) in host_env {
        let Some(key_str) = key.to_str() else {
            continue;
        };
        if !is_allowed_base_mcp_env(key_str, is_windows) {
            continue;
        }
        let normalized = normalize(key_str);
        if let Some(&idx) = index_by_key.get(&normalized) {
            entries[idx] = (key, value);
        } else {
            index_by_key.insert(normalized, entries.len());
            entries.push((key, value));
        }
    }

    // Apply user-configured variables after the base allowlist so explicit
    // MCP server overrides (including custom PATH or HOME) always win.
    for (key, value) in user_env {
        let normalized = normalize(key);
        let pair = (
            std::ffi::OsString::from(key),
            std::ffi::OsString::from(value),
        );
        if let Some(&idx) = index_by_key.get(&normalized) {
            entries[idx] = pair;
        } else {
            index_by_key.insert(normalized, entries.len());
            entries.push(pair);
        }
    }

    entries
}

#[cfg(any(windows, test))]
fn lookup_stdio_env<'a>(
    entries: &'a [(std::ffi::OsString, std::ffi::OsString)],
    name: &str,
    case_insensitive: bool,
) -> Option<&'a std::ffi::OsStr> {
    entries.iter().find_map(|(key, value)| {
        let matches = if case_insensitive {
            key.to_str()
                .is_some_and(|key| key.eq_ignore_ascii_case(name))
        } else {
            key == std::ffi::OsStr::new(name)
        };
        matches.then_some(value.as_os_str())
    })
}

#[cfg(any(windows, test))]
fn parse_windows_launchable_pathext(pathext: Option<&std::ffi::OsStr>) -> Vec<String> {
    let mut extensions = Vec::new();
    if let Some(raw) = pathext {
        for part in raw.to_string_lossy().split(';') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let lower = if trimmed.starts_with('.') {
                trimmed.to_ascii_lowercase()
            } else {
                format!(".{}", trimmed.to_ascii_lowercase())
            };
            if MCP_STDIO_WINDOWS_LAUNCHABLE_EXTS.contains(&lower.as_str())
                && !extensions.contains(&lower)
            {
                extensions.push(lower);
            }
        }
    }
    if extensions.is_empty() {
        MCP_STDIO_WINDOWS_LAUNCHABLE_EXTS
            .iter()
            .map(|ext| (*ext).to_string())
            .collect()
    } else {
        extensions
    }
}

#[cfg(any(windows, test))]
fn has_windows_launchable_extension(command: &str) -> bool {
    let lower = command.to_ascii_lowercase();
    MCP_STDIO_WINDOWS_LAUNCHABLE_EXTS
        .iter()
        .any(|ext| lower.ends_with(ext))
}

#[cfg(any(windows, test))]
fn windows_command_candidates_in_dir(
    dir: &std::path::Path,
    command: &str,
    pathext: &[String],
) -> Vec<std::path::PathBuf> {
    if has_windows_launchable_extension(command) {
        return vec![dir.join(command)];
    }
    // Check launchable PATHEXT extensions before the extensionless name so npm
    // global shims resolve to `foo.cmd` rather than the POSIX `foo` script.
    let mut candidates = Vec::with_capacity(pathext.len() + 1);
    candidates.extend(
        pathext
            .iter()
            .map(|ext| dir.join(format!("{command}{ext}"))),
    );
    candidates.push(dir.join(command));
    candidates
}

#[cfg(any(windows, test))]
fn resolve_windows_command_in_paths(
    command: &str,
    path_dirs: &[std::path::PathBuf],
    pathext: Option<&std::ffi::OsStr>,
) -> std::path::PathBuf {
    let command = command.trim();
    let command_path = std::path::Path::new(command);
    let launchable_exts = parse_windows_launchable_pathext(pathext);

    if command_path.components().count() > 1 || command_path.is_absolute() {
        if !has_windows_launchable_extension(command)
            && let Some(parent) = command_path.parent()
            && let Some(file_name) = command_path.file_name().and_then(|name| name.to_str())
        {
            for candidate in windows_command_candidates_in_dir(parent, file_name, &launchable_exts)
            {
                if candidate.is_file() {
                    return candidate;
                }
            }
        }
        return command_path.to_path_buf();
    }

    for search_dir in path_dirs {
        for candidate in windows_command_candidates_in_dir(search_dir, command, &launchable_exts) {
            if candidate.is_file() {
                return candidate;
            }
        }
    }

    command_path.to_path_buf()
}

fn resolve_mcp_command(
    command: &str,
    child_env: &[(std::ffi::OsString, std::ffi::OsString)],
) -> Result<std::path::PathBuf, McpError> {
    let command = command.trim();
    #[cfg(windows)]
    {
        let path_dirs = lookup_stdio_env(child_env, "PATH", true)
            .map(|value| std::env::split_paths(value).collect::<Vec<_>>())
            .unwrap_or_default();
        let pathext = lookup_stdio_env(child_env, "PATHEXT", true);
        let resolved = resolve_windows_command_in_paths(command, &path_dirs, pathext);
        oxideterm_local_command::windows_batch_launch_path(&resolved)
            .map(|path| path.into_owned())
            .map_err(|error| {
                McpError::Message(format!("Failed to resolve MCP server '{command}': {error}"))
            })
    }
    #[cfg(not(windows))]
    {
        let _ = child_env;
        Ok(std::path::PathBuf::from(command))
    }
}

fn configure_mcp_stdio_command(command: &mut Command) {
    #[cfg(windows)]
    {
        // Stdio MCP servers are protocol children owned by the app. Hide their
        // console windows while keeping stdin/stdout/stderr pipes captured.
        command.creation_flags(MCP_STDIO_CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = command;
    }
}

impl Drop for McpProcessOwner {
    fn drop(&mut self) {
        // This owner is dropped only after all registry handles and process tasks release it.
        let processes = self.registry.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                processes.stop_all().await;
            });
        }
    }
}

async fn stdout_reader_loop<R>(
    mut reader: R,
    pending: PendingMap,
    notifications: broadcast::Sender<Value>,
    server_id: String,
) where
    R: AsyncBufRead + Unpin,
{
    let mut header_line = String::new();
    loop {
        header_line.clear();
        let bytes_read = match reader.read_line(&mut header_line).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        let trimmed = header_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let body = if trimmed.starts_with('{') || trimmed.starts_with('[') {
            let _ = bytes_read;
            trimmed.to_string()
        } else {
            let mut headers = vec![trimmed.to_string()];
            let mut next = String::new();
            loop {
                next.clear();
                match reader.read_line(&mut next).await {
                    Ok(0) => break,
                    Ok(_) if next.trim().is_empty() => break,
                    Ok(_) => headers.push(next.trim().to_string()),
                    Err(_) => break,
                }
            }
            let Some(length) = headers.iter().find_map(|header| {
                let (name, value) = header.split_once(':')?;
                name.trim()
                    .eq_ignore_ascii_case("content-length")
                    .then_some(value.trim())
            }) else {
                break;
            };
            let Ok(length) = length.parse::<usize>() else {
                break;
            };
            if length == 0 || length > MAX_MCP_MESSAGE_BYTES {
                break;
            }
            let mut buf = vec![0u8; length];
            if tokio::io::AsyncReadExt::read_exact(&mut reader, &mut buf)
                .await
                .is_err()
            {
                break;
            }
            String::from_utf8_lossy(&buf).into_owned()
        };
        let Ok(value) = serde_json::from_str::<Value>(body.trim()) else {
            continue;
        };
        let Some(id) = value.get("id").and_then(Value::as_u64) else {
            tracing::debug!(
                "[MCP:{server_id}] notification: {}",
                value
                    .get("method")
                    .and_then(|value| value.as_str())
                    .unwrap_or("unknown")
            );
            let _ = notifications.send(value);
            continue;
        };
        let tx = pending.lock().await.remove(&id);
        if let Some(tx) = tx {
            if let Some(error) = value.get("error") {
                let _ = tx.send(Err(rpc_error_from_value(error)));
            } else if let Some(result) = value.get("result") {
                let _ = tx.send(Ok(result.clone()));
            } else {
                let _ = tx.send(Err(McpError::Message(
                    "MCP response missing result".to_string(),
                )));
            }
        }
    }
    for (_, tx) in pending.lock().await.drain() {
        let _ = tx.send(Err(McpError::Message(
            "MCP server closed stdout".to_string(),
        )));
    }
}

async fn write_framed_message<W>(writer: &mut W, body: &str) -> Result<(), McpError>
where
    W: AsyncWrite + Unpin,
{
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    writer.write_all(header.as_bytes()).await.map_err(|error| {
        McpError::Message(format!("Failed to write header to MCP server: {error}"))
    })?;
    writer
        .write_all(body.as_bytes())
        .await
        .map_err(|error| McpError::Message(format!("Failed to write to MCP server: {error}")))?;
    writer
        .flush()
        .await
        .map_err(|error| McpError::Message(format!("Failed to flush: {error}")))
}

async fn write_line_message<W>(writer: &mut W, body: &str) -> Result<(), McpError>
where
    W: AsyncWrite + Unpin,
{
    // Modern MCP stdio uses one compact JSON-RPC message per line.
    writer
        .write_all(body.as_bytes())
        .await
        .map_err(|error| McpError::Message(format!("Failed to write to MCP server: {error}")))?;
    writer
        .write_all(b"\n")
        .await
        .map_err(|error| McpError::Message(format!("Failed to write to MCP server: {error}")))?;
    writer
        .flush()
        .await
        .map_err(|error| McpError::Message(format!("Failed to flush: {error}")))
}
