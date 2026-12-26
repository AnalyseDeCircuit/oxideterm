// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Container and Kubernetes Pod filesystem operations (listing, preview read/write,
//! upload/download, and basic mutations) backed by Docker archive streams and
//! argument-safe non-TTY exec calls.

use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};

use bytes::Bytes;
use futures_util::StreamExt;
use tokio::io::AsyncWriteExt;

use crate::types::{ContainerConnectionConfig, ContainerError, EngineTarget};

const MAX_TAR_OVERHEAD_BYTES: usize = 64 * 1024;
const LIST_DIR_SCRIPT: &str = "LC_ALL=C; cd -- \"$1\" 2>/dev/null || exit 1; pwd; ls -la -- .";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContainerFileKind {
    File,
    Directory,
    Symlink,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContainerFileEntry {
    pub name: String,
    pub path: String,
    pub kind: ContainerFileKind,
    pub size: u64,
    pub permissions: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContainerFileListing {
    pub cwd: String,
    pub entries: Vec<ContainerFileEntry>,
}

/// Normalizes a container POSIX path, collapsing duplicate separators and
/// resolving `.` and `..` without ever escaping `/`.
pub fn normalize_container_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "." {
        return "/".to_string();
    }
    let mut parts: Vec<&str> = Vec::new();
    for segment in trimmed.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        "/".to_string()
    } else {
        format!("/{}", parts.join("/"))
    }
}

fn split_parent_and_name(path: &str) -> Result<(String, String), ContainerError> {
    let normalized = normalize_container_path(path);
    if normalized == "/" {
        return Err(ContainerError::Exec(
            "Operation is not allowed on container root '/'".to_string(),
        ));
    }
    let Some((parent, name)) = normalized.rsplit_once('/') else {
        return Err(ContainerError::Exec(format!(
            "Invalid container path: {path}"
        )));
    };
    if name.is_empty() || name == "." || name == ".." {
        return Err(ContainerError::Exec(format!(
            "Invalid container path: {path}"
        )));
    }
    let parent = if parent.is_empty() {
        "/".to_string()
    } else {
        parent.to_string()
    };
    Ok((parent, name.to_string()))
}

fn join_container_path(dir: &str, name: &str) -> String {
    if dir == "/" {
        format!("/{name}")
    } else {
        format!("{}/{name}", dir.trim_end_matches('/'))
    }
}

/// Maps a tar header path safely inside `dest_dir`, rejecting traversal (`..`)
/// and rooted/prefixed components.
fn safe_tar_extract_path(dest_dir: &Path, raw_path: &Path, strip_top: bool) -> Option<PathBuf> {
    let mut relative = PathBuf::new();
    let mut skipped_top = !strip_top;
    for component in raw_path.components() {
        match component {
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
            Component::ParentDir => return None,
            Component::Normal(part) => {
                if !skipped_top {
                    skipped_top = true;
                    continue;
                }
                relative.push(part);
            }
        }
    }
    if relative.as_os_str().is_empty() {
        None
    } else {
        Some(dest_dir.join(relative))
    }
}

pub async fn list_container_dir(
    config: &ContainerConnectionConfig,
    path: &str,
) -> Result<ContainerFileListing, ContainerError> {
    let target = normalize_container_path(path);
    let output =
        exec_shell_script(config, LIST_DIR_SCRIPT, &[&target], None, 4 * 1024 * 1024).await?;
    let text = String::from_utf8_lossy(&output);
    let mut lines = text.lines();
    let cwd = lines
        .next()
        .map(normalize_container_path)
        .filter(|dir| !dir.is_empty())
        .unwrap_or(target);
    let rest = lines.collect::<Vec<_>>().join("\n");
    let entries = parse_ls_la_listing(&cwd, &rest);
    Ok(ContainerFileListing { cwd, entries })
}

pub async fn read_container_file(
    config: &ContainerConnectionConfig,
    path: &str,
    max_bytes: usize,
) -> Result<Vec<u8>, ContainerError> {
    let target = normalize_container_path(path);
    match &config.engine {
        EngineTarget::DockerSocket { socket_path } => {
            let docker = crate::engine::connect_daemon(socket_path)?;
            let tar_bytes = collect_docker_archive(
                &docker,
                &config.container_id,
                &target,
                Some(max_bytes.saturating_add(MAX_TAR_OVERHEAD_BYTES)),
            )
            .await?;
            extract_single_file_from_tar(&tar_bytes, max_bytes)
        }
        EngineTarget::Kube { .. } => {
            exec_shell_script(config, "cat -- \"$1\"", &[&target], None, max_bytes).await
        }
    }
}

