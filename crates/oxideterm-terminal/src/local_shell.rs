use std::{
    collections::HashMap,
    env,
    path::{Path, PathBuf},
};
#[cfg(any(target_os = "windows", test))]
use std::{
    io::Read,
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

/// A one-shot executable launch, distinct from the shell identity used by splits.
#[derive(Clone)]
pub struct LocalCommand {
    pub program: PathBuf,
    pub args: Zeroizing<Vec<String>>,
}

impl std::fmt::Debug for LocalCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalCommand")
            .field("argument_count", &self.args.len())
            .finish_non_exhaustive()
    }
}

#[cfg(unix)]
use std::{collections::HashSet, fs};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const WINDOWS_SHELL_DISCOVERY_CREATE_NO_WINDOW: u32 = 0x08000000;
#[cfg(target_os = "windows")]
const WSL_DISCOVERY_TIMEOUT: Duration = Duration::from_secs(3);
#[cfg(any(target_os = "windows", test))]
const SUBPROCESS_POLL_INTERVAL: Duration = Duration::from_millis(20);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShellInfo {
    pub id: String,
    pub label: String,
    pub path: PathBuf,
    pub args: Vec<String>,
}

impl ShellInfo {
    pub fn new(id: impl Into<String>, label: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            path: path.into(),
            args: Vec::new(),
        }
    }

    pub fn with_args(mut self, args: Vec<String>) -> Self {
        self.args = args;
        self
    }
}

#[derive(Clone, Debug)]
pub struct LocalPtyConfig {
    pub command: Option<LocalCommand>,
    pub shell: Option<ShellInfo>,
    pub cwd: Option<PathBuf>,
    pub env: HashMap<String, String>,
    /// Inherited variables the child must not receive. A terminal created by
    /// the application is not the pane that launched it, so a multiplexer's
    /// pane identity would be stale here.
    pub remove_env: Vec<String>,
    pub load_profile: bool,
    pub current_directory_shell_integration: bool,
    pub oh_my_posh_enabled: bool,
    pub oh_my_posh_theme: Option<String>,
    pub unicode_width_policy: crate::UnicodeWidthPolicy,
}

impl Default for LocalPtyConfig {
    fn default() -> Self {
        Self {
            command: None,
            shell: None,
            cwd: None,
            env: HashMap::new(),
            remove_env: Vec::new(),
            load_profile: true,
            current_directory_shell_integration: false,
            oh_my_posh_enabled: false,
            oh_my_posh_theme: None,
            unicode_width_policy: crate::UnicodeWidthPolicy::default(),
        }
    }
}

#[cfg(target_os = "macos")]
const DEFAULT_SHELL_PATH: &str = "/bin/zsh";
#[cfg(target_os = "macos")]
const DEFAULT_SHELL_ID: &str = "zsh";
#[cfg(target_os = "macos")]
const DEFAULT_SHELL_LABEL: &str = "Zsh";

#[cfg(target_os = "linux")]
const DEFAULT_SHELL_PATH: &str = "/bin/bash";
#[cfg(target_os = "linux")]
const DEFAULT_SHELL_ID: &str = "bash";
#[cfg(target_os = "linux")]
const DEFAULT_SHELL_LABEL: &str = "Bash";

#[cfg(target_os = "windows")]
const DEFAULT_SHELL_PATH: &str = "cmd.exe";
#[cfg(target_os = "windows")]
const DEFAULT_SHELL_ID: &str = "cmd";
#[cfg(target_os = "windows")]
const DEFAULT_SHELL_LABEL: &str = "Command Prompt";

/// Fast local-shell discovery using only filesystem and `PATH` checks (no subprocesses).
/// Safe to invoke synchronously during startup before the first frame paints.
pub fn scan_shells_fast() -> Vec<ShellInfo> {
    let mut shells = Vec::new();

    #[cfg(unix)]
    shells.extend(scan_unix_shells());

    #[cfg(target_os = "windows")]
    shells.extend(scan_windows_shells_fast());

    finalize_scanned_shells(shells)
}

/// Full local-shell discovery, including bounded WSL distribution probing on Windows.
/// Call off the UI thread so external probes can never stall rendering.
pub fn scan_shells() -> Vec<ShellInfo> {
    let mut shells = Vec::new();

    #[cfg(unix)]
    shells.extend(scan_unix_shells());

    #[cfg(target_os = "windows")]
    shells.extend(scan_windows_shells());

    finalize_scanned_shells(shells)
}

