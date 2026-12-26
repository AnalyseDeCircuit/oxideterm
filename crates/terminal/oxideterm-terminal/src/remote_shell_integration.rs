use std::borrow::Cow;

use oxideterm_ssh::{RemoteEnvInfo, SftpError, SftpSession};
use zeroize::Zeroizing;

use crate::{
    EMACS_FREE_TYPE_INTEGRATION_SOURCE, VIM_FREE_TYPE_INTEGRATION_SOURCE,
    integration_scripts::normalize_integration_script,
};

// Older clients must not reinstall command hooks that run in unmarked sessions.
pub const REMOTE_SHELL_INTEGRATION_VERSION: u32 = 8;
pub const REMOTE_SHELL_INTEGRATION_RELATIVE_DIR: &str = ".oxideterm/shell-integration";

const MANAGED_BLOCK_START: &str = ">>> OxideTerm remote shell integration >>>";
const MANAGED_BLOCK_END: &str = "<<< OxideTerm remote shell integration <<<";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemoteShellKind {
    Bash,
    Zsh,
    Fish,
    Nushell,
    PowerShell,
}

impl RemoteShellKind {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Bash => "Bash",
            Self::Zsh => "Zsh",
            Self::Fish => "Fish",
            Self::Nushell => "Nushell",
            Self::PowerShell => "PowerShell",
        }
    }

    fn integration_file_name(self) -> &'static str {
        match self {
            Self::Bash => "bash.sh",
            Self::Zsh => "zsh.zsh",
            Self::Fish => "fish.fish",
            Self::Nushell => "nushell.nu",
            Self::PowerShell => "powershell.ps1",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemoteShellIntegrationState {
    NotInstalled,
    FilesOnly,
    Installed,
    NeedsUpdate,
    NeedsRepair,
    NewerVersion,
}

// Errors carry only categories: remote paths, configuration content, and
// underlying transport messages must not enter notifications or diagnostics.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RemoteShellIntegrationError {
    EnvironmentUnavailable,
    HomeUnavailable,
    UnsupportedShell,
    ReadFailed,
    InvalidText,
    WriteFailed,
    RemoveFailed,
    NewerVersion,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteShellIntegrationStatus {
    pub shell: RemoteShellKind,
    pub state: RemoteShellIntegrationState,
    pub integration_directory: String,
    pub integration_file: String,
    pub startup_files: Vec<String>,
}

#[derive(Clone, Debug)]
struct RemoteShellIntegrationLayout {
    shell: RemoteShellKind,
    home: String,
    integration_directory: String,
    integration_file: String,
    startup_file: String,
}

struct RemoteShellStartupFile {
    path: String,
    content: Option<Zeroizing<String>>,
}

/// Inspects the integration without changing any remote files.
pub async fn inspect_remote_shell_integration(
    sftp: &SftpSession,
    remote_env: Option<&RemoteEnvInfo>,
) -> Result<RemoteShellIntegrationStatus, RemoteShellIntegrationError> {
    let layout = integration_layout(sftp.home(), remote_env)?;
    let startup_files = read_startup_files(sftp, &layout, false).await?;
    let mut newer_version = startup_files.iter().any(|file| {
        file.content.as_ref().is_some_and(|content| {
            complete_managed_blocks(content)
                .iter()
                .any(|span| has_newer_integration_version(&content[span.start..span.end]))
        })
    });
    let expected_reference = startup_reference(layout.shell);
    let reference_matches = startup_files.iter().all(|file| {
        file.content.as_ref().is_some_and(|content| {
            complete_managed_blocks(content)
                .iter()
                .any(|span| content[span.start..span.end].trim_end() == expected_reference)
        })
    });
    let has_reference = startup_files.iter().any(|file| {
        file.content
            .as_ref()
            .is_some_and(|content| !complete_managed_blocks(content).is_empty())
    });
    let mut older_version = startup_files.iter().any(|file| {
        file.content.as_ref().is_some_and(|content| {
            complete_managed_blocks(content).iter().any(|span| {
                integration_versions(&content[span.start..span.end])
                    .all(|version| version < REMOTE_SHELL_INTEGRATION_VERSION)
            })
        })
    });
    let mut has_package_file = false;
    let mut package_matches = true;
    // The status covers the complete owned package, including editor adapters,
    // so a partial or legacy installation can be repaired deterministically.
    use futures_util::{StreamExt, stream};
    let directory = &layout.integration_directory;
    let mut files = stream::iter(integration_files().map(|(name, expected)| async move {
        let path = join_remote(directory, name);
        (expected, read_optional_text(sftp, &path).await)
    }))
    .buffered(4);
    while let Some((expected_content, result)) = files.next().await {
        let content = match result {
            // Owned package files may be repaired even when their bytes are
            // invalid UTF-8. The user's startup file still requires valid text.
            Err(RemoteShellIntegrationError::InvalidText) => {
                has_package_file = true;
                package_matches = false;
                continue;
            }
            result => result?,
        };
        newer_version |= content
            .as_deref()
            .is_some_and(has_newer_integration_version);
        older_version |= content.as_deref().is_some_and(|content| {
            integration_versions(content).any(|version| version < REMOTE_SHELL_INTEGRATION_VERSION)
        });
        has_package_file |= content.is_some();
        package_matches &= content
            .as_deref()
            .is_some_and(|content| content == expected_content.as_ref());
    }
    drop(files);
    let state = if newer_version {
        RemoteShellIntegrationState::NewerVersion
    } else {
        match (
            has_reference,
            reference_matches,
            has_package_file,
            package_matches,
        ) {
            (true, true, true, true) => RemoteShellIntegrationState::Installed,
            (true, _, _, _) if older_version => RemoteShellIntegrationState::NeedsUpdate,
            (true, _, _, _) => RemoteShellIntegrationState::NeedsRepair,
            (false, _, true, _) => RemoteShellIntegrationState::FilesOnly,
            (false, _, false, _) => RemoteShellIntegrationState::NotInstalled,
        }
    };
    Ok(status_from_layout(
        layout,
        state,
        startup_files.into_iter().map(|file| file.path).collect(),
    ))
}

/// Writes inspectable shell files and clearly marked startup references.
pub async fn install_remote_shell_integration(
    sftp: &SftpSession,
    remote_env: Option<&RemoteEnvInfo>,
) -> Result<RemoteShellIntegrationStatus, RemoteShellIntegrationError> {
    // Recheck at the write boundary, including explicit repair requests from
    // an older client. Never replace an integration this client cannot manage.
    if inspect_remote_shell_integration(sftp, remote_env)
        .await?
        .state
        == RemoteShellIntegrationState::NewerVersion
    {
        return Err(RemoteShellIntegrationError::NewerVersion);
    }
    let layout = integration_layout(sftp.home(), remote_env)?;
    ensure_remote_directory(sftp, &join_remote(&layout.home, ".oxideterm")).await?;
    ensure_remote_directory(sftp, &layout.integration_directory).await?;

    for (name, content) in integration_files() {
        let path = join_remote(&layout.integration_directory, name);
        sftp.write_content(&path, content.as_bytes())
            .await
            .map_err(|_| RemoteShellIntegrationError::WriteFailed)?;
    }

    let startup_files = read_startup_files(sftp, &layout, false).await?;
    for file in &startup_files {
        if let Some(parent) = remote_parent(&file.path) {
            ensure_remote_directory(sftp, &parent).await?;
        }
        let updated = Zeroizing::new(install_managed_block(
            file.content.as_ref().map_or("", |content| content.as_str()),
            &startup_reference(layout.shell),
        ));
        if file
            .content
            .as_ref()
            .is_some_and(|current| current.as_str() == updated.as_str())
        {
            continue;
        }
        sftp.replace_config_content(&file.path, updated.as_bytes())
            .await
            .map_err(|_| RemoteShellIntegrationError::WriteFailed)?;
    }

    // A completed write is not proof of a complete installation. Return the
    // read-back state so both automatic and explicit repairs can be retried
    // without advertising success after partial or externally changed writes.
    inspect_remote_shell_integration(sftp, remote_env).await
}

/// Removes only OxideTerm's marked startup block and optionally its owned files.
pub async fn remove_remote_shell_integration(
    sftp: &SftpSession,
    remote_env: Option<&RemoteEnvInfo>,
    delete_owned_files: bool,
) -> Result<RemoteShellIntegrationStatus, RemoteShellIntegrationError> {
    let layout = integration_layout(sftp.home(), remote_env)?;
    let startup_files = read_startup_files(sftp, &layout, true).await?;
    for file in &startup_files {
        if let Some(current) = &file.content {
            let updated = Zeroizing::new(remove_managed_block(current));
            if updated.as_str() == current.as_str() {
                continue;
            }
            sftp.replace_config_content(&file.path, updated.as_bytes())
                .await
                .map_err(|_| RemoteShellIntegrationError::WriteFailed)?;
        }
    }
    if delete_owned_files {
        match sftp.delete_recursive(&layout.integration_directory).await {
            Ok(_) | Err(SftpError::FileNotFound(_) | SftpError::DirectoryNotFound(_)) => {}
            Err(_) => return Err(RemoteShellIntegrationError::RemoveFailed),
        }
    }
    let integration_file_exists = !delete_owned_files
        && read_optional_text(sftp, &layout.integration_file)
            .await?
            .is_some();
    let state = if delete_owned_files || !integration_file_exists {
        RemoteShellIntegrationState::NotInstalled
    } else {
        RemoteShellIntegrationState::FilesOnly
    };
    Ok(status_from_layout(
        layout,
        state,
        startup_files.into_iter().map(|file| file.path).collect(),
    ))
}

fn integration_layout(
    fallback_home: &str,
    remote_env: Option<&RemoteEnvInfo>,
) -> Result<RemoteShellIntegrationLayout, RemoteShellIntegrationError> {
    let remote_env = remote_env.ok_or(RemoteShellIntegrationError::EnvironmentUnavailable)?;
    let home = remote_env
        .home
        .as_deref()
        .unwrap_or(fallback_home)
        .trim_end_matches(['/', '\\'])
        .to_string();
    if home.is_empty() {
        return Err(RemoteShellIntegrationError::HomeUnavailable);
    }
    let detected_shell = remote_env
        .shell
        .as_deref()
        .filter(|shell| !shell.trim().is_empty())
        .ok_or(RemoteShellIntegrationError::EnvironmentUnavailable)?;
    let shell = detect_remote_shell(Some(detected_shell))
        .ok_or(RemoteShellIntegrationError::UnsupportedShell)?;
    let integration_directory = join_remote(&home, REMOTE_SHELL_INTEGRATION_RELATIVE_DIR);
    let integration_file = join_remote(&integration_directory, shell.integration_file_name());
    let startup_file = startup_file_path(shell, remote_env, &home);
    Ok(RemoteShellIntegrationLayout {
        shell,
        home,
        integration_directory,
        integration_file,
        startup_file,
    })
}

fn status_from_layout(
    layout: RemoteShellIntegrationLayout,
    state: RemoteShellIntegrationState,
    startup_files: Vec<String>,
) -> RemoteShellIntegrationStatus {
    RemoteShellIntegrationStatus {
        shell: layout.shell,
        state,
        integration_directory: layout.integration_directory,
        integration_file: layout.integration_file,
        startup_files,
    }
}

fn has_newer_integration_version(content: &str) -> bool {
    integration_versions(content).any(|version| version > REMOTE_SHELL_INTEGRATION_VERSION)
}

fn integration_versions(content: &str) -> impl Iterator<Item = u32> + '_ {
    content.lines().filter_map(|line| {
        let line = line.trim();
        let version = line
            .strip_prefix("# oxideterm-shell-integration-version: ")
            .or_else(|| line.strip_prefix("# OxideTerm remote shell integration v"))
            .or_else(|| line.strip_prefix("Version: "));
        version.and_then(|version| version.trim_end_matches('.').trim().parse::<u32>().ok())
    })
}