// Use positional arguments only. EOF on an interrupted exec pipe is not proof
// of a complete write. Keep the old inode visible until size and metadata match.
const POD_WRITE_FILE: &str = r#"
set -eu
target=$1
if [ -L "$target" ]; then
    target=$(readlink -f "$target") || exit 1
    [ -f "$target" ] || exit 1
fi
case "$target" in /*) ;; *) exit 1 ;; esac
parent=${target%/*}
stage=$(mktemp -d "$parent/.oxideterm.XXXXXXXX") || exit 1
trap 'rm -f "$stage/data"; rmdir "$stage"' EXIT
trap 'exit 1' HUP INT TERM
identity() {
    stat -c '%d:%i:%h:%u:%g:%a' "$1" 2>/dev/null || stat -f '%d:%i:%l:%u:%g:%Lp' "$1"
}
original=
if [ -e "$target" ]; then
    [ -f "$target" ] && [ -w "$target" ] && [ ! -L "$target" ] || exit 1
    original=$(identity "$target")
    case "${original#*:*:}" in 1:*:*:*) ;; *) exit 1 ;; esac
    cp -p "$target" "$stage/data"
fi
cat > "$stage/data"
[ "$(wc -c < "$stage/data")" -eq "$2" ] || exit 1
if [ "$target" != "$1" ]; then
    [ -L "$1" ] && [ "$(readlink -f "$1")" = "$target" ] || exit 1
fi
if [ -n "$original" ]; then
    staged=$(identity "$stage/data")
    [ "${staged#*:*:}" = "${original#*:*:}" ] || exit 1
    [ ! -L "$target" ] && [ "$(identity "$target")" = "$original" ] || exit 1
    mv -f "$stage/data" "$target"
else
    [ ! -e "$target" ] && [ ! -L "$target" ] || exit 1
    ln "$stage/data" "$target"
fi
"#;

pub async fn write_container_file(
    config: &ContainerConnectionConfig,
    path: &str,
    bytes: &[u8],
) -> Result<(), ContainerError> {
    let target = normalize_container_path(path);
    match &config.engine {
        EngineTarget::DockerSocket { socket_path } => {
            let (parent, name) = split_parent_and_name(&target)?;
            let tar_bytes = pack_single_file_tar(&name, bytes)?;
            let docker = crate::engine::connect_daemon(socket_path)?;
            docker
                .upload_to_container(
                    &config.container_id,
                    Some(bollard::query_parameters::UploadToContainerOptions {
                        path: parent,
                        ..Default::default()
                    }),
                    bollard::body_full(Bytes::from(tar_bytes)),
                )
                .await
                .map_err(|error| ContainerError::Exec(error.to_string()))
        }
        EngineTarget::Kube { .. } => {
            let _ = exec_shell_script(
                config,
                POD_WRITE_FILE,
                &[&target, &bytes.len().to_string()],
                Some(bytes),
                64 * 1024,
            )
            .await?;
            Ok(())
        }
    }
}

mod transfer;
pub use transfer::{
    download_container_path_to_local, download_with_progress, upload_local_path_to_container,
    upload_with_progress,
};

pub async fn mkdir_container_dir(
    config: &ContainerConnectionConfig,
    path: &str,
) -> Result<(), ContainerError> {
    let target = normalize_container_path(path);
    let _ = exec_shell_script(config, "mkdir -p -- \"$1\"", &[&target], None, 64 * 1024).await?;
    Ok(())
}

pub async fn rename_container_path(
    config: &ContainerConnectionConfig,
    from: &str,
    to: &str,
) -> Result<(), ContainerError> {
    let from = normalize_container_path(from);
    let to = normalize_container_path(to);
    if from == "/" || to == "/" {
        return Err(ContainerError::Exec(
            "Cannot rename container root '/'".to_string(),
        ));
    }
    let _ = exec_shell_script(
        config,
        "mv -- \"$1\" \"$2\"",
        &[&from, &to],
        None,
        64 * 1024,
    )
    .await?;
    Ok(())
}

pub async fn delete_container_path(
    config: &ContainerConnectionConfig,
    path: &str,
) -> Result<u64, ContainerError> {
    let target = normalize_container_path(path);
    if target == "/" {
        return Err(ContainerError::Exec(
            "Refusing to delete container root '/'".to_string(),
        ));
    }
    let _ = exec_shell_script(config, "rm -rf -- \"$1\"", &[&target], None, 64 * 1024).await?;
    Ok(1)
}

async fn exec_shell_script(
    config: &ContainerConnectionConfig,
    script: &str,
    args: &[&str],
    stdin_bytes: Option<&[u8]>,
    max_stdout_bytes: usize,
) -> Result<Vec<u8>, ContainerError> {
    let EngineTarget::DockerSocket { socket_path } = &config.engine else {
        let mut stdin = stdin_bytes;
        let mut output = Vec::new();
        transfer::kube_stream(
            config,
            script,
            args,
            stdin
                .as_mut()
                .map(|s| s as &mut (dyn tokio::io::AsyncRead + Unpin + Send)),
            &mut output,
            max_stdout_bytes,
        )
        .await?;
        return Ok(output);
    };
    let mut last_error = None;
    for shell in ["/bin/sh", "sh"] {
        let mut argv = Vec::with_capacity(args.len() + 4);
        argv.push(shell.to_string());
        argv.push("-c".to_string());
        argv.push(script.to_string());
        argv.push("--".to_string());
        argv.extend(args.iter().map(|arg| (*arg).to_string()));
        match exec_capture_docker(
            socket_path,
            &config.container_id,
            &argv,
            stdin_bytes,
            max_stdout_bytes,
        )
        .await
        {
            Ok(stdout) => return Ok(stdout),
            Err(ContainerError::NoShell(message)) => last_error = Some(message),
            Err(error) => return Err(error),
        }
    }
    Err(ContainerError::NoShell(last_error.unwrap_or_else(|| {
        "POSIX sh is unavailable in this container".to_string()
    })))
}

async fn exec_capture_docker(
    socket_path: &str,
    container_id: &str,
    argv: &[String],
    stdin_bytes: Option<&[u8]>,
    max_stdout_bytes: usize,
) -> Result<Vec<u8>, ContainerError> {
    let docker = crate::engine::connect_daemon(socket_path)?;
    let created = docker
        .create_exec(
            container_id,
            bollard::exec::CreateExecOptions {
                attach_stdin: Some(stdin_bytes.is_some()),
                attach_stdout: Some(true),
                attach_stderr: Some(true),
                tty: Some(false),
                cmd: Some(argv.to_vec()),
                ..Default::default()
            },
        )
        .await
        .map_err(|error| ContainerError::Exec(error.to_string()))?;

    let started = docker
        .start_exec(&created.id, None)
        .await
        .map_err(|error| ContainerError::Exec(error.to_string()))?;

    let bollard::exec::StartExecResults::Attached {
        mut output,
        mut input,
    } = started
    else {
        return Err(ContainerError::Exec(
            "Docker exec did not attach stdout/stderr".to_string(),
        ));
    };

    if let Some(payload) = stdin_bytes {
        input
            .write_all(payload)
            .await
            .map_err(|error| ContainerError::Exec(error.to_string()))?;
        let _ = input.shutdown().await;
    }

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    while let Some(chunk) = output.next().await {
        match chunk {
            Ok(bollard::container::LogOutput::StdOut { message }) => {
                if stdout.len().saturating_add(message.len()) > max_stdout_bytes {
                    return Err(ContainerError::FileTooLarge);
                }
                stdout.extend_from_slice(&message);
            }
            Ok(bollard::container::LogOutput::StdErr { message }) => {
                if stderr.len() < 16 * 1024 {
                    stderr.extend_from_slice(&message);
                }
            }
            Ok(_) => {}
            Err(error) => return Err(ContainerError::Exec(error.to_string())),
        }
    }

    let inspect = docker
        .inspect_exec(&created.id)
        .await
        .map_err(|error| ContainerError::Exec(error.to_string()))?;
    if let Some(code) = inspect.exit_code
        && code != 0
    {
        let detail = String::from_utf8_lossy(&stderr).trim().to_string();
        if crate::types::classify_shell_start_error(&detail)
            == crate::types::ShellFallback::MissingExecutable
        {
            return Err(ContainerError::NoShell(detail));
        }
        return Err(ContainerError::Exec(if detail.is_empty() {
            format!("Container command exited with code {code}")
        } else {
            detail
        }));
    }
    Ok(stdout)
}

async fn collect_docker_archive(
    docker: &bollard::Docker,
    container_id: &str,
    path: &str,
    max_bytes: Option<usize>,
) -> Result<Vec<u8>, ContainerError> {
    let mut stream = docker.download_from_container(
        container_id,
        Some(bollard::query_parameters::DownloadFromContainerOptions {
            path: path.to_string(),
        }),
    );
    let mut tar_bytes = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|error| ContainerError::Exec(error.to_string()))?;
        if let Some(limit) = max_bytes
            && tar_bytes.len().saturating_add(chunk.len()) > limit
        {
            return Err(ContainerError::FileTooLarge);
        }
        tar_bytes.extend_from_slice(&chunk);
    }
    Ok(tar_bytes)
}

fn extract_single_file_from_tar(
    tar_bytes: &[u8],
    max_bytes: usize,
) -> Result<Vec<u8>, ContainerError> {
    let mut archive = tar::Archive::new(Cursor::new(tar_bytes));
    let entries = archive
        .entries()
        .map_err(|error| ContainerError::Exec(format!("Invalid container archive: {error}")))?;
    for entry in entries {
        let mut entry =
            entry.map_err(|error| ContainerError::Exec(format!("Archive entry error: {error}")))?;
        if entry.header().entry_type().is_dir() {
            continue;
        }
        let size = entry.size() as usize;
        if size > max_bytes {
            return Err(ContainerError::FileTooLarge);
        }
        let mut data = Vec::with_capacity(size.min(1024 * 1024));
        entry
            .read_to_end(&mut data)
            .map_err(|error| ContainerError::Exec(format!("Archive read failed: {error}")))?;
        if data.len() > max_bytes {
            return Err(ContainerError::FileTooLarge);
        }
        return Ok(data);
    }
    Err(ContainerError::Exec(
        "Container archive did not contain a readable file".to_string(),
    ))
}

fn pack_single_file_tar(file_name: &str, bytes: &[u8]) -> Result<Vec<u8>, ContainerError> {
    let mut builder = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_gnu();
    header.set_size(bytes.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    builder
        .append_data(&mut header, file_name, Cursor::new(bytes))
        .map_err(|error| ContainerError::Exec(format!("Failed to build archive: {error}")))?;
    builder
        .into_inner()
        .map_err(|error| ContainerError::Exec(format!("Failed to finalize archive: {error}")))
}

/// Parses POSIX `ls -la` output (GNU coreutils, BusyBox/Alpine, BSD) into sorted
/// directory entries. Handles filenames containing spaces and symlink arrows.
pub fn parse_ls_la_listing(dir: &str, output: &str) -> Vec<ContainerFileEntry> {
    let mut entries = Vec::new();
    for raw_line in output.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with("total ") {
            continue;
        }
        let Some(first_char) = line.chars().next() else {
            continue;
        };
        let kind = match first_char {
            'd' => ContainerFileKind::Directory,
            'l' => ContainerFileKind::Symlink,
            '-' => ContainerFileKind::File,
            _ => continue,
        };
        // Split the first 8 whitespace-separated columns (perms, links, owner,
        // group, size, month, day, time/year) while keeping column 9+ verbatim
        // so filenames containing spaces stay intact.
        let mut cursor = line;
        let mut fields = Vec::with_capacity(8);
        for _ in 0..8 {
            cursor = cursor.trim_start_matches([' ', '\t']);
            let Some(end) = cursor.find([' ', '\t']) else {
                fields.clear();
                break;
            };
            fields.push(&cursor[..end]);
            cursor = &cursor[end..];
        }
        if fields.len() < 8 {
            continue;
        }
        let raw_name = cursor.trim_start_matches([' ', '\t']);
        if raw_name.is_empty() {
            continue;
        }
        let name = if kind == ContainerFileKind::Symlink {
            raw_name
                .split_once(" -> ")
                .map_or(raw_name, |(link_name, _)| link_name)
        } else {
            raw_name
        };
        if name == "." || name == ".." || name.is_empty() {
            continue;
        }
        let size = fields[4].parse::<u64>().unwrap_or(0);
        entries.push(ContainerFileEntry {
            name: name.to_string(),
            path: join_container_path(dir, name),
            kind,
            size,
            permissions: Some(fields[0].to_string()),
        });
    }
    entries.sort_by(|a, b| {
        let a_dir = a.kind == ContainerFileKind::Directory;
        let b_dir = b.kind == ContainerFileKind::Directory;
        b_dir
            .cmp(&a_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ls_la_listing_handles_gnu_busybox_spaces_and_symlinks() {
        let sample = "\
total 24
drwxr-xr-x 1 root root 4096 Dec  4 10:00 .
drwxr-xr-x 1 root root 4096 Dec  4 10:00 ..
drwxr-xr-x 2 app  app  4096 Dec  4 10:01 config dir
-rw-r--r-- 1 app  app   512 Dec  4 10:02 app log.txt
lrwxrwxrwx 1 root root   14 Dec  4 10:03 current -> /var/log/today
crw-rw-rw- 1 root root 1, 3 Dec  4 10:04 null
";
        let entries = parse_ls_la_listing("/var", sample);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].name, "config dir");
        assert_eq!(entries[0].path, "/var/config dir");
        assert_eq!(entries[0].kind, ContainerFileKind::Directory);
        assert_eq!(entries[1].name, "app log.txt");
        assert_eq!(entries[1].path, "/var/app log.txt");
        assert_eq!(entries[1].size, 512);
        assert_eq!(entries[1].kind, ContainerFileKind::File);
        assert_eq!(entries[2].name, "current");
        assert_eq!(entries[2].path, "/var/current");
        assert_eq!(entries[2].kind, ContainerFileKind::Symlink);
    }

    #[test]
    fn normalize_and_safe_tar_paths_block_traversal_and_root_split() {
        assert_eq!(normalize_container_path(""), "/");
        assert_eq!(
            normalize_container_path("/etc//nginx/../hosts"),
            "/etc/hosts"
        );
        assert_eq!(normalize_container_path("/../../etc/passwd"), "/etc/passwd");
        assert!(split_parent_and_name("/").is_err());
        assert_eq!(
            split_parent_and_name("/etc/nginx.conf").unwrap(),
            ("/etc".to_string(), "nginx.conf".to_string())
        );

        let dest = Path::new("/tmp/safe-dest");
        assert_eq!(
            safe_tar_extract_path(dest, Path::new("top/sub/file.txt"), true),
            Some(dest.join("sub/file.txt"))
        );
        assert_eq!(
            safe_tar_extract_path(dest, Path::new("top/../../evil.txt"), true),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn pod_save_keeps_previous_file_on_short_input_and_preserves_symlink() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        use std::process::{Command, Stdio};
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("config 'main'");
        let link = directory.path().join("linked config");
        std::fs::write(&file, b"previous").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o640)).unwrap();
        symlink(&file, &link).unwrap();
        let save = |length: &str| {
            let mut child = Command::new("/bin/sh")
                .args(["-c", POD_WRITE_FILE, "--"])
                .arg(&link)
                .arg(length)
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            std::io::Write::write_all(&mut child.stdin.take().unwrap(), b"new").unwrap();
            child.wait().unwrap().success()
        };
        assert!(!save("4"));
        assert_eq!(std::fs::read(&file).unwrap(), b"previous");
        assert!(save("3"));
        assert!(link.is_symlink());
        assert_eq!(std::fs::read(&file).unwrap(), b"new");
        assert_eq!(
            std::fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 2);
    }

    #[test]
    fn tar_helpers_roundtrip_single_file_and_enforce_size_limit() {
        let tar = pack_single_file_tar("nginx.conf", b"worker_processes auto;\n").unwrap();
        let extracted = extract_single_file_from_tar(&tar, 1024).unwrap();
        assert_eq!(extracted, b"worker_processes auto;\n");
        let err = extract_single_file_from_tar(&tar, 4).unwrap_err();
        assert!(matches!(err, ContainerError::FileTooLarge));
    }
}