fn finalize_scanned_shells(mut shells: Vec<ShellInfo>) -> Vec<ShellInfo> {
    shells.sort_by(|a, b| a.path.cmp(&b.path));
    shells.dedup_by(|a, b| a.path == b.path);
    shells.sort_by(|a, b| a.label.cmp(&b.label));

    if shells.is_empty() {
        shells.push(default_shell());
    }

    shells
}

pub fn is_shell_executable(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

pub fn default_shell() -> ShellInfo {
    #[cfg(unix)]
    if let Ok(shell_path) = env::var("SHELL") {
        let path = PathBuf::from(&shell_path);
        if path.exists() {
            let id = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("shell")
                .to_string();
            return ShellInfo::new(id.clone(), capitalize_first(&id), path)
                .with_args(default_args_for_shell(&id));
        }
    }

    ShellInfo::new(DEFAULT_SHELL_ID, DEFAULT_SHELL_LABEL, DEFAULT_SHELL_PATH)
        .with_args(default_args_for_shell(DEFAULT_SHELL_ID))
}

pub fn shell_args_for_profile(shell: &ShellInfo, load_profile: bool) -> Vec<String> {
    if shell.id.starts_with("wsl") {
        return shell.args.clone();
    }
    match shell.id.as_str() {
        "zsh" => {
            if load_profile {
                // A PTY already starts Zsh interactively, so it loads .zshrc without
                // forcing login-only files such as .zprofile and .zlogin.
                Vec::new()
            } else {
                vec!["--no-rcs".to_string()]
            }
        }
        "bash" | "git-bash" => {
            if load_profile {
                vec!["--login".to_string()]
            } else {
                vec!["--noprofile".to_string(), "--norc".to_string()]
            }
        }
        "fish" => {
            if load_profile {
                vec!["--login".to_string()]
            } else {
                vec!["--no-config".to_string()]
            }
        }
        "nu" | "nu.exe" => {
            // Nushell loads its config by default; only pass a flag when the
            // user explicitly disables shell profile loading.
            if load_profile {
                Vec::new()
            } else {
                vec!["--no-config-file".to_string()]
            }
        }
        "sh" | "dash" => {
            if load_profile {
                vec!["--login".to_string()]
            } else {
                Vec::new()
            }
        }
        "pwsh" | "powershell" => {
            let mut args = vec![
                "-NoLogo".to_string(),
                "-NoExit".to_string(),
                "-ExecutionPolicy".to_string(),
                "Bypass".to_string(),
            ];
            if !load_profile {
                args.push("-NoProfile".to_string());
            }
            args
        }
        "cmd" => vec!["/K".to_string(), "chcp 65001 >nul".to_string()],
        _ => shell.args.clone(),
    }
}

fn default_args_for_shell(shell_id: &str) -> Vec<String> {
    match shell_id {
        "zsh" | "nu" | "nu.exe" => Vec::new(),
        "bash" | "git-bash" | "fish" | "sh" | "dash" => vec!["--login".to_string()],
        "pwsh" | "powershell" => vec![
            "-NoLogo".to_string(),
            "-NoExit".to_string(),
            "-ExecutionPolicy".to_string(),
            "Bypass".to_string(),
        ],
        "cmd" => vec!["/K".to_string(), "chcp 65001 >nul".to_string()],
        _ => Vec::new(),
    }
}

#[cfg(unix)]
fn scan_unix_shells() -> Vec<ShellInfo> {
    let mut shells = Vec::new();

    if let Ok(content) = fs::read_to_string("/etc/shells") {
        for line in content.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let path = PathBuf::from(line);
            if path.exists()
                && let Some(shell) = shell_info_from_path(&path)
            {
                shells.push(shell);
            }
        }
    }

    const COMMON_SHELLS: &[&str] = &["zsh", "bash", "fish", "nu", "sh", "dash", "ksh", "tcsh"];
    for shell_name in COMMON_SHELLS {
        if let Some(path) = command_path(shell_name)
            && !shells.iter().any(|shell| shell.path == path)
            && let Some(shell) = shell_info_from_path(&path)
        {
            shells.push(shell);
        }
    }

    for dir in [
        "/bin",
        "/usr/bin",
        "/usr/local/bin",
        "/opt/homebrew/bin",
        "/opt/local/bin",
    ] {
        for shell_name in COMMON_SHELLS {
            let path = PathBuf::from(dir).join(shell_name);
            if path.exists()
                && !shells.iter().any(|shell| shell.path == path)
                && let Some(shell) = shell_info_from_path(&path)
            {
                shells.push(shell);
            }
        }
    }

    // Linux distributions commonly expose the same shell through both /bin and
    // /usr/bin. Preserve distinct invocation names such as sh and dash while
    // removing aliases that resolve to the same executable.
    let mut discovered_targets = HashSet::new();
    shells.retain(|shell| {
        let target = fs::canonicalize(&shell.path).unwrap_or_else(|_| shell.path.clone());
        discovered_targets.insert((shell.id.clone(), target))
    });

    shells
}