fn detect_remote_shell(shell: Option<&str>) -> Option<RemoteShellKind> {
    let shell = shell?.trim().to_ascii_lowercase().replace('\\', "/");
    let executable = shell.rsplit('/').next().unwrap_or(&shell);
    let executable = executable.trim_end_matches(".exe");
    if executable.starts_with("powershell") || executable.starts_with("pwsh") {
        Some(RemoteShellKind::PowerShell)
    } else if executable == "bash" || executable.starts_with("bash ") {
        Some(RemoteShellKind::Bash)
    } else if executable == "zsh" || executable.starts_with("zsh ") {
        Some(RemoteShellKind::Zsh)
    } else if executable == "fish" || executable.starts_with("fish ") {
        Some(RemoteShellKind::Fish)
    } else if executable == "nu" || executable == "nushell" || executable.starts_with("nushell ") {
        Some(RemoteShellKind::Nushell)
    } else {
        None
    }
}

async fn read_startup_files(
    sftp: &SftpSession,
    layout: &RemoteShellIntegrationLayout,
    removing: bool,
) -> Result<Vec<RemoteShellStartupFile>, RemoteShellIntegrationError> {
    let mut files = vec![RemoteShellStartupFile {
        path: layout.startup_file.clone(),
        content: read_optional_text(sftp, &layout.startup_file)
            .await?
            .map(Zeroizing::new),
    }];
    if layout.shell == RemoteShellKind::Bash {
        // sshd starts a login shell. Bash reads the first existing login file,
        // not .bashrc, unless the user's profile happens to source it.
        // Also include any subsequent login file (notably ~/.profile) that
        // already carries a managed block so upgrades always replace legacy
        // unguarded references read by POSIX /bin/sh desktop sessions.
        let mut selected_primary = false;
        for name in [".bash_profile", ".bash_login", ".profile"] {
            let path = join_remote(&layout.home, name);
            let content = read_optional_text(sftp, &path).await?.map(Zeroizing::new);
            let has_managed_block = content
                .as_deref()
                .is_some_and(|text| !complete_managed_blocks(text).is_empty());
            if removing {
                if content.is_some() {
                    files.push(RemoteShellStartupFile { path, content });
                }
            } else if !selected_primary && (content.is_some() || name == ".profile") {
                selected_primary = true;
                files.push(RemoteShellStartupFile { path, content });
            } else if has_managed_block {
                files.push(RemoteShellStartupFile { path, content });
            }
        }
    }
    Ok(files)
}