#[cfg(unix)]
fn shell_info_from_path(path: &Path) -> Option<ShellInfo> {
    let file_name = path.file_name()?.to_str()?;
    let label = match file_name {
        "zsh" => "Zsh",
        "bash" => "Bash",
        "fish" => "Fish",
        "nu" => "Nushell",
        "sh" => "Bourne Shell",
        "dash" => "Dash",
        "ksh" => "Korn Shell",
        "tcsh" => "TENEX C Shell",
        _ => return None,
    };

    Some(
        ShellInfo::new(file_name, label, path.to_path_buf())
            .with_args(default_args_for_shell(file_name)),
    )
}

fn find_executable_in_path(command: &str) -> Option<PathBuf> {
    let path_var = env::var_os("PATH")?;
    for dir in env::split_paths(&path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        let candidate = dir.join(command);
        if is_shell_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

#[cfg(any(target_os = "windows", test))]
fn run_command_with_timeout(command: &mut Command, timeout: Duration) -> Option<Output> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    // Drain stdout and stderr concurrently so a verbose child cannot deadlock on full pipes.
    let stdout_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stdout_pipe.take() {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
    let stderr_thread = thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut pipe) = stderr_pipe.take() {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                thread::sleep(remaining.min(SUBPROCESS_POLL_INTERVAL));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };

    let stdout = stdout_thread.join().unwrap_or_default();
    let stderr = stderr_thread.join().unwrap_or_default();
    status.map(|status| Output {
        status,
        stdout,
        stderr,
    })
}

#[cfg(any(target_os = "windows", test))]
fn parse_wsl_quiet_output(raw: &[u8]) -> Vec<String> {
    let decoded = if raw.len() >= 2 && raw[0] == 0xff && raw[1] == 0xfe {
        decode_utf16le(&raw[2..])
    } else if raw.len() >= 2 && raw[1] == 0x00 {
        decode_utf16le(raw)
    } else {
        String::from_utf8_lossy(raw).into_owned()
    };

    decoded
        .lines()
        .map(|line| {
            line.trim_start_matches('\u{feff}')
                .replace('\0', "")
                .trim()
                .to_string()
        })
        .filter(|line| !line.is_empty())
        .collect()
}

#[cfg(any(target_os = "windows", test))]
fn decode_utf16le(raw: &[u8]) -> String {
    let units: Vec<u16> = raw
        .chunks_exact(2)
        .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
        .collect();
    String::from_utf16_lossy(&units)
}

#[cfg(unix)]
fn command_path(command: &str) -> Option<PathBuf> {
    find_executable_in_path(command)
}

#[cfg(target_os = "windows")]
fn scan_windows_shells_fast() -> Vec<ShellInfo> {
    let mut shells = Vec::new();

    shells.push(ShellInfo::new("cmd", "Command Prompt", "cmd.exe"));

    let system_root = env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let powershell_path =
        PathBuf::from(&system_root).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    if powershell_path.exists() {
        shells.push(
            ShellInfo::new("powershell", "Windows PowerShell", powershell_path)
                .with_args(default_args_for_shell("powershell")),
        );
    }

    let program_files =
        env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".to_string());
    let program_files_x86 =
        env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".to_string());

    for path in [
        PathBuf::from(&program_files).join(r"PowerShell\7\pwsh.exe"),
        PathBuf::from(&program_files_x86).join(r"PowerShell\7\pwsh.exe"),
    ] {
        if path.exists() {
            shells.push(
                ShellInfo::new("pwsh", "PowerShell Core", path)
                    .with_args(default_args_for_shell("pwsh")),
            );
            break;
        }
    }

    if !shells.iter().any(|shell| shell.id == "pwsh")
        && let Some(path) = windows_command_path("pwsh.exe")
    {
        shells.push(
            ShellInfo::new("pwsh", "PowerShell Core", path)
                .with_args(default_args_for_shell("pwsh")),
        );
    }

    for path in [
        PathBuf::from(&program_files).join(r"nu\bin\nu.exe"),
        PathBuf::from(&program_files_x86).join(r"nu\bin\nu.exe"),
    ] {
        if path.exists() {
            shells.push(ShellInfo::new("nu", "Nushell", path));
            break;
        }
    }

    if !shells.iter().any(|shell| shell.id == "nu")
        && let Some(path) = windows_command_path("nu.exe")
    {
        shells.push(ShellInfo::new("nu", "Nushell", path));
    }

    for path in windows_git_bash_candidates() {
        if path.is_file() {
            shells.push(
                ShellInfo::new("git-bash", "Git Bash", path)
                    .with_args(default_args_for_shell("git-bash")),
            );
            break;
        }
    }

    if !shells.iter().any(|shell| shell.id == "git-bash")
        && let Some(path) = windows_command_path("bash.exe")
        && !is_windows_system_bash(&path)
    {
        shells.push(
            ShellInfo::new("git-bash", "Git Bash", path)
                .with_args(default_args_for_shell("git-bash")),
        );
    }

    shells
}

/// Candidate locations for Git for Windows' `bash.exe`, most reliable first.
///
/// `ProgramFiles` scans miss portable, drive-letter, and per-user installs, so
/// also consult the `GitForWindows` registry keys the installer writes, derive
/// locations from `git.exe` on PATH, and check the per-user install directory.
#[cfg(target_os = "windows")]
fn windows_git_bash_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();

    // The installer records its install directory under both views; InstallPath
    // points at the Git root (`bin\bash.exe` and `usr\bin\bash.exe` below it).
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    for key in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        if let Some(install_path) = windows_registry_string(key, r"SOFTWARE\GitForWindows", "InstallPath") {
            let root = PathBuf::from(install_path);
            candidates.push(root.join(r"bin\bash.exe"));
            candidates.push(root.join(r"usr\bin\bash.exe"));
        }
    }

    // `git.exe` is commonly on PATH (`Git\cmd`) while `bash.exe` is not; the
    // bash executables live in sibling directories of `cmd`.
    if let Some(git_exe) = find_executable_in_path("git.exe") {
        candidates.extend(git_bash_candidates_from_git_exe(&git_exe));
    }

    let program_files = env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".to_string());
    let program_files_x86 =
        env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".to_string());
    candidates.push(PathBuf::from(&program_files).join(r"Git\bin\bash.exe"));
    candidates.push(PathBuf::from(&program_files_x86).join(r"Git\bin\bash.exe"));

    if let Some(local_app_data) = env::var_os("LocalAppData") {
        candidates.push(PathBuf::from(local_app_data).join(r"Programs\Git\bin\bash.exe"));
    }

    candidates
}