fn startup_file_path(shell: RemoteShellKind, remote_env: &RemoteEnvInfo, home: &str) -> String {
    match shell {
        RemoteShellKind::Bash => join_remote(home, ".bashrc"),
        RemoteShellKind::Zsh => {
            join_remote(remote_env.zdotdir.as_deref().unwrap_or(home), ".zshrc")
        }
        RemoteShellKind::Fish => remote_env.xdg_config_home.as_deref().map_or_else(
            || join_remote(home, ".config/fish/config.fish"),
            |config_home| join_remote(config_home, "fish/config.fish"),
        ),
        RemoteShellKind::Nushell if remote_env.os_type.eq_ignore_ascii_case("macos") => {
            remote_env.xdg_config_home.as_deref().map_or_else(
                || join_remote(home, "Library/Application Support/nushell/config.nu"),
                |config_home| join_remote(config_home, "nushell/config.nu"),
            )
        }
        RemoteShellKind::Nushell if remote_env.os_type.to_ascii_lowercase().contains("windows") => {
            join_remote(home, "AppData/Roaming/nushell/config.nu")
        }
        RemoteShellKind::Nushell => remote_env.xdg_config_home.as_deref().map_or_else(
            || join_remote(home, ".config/nushell/config.nu"),
            |config_home| join_remote(config_home, "nushell/config.nu"),
        ),
        RemoteShellKind::PowerShell
            if remote_env.os_type.to_ascii_lowercase().contains("windows") =>
        {
            let profile_directory = if remote_env.shell.as_deref().is_some_and(|shell| {
                let executable = shell.trim().to_ascii_lowercase().replace('\\', "/");
                let executable = executable.rsplit('/').next().unwrap_or(&executable);
                executable.starts_with("powershell")
            }) {
                "Documents/WindowsPowerShell/Microsoft.PowerShell_profile.ps1"
            } else {
                "Documents/PowerShell/Microsoft.PowerShell_profile.ps1"
            };
            join_remote(home, profile_directory)
        }
        RemoteShellKind::PowerShell => {
            join_remote(home, ".config/powershell/Microsoft.PowerShell_profile.ps1")
        }
    }
}

fn integration_files() -> [(&'static str, Cow<'static, str>); 9] {
    [
        ("README.txt", REMOTE_INTEGRATION_README),
        ("bash.sh", BASH_INTEGRATION),
        ("bash-hooks.bash", BASH_HOOKS_INTEGRATION),
        ("zsh.zsh", ZSH_INTEGRATION),
        ("fish.fish", FISH_INTEGRATION),
        ("nushell.nu", NUSHELL_INTEGRATION),
        ("powershell.ps1", POWERSHELL_INTEGRATION),
        ("oxideterm-free-type.vim", VIM_FREE_TYPE_INTEGRATION_SOURCE),
        ("oxideterm-free-type.el", EMACS_FREE_TYPE_INTEGRATION_SOURCE),
    ]
    .map(|(name, source)| (name, normalize_integration_script(source)))
}

fn startup_reference(shell: RemoteShellKind) -> String {
    let reference = match shell {
        RemoteShellKind::Bash => {
            // ~/.profile is also sourced by POSIX /bin/sh login wrappers such as
            // Debian's /etc/gdm3/Xsession (dash), including under `set -e`.
            // Use `if ...; then ...; fi` so a non-Bash shell exits with status 0.
            r#"if [ -n "${BASH_VERSION:-}" ] && [ -r "$HOME/.oxideterm/shell-integration/bash.sh" ]; then . "$HOME/.oxideterm/shell-integration/bash.sh"; fi"#
        }
        RemoteShellKind::Zsh => {
            r#"[ -r "$HOME/.oxideterm/shell-integration/zsh.zsh" ] && source "$HOME/.oxideterm/shell-integration/zsh.zsh""#
        }
        RemoteShellKind::Fish => {
            r#"test -r "$HOME/.oxideterm/shell-integration/fish.fish"; and source "$HOME/.oxideterm/shell-integration/fish.fish""#
        }
        RemoteShellKind::Nushell => {
            r#"source ($nu.home-path | path join '.oxideterm' 'shell-integration' 'nushell.nu')"#
        }
        RemoteShellKind::PowerShell => {
            r#". (Join-Path $HOME '.oxideterm/shell-integration/powershell.ps1')"#
        }
    };
    format!(
        "# {MANAGED_BLOCK_START}\n# oxideterm-shell-integration-version: {REMOTE_SHELL_INTEGRATION_VERSION}\n{reference}\n# {MANAGED_BLOCK_END}"
    )
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ManagedBlockSpan {
    start: usize,
    end: usize,
}

fn install_managed_block(content: &str, block: &str) -> String {
    let spans = complete_managed_blocks(content);
    if spans.is_empty() {
        return append_complete_block(content, block);
    };
    let first = spans[0];
    let mut updated = String::with_capacity(content.len());
    updated.push_str(&content[..first.start]);
    updated.push_str(block);
    updated.push('\n');
    let mut cursor = first.end;
    for span in spans.iter().skip(1) {
        updated.push_str(&content[cursor..span.start]);
        cursor = span.end;
    }
    updated.push_str(&content[cursor..]);
    updated
}

fn append_complete_block(content: &str, block: &str) -> String {
    let trimmed = content.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        format!("{block}\n")
    } else {
        format!("{trimmed}\n\n{block}\n")
    }
}

fn remove_managed_block(content: &str) -> String {
    let spans = complete_managed_blocks(content);
    if spans.is_empty() {
        return content.to_string();
    }
    let mut updated = String::with_capacity(content.len());
    let mut cursor = 0;
    for span in spans {
        let start = if content[cursor..span.start].ends_with("\n\n") {
            span.start.saturating_sub(1)
        } else {
            span.start
        };
        updated.push_str(&content[cursor..start]);
        cursor = span.end;
    }
    updated.push_str(&content[cursor..]);
    updated
}

fn complete_managed_blocks(content: &str) -> Vec<ManagedBlockSpan> {
    let start_marker = format!("# {MANAGED_BLOCK_START}");
    let end_marker = format!("# {MANAGED_BLOCK_END}");
    let mut spans = Vec::new();
    let mut pending_start = None;
    let mut offset = 0;
    for line in content.split_inclusive('\n') {
        let normalized = line.trim_end_matches(['\r', '\n']).trim();
        if normalized == start_marker {
            // A later start marker supersedes an incomplete earlier marker so
            // repair never consumes unrelated text between malformed blocks.
            pending_start = Some(offset);
        } else if normalized == end_marker
            && let Some(start) = pending_start.take()
        {
            spans.push(ManagedBlockSpan {
                start,
                end: offset + line.len(),
            });
        }
        offset += line.len();
    }
    spans
}

async fn read_optional_text(
    sftp: &SftpSession,
    path: &str,
) -> Result<Option<String>, RemoteShellIntegrationError> {
    match sftp.read_file_bytes(path).await {
        Ok(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| RemoteShellIntegrationError::InvalidText),
        Err(SftpError::FileNotFound(_) | SftpError::DirectoryNotFound(_)) => Ok(None),
        Err(_) => Err(RemoteShellIntegrationError::ReadFailed),
    }
}

async fn ensure_remote_directory(
    sftp: &SftpSession,
    path: &str,
) -> Result<(), RemoteShellIntegrationError> {
    match sftp.stat(path).await {
        Ok(info) if info.file_type == oxideterm_ssh::FileType::Directory => return Ok(()),
        Ok(_) => return Err(RemoteShellIntegrationError::WriteFailed),
        Err(SftpError::FileNotFound(_) | SftpError::DirectoryNotFound(_)) => {}
        Err(_) => return Err(RemoteShellIntegrationError::WriteFailed),
    }
    if let Some(parent) = remote_parent(path) {
        Box::pin(ensure_remote_directory(sftp, &parent)).await?;
    }
    match sftp.mkdir(path).await {
        Ok(()) => Ok(()),
        Err(_) => match sftp.stat(path).await {
            Ok(info) if info.file_type == oxideterm_ssh::FileType::Directory => Ok(()),
            _ => Err(RemoteShellIntegrationError::WriteFailed),
        },
    }
}

fn join_remote(base: &str, relative: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches(['/', '\\']),
        relative.trim_start_matches(['/', '\\']).replace('\\', "/")
    )
}

fn remote_parent(path: &str) -> Option<String> {
    let normalized = path.replace('\\', "/");
    let (parent, _) = normalized.rsplit_once('/')?;
    (!parent.is_empty() && !parent.ends_with(':')).then(|| parent.to_string())
}

const REMOTE_INTEGRATION_README: &str = r#"OxideTerm Remote Shell Integration
=====================================

Version: 8
Directory protocol: OSC 7
Command boundary protocol: OSC 133
Private editor protocol: OSC 7719 v3

These hooks report the working directory and host via OSC 7. OxideTerm
enables command boundary markers only when the server accepts the per-channel
capability marker. Fish 4 and Nushell can also emit native command markers
independently of OxideTerm. These signals are not an authentication boundary.

The active shell startup file contains a clearly marked OxideTerm reference.
Use OxideTerm Settings > Terminal > Awareness & Integration to inspect, repair,
or remove the reference and these files.

The same directory contains optional Free Type Mode adapters for Vim, Neovim,
and Emacs. Their paths are exported only when the SSH server accepts OxideTerm's
per-channel capability marker. The adapters suppress private OSC inside tmux,
GNU screen, and Zellij because one shared pane cannot isolate output by attached
terminal client. Load the matching adapter explicitly from your editor
configuration to enable full-screen editor integration.
"#;

// Keep bash.sh strictly POSIX /bin/sh parse-safe so legacy unguarded
// `. "$HOME/.oxideterm/shell-integration/bash.sh"` lines in ~/.profile never
// abort dash/sh desktop session startup (e.g. Debian /etc/gdm3/Xsession) with
// a parse-time syntax error on Bash array expressions.
const BASH_INTEGRATION: &str = r#"# OxideTerm remote shell integration v8.
[ -n "${BASH_VERSION:-}" ] || return 0 2>/dev/null || exit 0
if [ -r "$HOME/.oxideterm/shell-integration/bash-hooks.bash" ]; then . "$HOME/.oxideterm/shell-integration/bash-hooks.bash"; fi
"#;

const BASH_HOOKS_INTEGRATION: &str = concat!(
    r#"# OxideTerm remote shell integration v8.
# Keep cwd tracking available even if the server rejects the session marker.
if [ -n "${LC_OXIDETERM_SESSION:-}" ] || [ "${OXIDETERM_PRIVATE_OSC:-}" = 1 ]; then
  export OXIDETERM_PRIVATE_OSC=1
  export OXIDETERM_VIM_INTEGRATION="$HOME/.oxideterm/shell-integration/oxideterm-free-type.vim"
  export OXIDETERM_EMACS_INTEGRATION="$HOME/.oxideterm/shell-integration/oxideterm-free-type.el"
fi
unset LC_OXIDETERM_SESSION
if [[ ${__oxideterm_cwd_hooks:-0} != 1 ]]; then
__oxideterm_pct() {
  printf '%s' "$1" | od -An -tx1 -v | tr -d ' \n' | sed 's/../%&/g'
}
__oxideterm_pct_path() {
  __oxideterm_pct "$1" | sed 's|%2f|/|g'
}
__oxideterm_emit_remote_metadata() {
  __oxideterm_cwd=$(pwd -P 2>/dev/null || pwd 2>/dev/null) || return
  __oxideterm_host=${HOSTNAME:-$(hostname 2>/dev/null || printf '')}
  __oxideterm_host=$(printf '%s' "$__oxideterm_host" | tr -cd 'A-Za-z0-9._-')
  [ -n "$__oxideterm_host" ] || __oxideterm_host=localhost
  printf '\033]7;file://%s%s\007' "$__oxideterm_host" "$(__oxideterm_pct_path "$__oxideterm_cwd")"
}
__oxideterm_prompt_hook() {
  declare -F __oxideterm_emit_remote_metadata >/dev/null 2>&1 && __oxideterm_emit_remote_metadata
}
__oxideterm_hook_name=__oxideterm_prompt_hook
if declare -p PROMPT_COMMAND 2>/dev/null | grep -Eq '^declare -[A-Za-z]*a'; then
  __oxideterm_prompt_commands=()
  __oxideterm_hook_found=0
  for __oxideterm_prompt_command in "${PROMPT_COMMAND[@]}"; do
    case "$__oxideterm_prompt_command" in
      __oxideterm_emit_remote_metadata|__oxideterm_prompt_hook) ;;
      *)
        __oxideterm_prompt_commands+=("$__oxideterm_prompt_command")
        [ "$__oxideterm_prompt_command" = "$__oxideterm_hook_name" ] && __oxideterm_hook_found=1
        ;;
    esac
  done
  [ "$__oxideterm_hook_found" -eq 1 ] || __oxideterm_prompt_commands+=("$__oxideterm_hook_name")
  PROMPT_COMMAND=("${__oxideterm_prompt_commands[@]}")
  unset __oxideterm_prompt_commands __oxideterm_prompt_command __oxideterm_hook_found
else
  case ";${PROMPT_COMMAND-};" in
    *";__oxideterm_prompt_hook;"*) ;;
    *) PROMPT_COMMAND="__oxideterm_prompt_hook${PROMPT_COMMAND:+;$PROMPT_COMMAND}" ;;
  esac