/// Derives `bash.exe` locations from a discovered `git.exe` path.
#[cfg(any(target_os = "windows", test))]
fn git_bash_candidates_from_git_exe(git_exe: &Path) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(parent) = git_exe.parent() {
        // `Git\cmd\git.exe` and `Git\bin\git.exe` both live one level below
        // the Git root, which holds `bin\bash.exe` and `usr\bin\bash.exe`.
        if let Some(root) = parent.parent() {
            candidates.push(root.join("bin").join("bash.exe"));
            candidates.push(root.join("usr").join("bin").join("bash.exe"));
        }
        // Portable/minimal layouts may keep bash.exe beside git.exe.
        candidates.push(parent.join("bash.exe"));
    }
    candidates
}

/// `C:\Windows\System32\bash.exe` is the WSL launcher, not Git Bash; labeling
/// it "Git Bash" starts a Linux shell whose profile and drives differ from
/// what the entry name promises.
#[cfg(any(target_os = "windows", test))]
fn is_windows_system_bash(path: &Path) -> bool {
    if !path
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("bash.exe"))
    {
        return false;
    }
    let system_root = env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let system32 = PathBuf::from(&system_root).join("System32");
    path.parent().is_some_and(|dir| {
        dir.to_string_lossy().eq_ignore_ascii_case(&system32.to_string_lossy())
    })
}