fi
unset __oxideterm_hook_name
__oxideterm_cwd_hooks=1
fi
[ "${OXIDETERM_PRIVATE_OSC:-}" = 1 ] || return 0
"#,
    include_str!("shell_integration/bash.sh")
);

const ZSH_INTEGRATION: &str = concat!(
    "# OxideTerm remote shell integration v8.\n",
    "# Keep cwd tracking available even if the server rejects the session marker.\n",
    "if [ -n \"${LC_OXIDETERM_SESSION:-}\" ] || [ \"${OXIDETERM_PRIVATE_OSC:-}\" = 1 ]; then\n  export OXIDETERM_PRIVATE_OSC=1\n  export OXIDETERM_VIM_INTEGRATION=\"$HOME/.oxideterm/shell-integration/oxideterm-free-type.vim\"\n  export OXIDETERM_EMACS_INTEGRATION=\"$HOME/.oxideterm/shell-integration/oxideterm-free-type.el\"\nfi\n",
    "unset LC_OXIDETERM_SESSION\n",
    "__oxideterm_pct() {\n  printf '%s' \"$1\" | od -An -tx1 -v | tr -d ' \\n' | sed 's/../%&/g'\n}\n",
    "__oxideterm_pct_path() {\n  __oxideterm_pct \"$1\" | sed 's|%2f|/|g'\n}\n",
    "__oxideterm_emit_remote_metadata() {\n  __oxideterm_cwd=$(pwd -P 2>/dev/null || pwd 2>/dev/null) || return\n  __oxideterm_host=${HOSTNAME:-$(hostname 2>/dev/null || printf '')}\n  __oxideterm_host=$(printf '%s' \"$__oxideterm_host\" | tr -cd 'A-Za-z0-9._-')\n  [ -n \"$__oxideterm_host\" ] || __oxideterm_host=localhost\n  printf '\\033]7;file://%s%s\\007' \"$__oxideterm_host\" \"$(__oxideterm_pct_path \"$__oxideterm_cwd\")\"\n}\n",
    "autoload -Uz add-zsh-hook\nadd-zsh-hook -d precmd __oxideterm_emit_remote_metadata 2>/dev/null\nadd-zsh-hook precmd __oxideterm_emit_remote_metadata\n",
    "[ \"${OXIDETERM_PRIVATE_OSC:-}\" = 1 ] || return 0\n",
    include_str!("shell_integration/zsh.zsh"),
);

const FISH_INTEGRATION: &str = concat!(
    r#"# OxideTerm remote shell integration v8.
# Keep cwd tracking available even if the server rejects the session marker.
set -l __oxideterm_private_session 0
if set -q LC_OXIDETERM_SESSION; and test -n "$LC_OXIDETERM_SESSION"
    set __oxideterm_private_session 1
else if set -q OXIDETERM_PRIVATE_OSC; and test "$OXIDETERM_PRIVATE_OSC" = 1
    set __oxideterm_private_session 1
end
if test "$__oxideterm_private_session" = 1
    set -gx OXIDETERM_PRIVATE_OSC 1
    set -gx OXIDETERM_VIM_INTEGRATION "$HOME/.oxideterm/shell-integration/oxideterm-free-type.vim"
    set -gx OXIDETERM_EMACS_INTEGRATION "$HOME/.oxideterm/shell-integration/oxideterm-free-type.el"
end
set -e LC_OXIDETERM_SESSION
set -e __oxideterm_private_session
function __oxideterm_pct
    command printf '%s' "$argv[1]" | command od -An -tx1 -v | command tr -d ' \n' | command sed 's/../%&/g'
end
function __oxideterm_pct_path
    __oxideterm_pct "$argv[1]" | string replace -a '%2f' '/'
end
function __oxideterm_emit_remote_metadata --on-event fish_prompt
    set -l __oxideterm_cwd (pwd -P 2>/dev/null; or pwd 2>/dev/null)
    set -l __oxideterm_host "$HOSTNAME"
    test -n "$__oxideterm_host"; or set __oxideterm_host (hostname 2>/dev/null; or command printf '')
    set __oxideterm_host (command printf '%s' "$__oxideterm_host" | command tr -cd 'A-Za-z0-9._-')
    test -n "$__oxideterm_host"; or set __oxideterm_host localhost
    command printf '\033]7;file://%s%s\007' "$__oxideterm_host" (__oxideterm_pct_path "$__oxideterm_cwd")
end
set -q OXIDETERM_PRIVATE_OSC; and test "$OXIDETERM_PRIVATE_OSC" = 1; or return 0
"#,
    include_str!("shell_integration/fish.fish")
);