#[cfg(target_os = "windows")]
fn windows_registry_string(
    key: windows::Win32::System::Registry::HKEY,
    subkey: &str,
    value: &str,
) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{RegGetValueW, RRF_RT_REG_SZ};
    use windows::core::PCWSTR;

    let subkey: Vec<u16> = std::ffi::OsStr::new(subkey)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let value: Vec<u16> = std::ffi::OsStr::new(value)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut buf = [0u16; 512];
    let mut byte_count = (buf.len() * std::mem::size_of::<u16>()) as u32;
    let result = unsafe {
        RegGetValueW(
            key,
            PCWSTR(subkey.as_ptr()),
            PCWSTR(value.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut byte_count),
        )
    };
    if result != ERROR_SUCCESS {
        return None;
    }
    let len = (byte_count as usize / std::mem::size_of::<u16>()).saturating_sub(1);
    let text = String::from_utf16_lossy(&buf[..len.min(buf.len())]);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

#[cfg(target_os = "windows")]
fn scan_windows_shells() -> Vec<ShellInfo> {
    let mut shells = scan_windows_shells_fast();
    scan_wsl_distributions(&mut shells);
    shells
}

#[cfg(target_os = "windows")]
fn windows_command_path(command: &str) -> Option<PathBuf> {
    find_executable_in_path(command)
}

/// Checks whether either the Store WSL service (`WslService`) or inbox WSL service
/// (`LxssManager`) is registered in SCM. When a broken Store package stub leaves
/// `wsl.exe` on disk without either service registered, invoking `wsl.exe` can hang
/// for ~60s before failing with `REGDB_E_CLASSNOTREG`.
#[cfg(target_os = "windows")]
fn windows_wsl_service_registered() -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        Win32::{
            Foundation::ERROR_FILE_NOT_FOUND,
            System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW},
        },
        core::PCWSTR,
    };

    const VALUE_START: &str = "Start";
    let value: Vec<u16> = std::ffi::OsStr::new(VALUE_START)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    for service_key in [
        r"SYSTEM\CurrentControlSet\Services\WslService",
        r"SYSTEM\CurrentControlSet\Services\LxssManager",
    ] {
        let key: Vec<u16> = std::ffi::OsStr::new(service_key)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut byte_count = 0u32;
        let result = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(key.as_ptr()),
                PCWSTR(value.as_ptr()),
                RRF_RT_REG_DWORD,
                None,
                None,
                Some(&mut byte_count),
            )
        };
        // Only treat an explicit missing-key result as absent; restricted registry
        // permissions still fall through to the bounded wsl.exe probe.
        if result != ERROR_FILE_NOT_FOUND {
            return true;
        }
    }

    false
}

#[cfg(target_os = "windows")]
fn scan_wsl_distributions(shells: &mut Vec<ShellInfo>) {
    let wsl_path =
        PathBuf::from(env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string()))
            .join(r"System32\wsl.exe");
    if !wsl_path.exists() || !windows_wsl_service_registered() {
        return;
    }

    let mut command = Command::new(&wsl_path);
    command
        .args(["--list", "--quiet"])
        .creation_flags(WINDOWS_SHELL_DISCOVERY_CREATE_NO_WINDOW);
    let Some(output) = run_command_with_timeout(&mut command, WSL_DISCOVERY_TIMEOUT) else {
        tracing::debug!(
            "WSL distribution discovery timed out after {:?}",
            WSL_DISCOVERY_TIMEOUT
        );
        return;
    };
    if !output.status.success() {
        tracing::debug!(
            code = ?output.status.code(),
            "WSL distribution discovery exited unsuccessfully"
        );
        return;
    }

    for (index, distro) in parse_wsl_quiet_output(&output.stdout)
        .into_iter()
        .enumerate()
    {
        let id = format!("wsl-{}", distro.to_lowercase().replace(' ', "-"));
        let label = if index == 0 {
            format!("WSL: {} (Default)", distro)
        } else {
            format!("WSL: {}", distro)
        };
        shells.push(ShellInfo::new(id, label, wsl_path.clone()).with_args(vec![
            "-d".to_string(),
            distro,
            "--cd".to_string(),
            "~".to_string(),
        ]));
    }
}

#[cfg(unix)]
fn capitalize_first(value: &str) -> String {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_wsl_quiet_output_handles_utf16le_bom_and_utf8() {
        let mut utf16_bom = vec![0xff, 0xfe];
        for unit in "Ubuntu-24.04\r\nDebian\r\n".encode_utf16() {
            utf16_bom.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(
            parse_wsl_quiet_output(&utf16_bom),
            vec!["Ubuntu-24.04".to_string(), "Debian".to_string()]
        );

        let mut utf16_no_bom = Vec::new();
        for unit in "Arch\r\n\r\n".encode_utf16() {
            utf16_no_bom.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(
            parse_wsl_quiet_output(&utf16_no_bom),
            vec!["Arch".to_string()]
        );

        assert_eq!(
            parse_wsl_quiet_output(b"\xef\xbb\xbfNixOS\nAlpine\n"),
            vec!["NixOS".to_string(), "Alpine".to_string()]
        );
    }

    #[test]
    fn run_command_with_timeout_kills_hanging_child_and_returns_fast_output() {
        #[cfg(unix)]
        let mut fast = {
            let mut cmd = Command::new("/bin/sh");
            cmd.args(["-c", "printf ok"]);
            cmd
        };
        #[cfg(target_os = "windows")]
        let mut fast = {
            let mut cmd = Command::new("cmd.exe");
            cmd.args(["/C", "echo ok"]);
            cmd
        };
        let output = run_command_with_timeout(&mut fast, Duration::from_secs(2))
            .expect("fast command should complete within timeout");
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).trim() == "ok");

        #[cfg(unix)]
        let mut slow = {
            let mut cmd = Command::new("/bin/sleep");
            cmd.arg("10");
            cmd
        };
        #[cfg(target_os = "windows")]
        let mut slow = {
            let mut cmd = Command::new("cmd.exe");
            cmd.args(["/C", "ping -n 10 127.0.0.1 >nul"]);
            cmd
        };
        let started = Instant::now();
        assert!(run_command_with_timeout(&mut slow, Duration::from_millis(120)).is_none());
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "hanging subprocess should be killed promptly rather than blocking until exit"
        );
    }

    #[test]
    fn git_bash_candidates_cover_all_installer_layouts() {
        // `Git\cmd\git.exe` (the PATH-exposed copy) must also surface
        // `Git\bin\bash.exe` and `Git\usr\bin\bash.exe`.
        let from_cmd = git_bash_candidates_from_git_exe(Path::new(
            r"D:\Program Files\Git\cmd\git.exe",
        ));
        assert!(from_cmd.contains(&PathBuf::from(r"D:\Program Files\Git\bin\bash.exe")));
        assert!(from_cmd.contains(&PathBuf::from(r"D:\Program Files\Git\usr\bin\bash.exe")));

        // A `Git\bin\git.exe` layout must not produce a bogus
        // `Git\bin\bin\bash.exe` candidate from its own parent.
        let from_bin = git_bash_candidates_from_git_exe(Path::new(
            r"D:\Program Files\Git\bin\git.exe",
        ));
        assert!(from_bin.contains(&PathBuf::from(r"D:\Program Files\Git\bin\bash.exe")));
        assert!(from_bin.contains(&PathBuf::from(r"D:\Program Files\Git\usr\bin\bash.exe")));
        assert!(!from_bin.contains(&PathBuf::from(r"D:\Program Files\Git\bin\bin\bash.exe")));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_system_bash_is_not_git_bash() {
        assert!(is_windows_system_bash(Path::new(r"C:\Windows\System32\bash.exe")));
        assert!(!is_windows_system_bash(Path::new(
            r"D:\Program Files\Git\bin\bash.exe"
        )));
        assert!(!is_windows_system_bash(Path::new(r"C:\Git\usr\bin\bash.exe")));
    }
}