const NUSHELL_INTEGRATION: &str = r#"# OxideTerm remote shell integration v8.
# Configure native command markers without changing the user's unmarked shell.
let __oxideterm_private_session = (($env.LC_OXIDETERM_SESSION? | default '') != '') or (($env.OXIDETERM_PRIVATE_OSC? | default '') == '1')
if $__oxideterm_private_session {
    $env.OXIDETERM_PRIVATE_OSC = '1'
    $env.OXIDETERM_VIM_INTEGRATION = ($nu.home-path | path join '.oxideterm' 'shell-integration' 'oxideterm-free-type.vim')
    $env.OXIDETERM_EMACS_INTEGRATION = ($nu.home-path | path join '.oxideterm' 'shell-integration' 'oxideterm-free-type.el')
}
hide-env --ignore-errors LC_OXIDETERM_SESSION
let __oxideterm_integration_type = ($env.config.shell_integration? | describe)
if ($__oxideterm_integration_type | str starts-with 'record') {
    $env.config.shell_integration.osc7 = true
    if $__oxideterm_private_session {
        $env.config.shell_integration.osc133 = true
    }
} else if $__oxideterm_integration_type == 'bool' {
    # Before 0.94, one setting controls both directory and command markers.
    if $__oxideterm_private_session {
        $env.config.shell_integration = true
    } else if (not $env.config.shell_integration) and (($env.__OXIDETERM_CWD_HOOK_PID? | default '') != ($nu.pid | into string)) {
        let prior = ($env.config.hooks.pre_prompt? | default [])
        let hooks = if ($prior | describe | str starts-with 'list') { $prior } else { [$prior] }
        $env.config.hooks.pre_prompt = ($hooks | append {||
            let raw_path = ((pwd) | str replace -a '\' '/')
            let path = if ($raw_path | str starts-with '/') { $raw_path } else { '/' + $raw_path }
            let hostname = (sys | get host.hostname | default '' | str replace -ar '[^A-Za-z0-9._-]' '')
            let host = if ($hostname | is-empty) { 'localhost' } else { $hostname }
            print -n $"\u{1b}]7;file://($host)($path | url encode)\u{7}"
        })
        $env.__OXIDETERM_CWD_HOOK_PID = ($nu.pid | into string)
    }
}
"#;

const POWERSHELL_INTEGRATION: &str = concat!(
    r#"# OxideTerm remote shell integration v8.
# Keep cwd tracking available even if the server rejects the session marker.
if ($env:LC_OXIDETERM_SESSION -or $env:OXIDETERM_PRIVATE_OSC -eq '1') {
    $env:OXIDETERM_PRIVATE_OSC = '1'
    $env:OXIDETERM_VIM_INTEGRATION = Join-Path $HOME '.oxideterm/shell-integration/oxideterm-free-type.vim'
    $env:OXIDETERM_EMACS_INTEGRATION = Join-Path $HOME '.oxideterm/shell-integration/oxideterm-free-type.el'
}
Remove-Item Env:LC_OXIDETERM_SESSION -ErrorAction SilentlyContinue
if (-not $global:__oxideterm_shell_integration_v4) {
    $global:__oxideterm_shell_integration_v4 = $true
    $legacyPrompt = Get-Variable -Name __oxideterm_original_prompt -Scope Script -ErrorAction SilentlyContinue
    # Reuse the pre-v3 prompt when a repaired profile is reloaded in place;
    # chaining the v3 OxideTerm wrapper would recurse through the same variable.
    $script:__oxideterm_v4_original_prompt = if ($global:__oxideterm_shell_integration_v3 -and $legacyPrompt) { $legacyPrompt.Value } elseif (Test-Path Function:\prompt) { (Get-Command prompt).ScriptBlock } else { $null }
    Remove-Variable legacyPrompt -ErrorAction SilentlyContinue
    function global:__oxideterm_pct {
        param([string]$Value)
        -join ([System.Text.Encoding]::UTF8.GetBytes($Value) | ForEach-Object { '%' + $_.ToString('x2') })
    }
    function global:__oxideterm_pct_path {
        param([string]$Value)
        (__oxideterm_pct ($Value -replace '\\', '/')) -replace '%2f', '/'
    }
    function global:__oxideterm_emit_remote_metadata {
        $location = Get-Location
        $cwd = if ($location.ProviderPath) { $location.ProviderPath } else { $location.Path }
        $hostName = if ($env:HOSTNAME) { $env:HOSTNAME } elseif ($env:COMPUTERNAME) { $env:COMPUTERNAME } else { [System.Net.Dns]::GetHostName() }
        $hostName = [Regex]::Replace($hostName, '[^A-Za-z0-9._-]', '')
        if (-not $hostName) { $hostName = 'localhost' }
        $uriPath = $cwd -replace '\\', '/'
        if ($uriPath -match '^[A-Za-z]:/') { $uriPath = '/' + $uriPath }
        [Console]::Out.Write("$([char]27)]7;file://$hostName$(__oxideterm_pct_path $uriPath)$([char]7)")
    }
    function global:prompt {
        $lastSucceeded = $?
        __oxideterm_emit_remote_metadata
        if ($script:__oxideterm_v4_original_prompt) {
            if (-not $lastSucceeded) { Write-Error 'Command failed.' -ErrorAction Ignore }
            $script:__oxideterm_v4_original_prompt.Invoke()
        } else { "PS $($executionContext.SessionState.Path.CurrentLocation)$('>' * ($nestedPromptLevel + 1)) " }
    }
}
"#,
    "if ($env:OXIDETERM_PRIVATE_OSC -ne '1') { return }\n",
    include_str!("shell_integration/powershell.ps1")
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_failures_distinguish_missing_detection_from_unsupported_shell_without_remote_content()
    {
        assert_eq!(
            integration_layout("/home/alice", None).unwrap_err(),
            RemoteShellIntegrationError::EnvironmentUnavailable
        );
        let mut env = RemoteEnvInfo::unknown();
        env.home = Some("/home/alice".to_string());
        for (shell, expected) in [
            (None, RemoteShellIntegrationError::EnvironmentUnavailable),
            (
                Some(" "),
                RemoteShellIntegrationError::EnvironmentUnavailable,
            ),
            (
                Some("/private/secret-token/tcsh"),
                RemoteShellIntegrationError::UnsupportedShell,
            ),
        ] {
            env.shell = shell.map(str::to_string);
            assert_eq!(
                integration_layout("/fallback", Some(&env)).unwrap_err(),
                expected
            );
        }
        env.shell = Some("/bin/bash".to_string());
        env.home = None;
        assert_eq!(
            integration_layout("", Some(&env)).unwrap_err(),
            RemoteShellIntegrationError::HomeUnavailable
        );
        let layout = integration_layout("/fallback", Some(&env)).unwrap();
        assert_eq!(layout.shell, RemoteShellKind::Bash);
        assert_eq!(layout.startup_file, "/fallback/.bashrc");
    }

    #[test]
    fn shell_detection_accepts_paths_and_windows_version_labels() {
        assert_eq!(
            detect_remote_shell(Some("/bin/bash")),
            Some(RemoteShellKind::Bash)
        );
        assert_eq!(
            detect_remote_shell(Some("/usr/bin/fish")),
            Some(RemoteShellKind::Fish)
        );
        assert_eq!(
            detect_remote_shell(Some("PowerShell 7.5.2")),
            Some(RemoteShellKind::PowerShell)
        );
        assert_eq!(detect_remote_shell(Some("/bin/tcsh")), None);
    }

    #[test]
    fn managed_startup_blocks_preserve_user_content_during_install_upgrade_and_removal() {
        for (content, expected) in [
            (
                "# oxideterm-shell-integration-version: 4\nsource old",
                vec![4],
            ),
            ("# OxideTerm remote shell integration v5.\n", vec![5]),
            ("Version: 6\n", vec![6]),
            ("source old\n", vec![]),
        ] {
            assert_eq!(integration_versions(content).collect::<Vec<_>>(), expected);
        }
        let incomplete = format!(
            "echo '# {MANAGED_BLOCK_START}'\n# {MANAGED_BLOCK_START}\nlegacy without end\n"
        );
        let old = format!("# {MANAGED_BLOCK_START}\nold\n# {MANAGED_BLOCK_END}\n");
        let old_block = format!(
            "# {MANAGED_BLOCK_START}\n# oxideterm-shell-integration-version: 6\nlegacy source\n# {MANAGED_BLOCK_END}"
        );
        for (shell, original, prefix, suffix, removed) in [
            (
                RemoteShellKind::Bash,
                "export EDITOR=vim\n".to_string(),
                "export EDITOR=vim\n\n".to_string(),
                "",
                "export EDITOR=vim\n".to_string(),
            ),
            (
                RemoteShellKind::Zsh,
                incomplete.clone(),
                format!("{incomplete}\n"),
                "",
                incomplete,
            ),
            (
                RemoteShellKind::Fish,
                format!("head\n{old}middle\n{old}tail\n"),
                "head\n".to_string(),
                "middle\ntail\n",
                "head\nmiddle\ntail\n".to_string(),
            ),
            (
                RemoteShellKind::Bash,
                format!("before\n{old_block}\nafter\n"),
                "before\n".to_string(),
                "after\n",
                "before\nafter\n".to_string(),
            ),
        ] {
            let block = startup_reference(shell);
            assert_eq!(
                integration_versions(&block).collect::<Vec<_>>(),
                vec![REMOTE_SHELL_INTEGRATION_VERSION]
            );
            let expected = format!("{prefix}{block}\n{suffix}");
            let installed = install_managed_block(&original, &block);
            assert_eq!(installed, expected, "{original:?}");
            assert_eq!(install_managed_block(&installed, &block), expected);
            assert_eq!(remove_managed_block(&installed), removed, "{original:?}");
        }
    }

    #[test]
    fn remote_integration_scripts_use_lf() {
        assert_eq!(
            integration_files().map(|(name, _)| name),
            [
                "README.txt",
                "bash.sh",
                "bash-hooks.bash",
                "zsh.zsh",
                "fish.fish",
                "nushell.nu",
                "powershell.ps1",
                "oxideterm-free-type.vim",
                "oxideterm-free-type.el",
            ]
        );
        for (name, content) in integration_files() {
            assert!(
                !content.as_bytes().contains(&b'\r'),
                "{name} contains a carriage return"
            );
            if !name.starts_with("oxideterm-free-type") {
                assert_eq!(
                    integration_versions(&content).collect::<Vec<_>>(),
                    vec![REMOTE_SHELL_INTEGRATION_VERSION],
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn repair_old_crlf_reference_preserves_surrounding_user_bytes() {
        let original = concat!(
            "export EDITOR=vim\r\n",
            "# >>> OxideTerm remote shell integration >>>\r\n",
            "# oxideterm-shell-integration-version: 5\r\n",
            "source old\r\n",
            "# <<< OxideTerm remote shell integration <<<\r\n",
            "printf 'user\\r\\n'\r\n",
        );
        let installed = install_managed_block(original, &startup_reference(RemoteShellKind::Bash));
        assert_eq!(
            installed,
            concat!(
                "export EDITOR=vim\r\n",
                "# >>> OxideTerm remote shell integration >>>\n",
                "# oxideterm-shell-integration-version: 8\n",
                "if [ -n \"${BASH_VERSION:-}\" ] && [ -r \"$HOME/.oxideterm/shell-integration/bash.sh\" ]; then . \"$HOME/.oxideterm/shell-integration/bash.sh\"; fi\n",
                "# <<< OxideTerm remote shell integration <<<\n",
                "printf 'user\\r\\n'\r\n",
            )
        );
        assert_eq!(
            remove_managed_block(&installed),
            "export EDITOR=vim\r\nprintf 'user\\r\\n'\r\n"
        );
        assert!(
            integration_versions(original)
                .all(|version| version < REMOTE_SHELL_INTEGRATION_VERSION)
        );
        assert!(has_newer_integration_version(
            "# OxideTerm remote shell integration v9.\r\n"
        ));
    }

    #[test]
    fn remote_package_contains_exact_editor_adapter_sources() {
        let files = integration_files();
        assert!(files.contains(&(
            "oxideterm-free-type.vim",
            normalize_integration_script(VIM_FREE_TYPE_INTEGRATION_SOURCE)
        )));
        assert!(files.contains(&(
            "oxideterm-free-type.el",
            normalize_integration_script(EMACS_FREE_TYPE_INTEGRATION_SOURCE)
        )));
        assert!(REMOTE_INTEGRATION_README.contains("optional Free Type Mode adapters"));
    }

    #[test]
    fn shell_config_paths_honor_zdotdir_and_xdg_config_home() {
        let mut env = RemoteEnvInfo::unknown();
        env.os_type = "Linux".to_string();
        env.zdotdir = Some("/home/alice/.config/zsh".to_string());
        env.xdg_config_home = Some("/home/alice/.config-custom".to_string());
        assert_eq!(
            startup_file_path(RemoteShellKind::Zsh, &env, "/home/alice"),
            "/home/alice/.config/zsh/.zshrc"
        );
        assert_eq!(
            startup_file_path(RemoteShellKind::Fish, &env, "/home/alice"),
            "/home/alice/.config-custom/fish/config.fish"
        );
    }

    #[test]
    fn windows_powershell_profiles_follow_the_detected_shell_family() {
        let mut env = RemoteEnvInfo::unknown();
        env.os_type = "Windows".to_string();
        env.shell = Some("PowerShell 5.1".to_string());
        assert_eq!(
            startup_file_path(RemoteShellKind::PowerShell, &env, "C:/Users/alice"),
            "C:/Users/alice/Documents/WindowsPowerShell/Microsoft.PowerShell_profile.ps1"
        );
        env.shell = Some("pwsh 7.5".to_string());
        assert_eq!(
            startup_file_path(RemoteShellKind::PowerShell, &env, "C:/Users/alice"),
            "C:/Users/alice/Documents/PowerShell/Microsoft.PowerShell_profile.ps1"
        );
    }

    #[test]
    fn powershell_v4_reload_bypasses_the_v3_prompt_wrapper() {
        let script = format!(
            r#"
$script:__oxideterm_original_prompt = {{ 'base-prompt' }}
$script:legacyCalls = 0
$global:__oxideterm_shell_integration_v3 = $true
function global:prompt {{
    $script:legacyCalls += 1
    if ($script:legacyCalls -gt 2) {{ throw 'recursive prompt wrapper' }}
    & $script:__oxideterm_original_prompt
}}
. {{
{POWERSHELL_INTEGRATION}
}}
prompt
"#
        );
        let output = match std::process::Command::new("pwsh")
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &script,
            ])
            .output()
        {
            Ok(output) => output,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(error) => panic!("failed to execute PowerShell integration test: {error}"),
        };

        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("base-prompt"));
        assert_eq!(
            output
                .stdout
                .windows(b"]7;file://".len())
                .filter(|window| *window == b"]7;file://")
                .count(),
            1
        );
    }

    #[cfg(unix)]
    #[test]
    fn bash_remote_startup_gates_command_markers_without_losing_cwd() {
        use std::{
            io::Write,
            process::{Command, Stdio},
        };

        let home = tempfile::tempdir().unwrap();
        let directory = home.path().join(REMOTE_SHELL_INTEGRATION_RELATIVE_DIR);
        std::fs::create_dir_all(&directory).unwrap();
        for (name, script) in integration_files() {
            std::fs::write(directory.join(name), script.as_bytes()).unwrap();
        }
        let block = startup_reference(RemoteShellKind::Bash);
        std::fs::write(home.path().join(".profile"), &block).unwrap();
        let bashrc = home.path().join(".bashrc");
        // Exercise both installed references in one interactive process.
        std::fs::write(&bashrc, format!(". \"$HOME/.profile\"\n{block}\n")).unwrap();

        for marked in [false, true] {
            let mut command = Command::new("bash");
            command
                .args(["--noprofile", "--rcfile"])
                .arg(&bashrc)
                .arg("-i")
                .env("HOME", home.path())
                .env("TERM", "xterm")
                .env_remove("LC_OXIDETERM_SESSION")
                .env_remove("OXIDETERM_PRIVATE_OSC")
                .env_remove("PROMPT_COMMAND")
                .env_remove("PS0")
                .env("PS1", "fixture> ")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            if marked {
                command.env("LC_OXIDETERM_SESSION", "1");
            }
            let mut child = command.spawn().unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(b"false\nexit 0\n")
                .unwrap();
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success());
            let count = |needle: &[u8]| {
                [&output.stdout, &output.stderr]
                    .into_iter()
                    .flat_map(|stream| stream.windows(needle.len()))
                    .filter(|bytes| *bytes == needle)
                    .count()
            };
            assert_eq!(count(b"\x1b]7;file://"), 2, "marked={marked}");
            for (marker, expected) in [
                (b"\x1b]133;A;aid=oxideterm\x07".as_slice(), 2),
                (b"\x1b]133;B;aid=oxideterm\x07", 2),
                (b"\x1b]133;C;aid=oxideterm\x07", 2),
                (b"\x1b]133;D;1;aid=oxideterm\x07", 1),
            ] {
                assert_eq!(
                    count(marker),
                    if marked { expected } else { 0 },
                    "marked={marked}, marker={marker:?}"
                );
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn bash_profile_and_entrypoint_are_safe_under_posix_sh() {
        let home = tempfile::tempdir().unwrap();
        let directory = home.path().join(REMOTE_SHELL_INTEGRATION_RELATIVE_DIR);
        std::fs::create_dir_all(&directory).unwrap();
        for (name, script) in integration_files() {
            std::fs::write(directory.join(name), script.as_bytes()).unwrap();
        }
        let profile = home.path().join(".profile");
        std::fs::write(&profile, startup_reference(RemoteShellKind::Bash)).unwrap();
        let bash_entry = directory.join("bash.sh");

        for path in [&profile, &bash_entry] {
            let syntax = std::process::Command::new("/bin/sh")
                .arg("-n")
                .arg(path)
                .output()
                .expect("/bin/sh should be available for POSIX syntax verification");
            assert!(
                syntax.status.success(),
                "/bin/sh -n failed for {}: {}",
                path.display(),
                String::from_utf8_lossy(&syntax.stderr)
            );
        }

        // Verify both the guarded ~/.profile reference and a legacy unguarded
        // direct source of bash.sh exit cleanly (even under `set -e`) under POSIX /bin/sh.
        for command in [
            ". \"$HOME/.profile\"",
            ". \"$HOME/.oxideterm/shell-integration/bash.sh\"",
        ] {
            let output = std::process::Command::new("/bin/sh")
                .args(["-e", "-c", command])
                .env("HOME", home.path())
                .env_remove("BASH_VERSION")
                .output()
                .expect("/bin/sh should be available for POSIX sourcing verification");
            assert!(
                output.status.success(),
                "/bin/sh failed for `{command}`: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(
                output.stderr.is_empty(),
                "unexpected stderr for `{command}`: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn bash_source_exposes_private_adapters_only_for_marked_sessions() {
        let unmarked_script = format!(
            "unset LC_OXIDETERM_SESSION OXIDETERM_PRIVATE_OSC OXIDETERM_VIM_INTEGRATION OXIDETERM_EMACS_INTEGRATION\n. /dev/stdin <<'OXIDETERM_INTEGRATION'\n{BASH_HOOKS_INTEGRATION}\nOXIDETERM_INTEGRATION\nprintf '%s|%s|%s' \"${{OXIDETERM_PRIVATE_OSC-}}\" \"${{OXIDETERM_VIM_INTEGRATION-}}\" \"${{LC_OXIDETERM_SESSION-}}\""
        );
        let unmarked = std::process::Command::new("bash")
            .args(["--noprofile", "--norc", "-c", &unmarked_script])
            .output()
            .expect("Bash should be available for shell integration tests");
        assert!(unmarked.status.success());
        assert_eq!(String::from_utf8_lossy(&unmarked.stdout), "||");

        let marked_script = format!(
            "HOME=/home/alice\nLC_OXIDETERM_SESSION=1\n. /dev/stdin <<'OXIDETERM_INTEGRATION'\n{BASH_HOOKS_INTEGRATION}\nOXIDETERM_INTEGRATION\nprintf '%s|%s|%s' \"${{OXIDETERM_PRIVATE_OSC-}}\" \"${{OXIDETERM_VIM_INTEGRATION-}}\" \"${{LC_OXIDETERM_SESSION-}}\""
        );
        let marked = std::process::Command::new("bash")
            .args(["--noprofile", "--norc", "-c", &marked_script])
            .output()
            .expect("Bash should be available for shell integration tests");
        assert!(marked.status.success());
        assert_eq!(
            String::from_utf8_lossy(&marked.stdout),
            "1|/home/alice/.oxideterm/shell-integration/oxideterm-free-type.vim|"
        );
    }

    #[cfg(unix)]
    #[test]
    fn bash_source_emits_standard_osc7_with_encoded_path() {
        let script = format!(
            "HOSTNAME='build host'\n. /dev/stdin <<'OXIDETERM_INTEGRATION'\n{BASH_HOOKS_INTEGRATION}\nOXIDETERM_INTEGRATION\ncd /tmp\n__oxideterm_emit_remote_metadata"
        );
        let output = std::process::Command::new("bash")
            .args(["--noprofile", "--norc", "-c", &script])
            .output()
            .expect("Bash should be available for shell integration tests");

        assert!(output.status.success());
        assert!(output.stdout.starts_with(b"\x1b]7;file://buildhost/"));
        assert!(output.stdout.ends_with(b"\x07"));
        assert!(output.stdout.contains(&b'%'));
        assert!(!output.stdout.windows(5).any(|window| window == b"7719;"));
    }

    #[cfg(unix)]
    #[test]
    fn bash_source_keeps_existing_prompt_commands_when_executed() {
        let scalar_script = format!(
            "PROMPT_COMMAND='existing-command'\n. /dev/stdin <<'OXIDETERM_INTEGRATION'\n{BASH_HOOKS_INTEGRATION}\nOXIDETERM_INTEGRATION\nprintf '%s' \"$PROMPT_COMMAND\""
        );
        let scalar = std::process::Command::new("bash")
            .args(["--noprofile", "--norc", "-c", &scalar_script])
            .output()
            .expect("Bash should be available for Shell integration tests");
        assert!(scalar.status.success());
        assert_eq!(
            String::from_utf8_lossy(&scalar.stdout),
            "__oxideterm_prompt_hook;existing-command"
        );

        let array_script = format!(
            "PROMPT_COMMAND=(first-command second-command)\n. /dev/stdin <<'OXIDETERM_INTEGRATION'\n{BASH_HOOKS_INTEGRATION}\nOXIDETERM_INTEGRATION\nprintf '%s\\n' \"${{PROMPT_COMMAND[@]}}\""
        );
        let array = std::process::Command::new("bash")
            .args(["--noprofile", "--norc", "-c", &array_script])
            .output()
            .expect("Bash should be available for Shell integration tests");
        assert!(array.status.success());
        assert_eq!(
            String::from_utf8_lossy(&array.stdout),
            "first-command\nsecond-command\n__oxideterm_prompt_hook\n"
        );
    }
}
