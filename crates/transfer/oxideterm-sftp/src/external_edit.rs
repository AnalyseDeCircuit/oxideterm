// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{path::Path, time::Duration};

use crate::SftpRemoteId;

pub const SFTP_EXTERNAL_EDIT_MAX_BYTES: usize = 64 * 1024 * 1024;
pub const SFTP_EXTERNAL_EDIT_DEBOUNCE: Duration = Duration::from_millis(300);

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SftpExternalEditTarget {
    SystemDefault,
    Custom {
        id: String,
        name: String,
        executable: String,
        args: Vec<String>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SftpExternalEditState {
    Downloading,
    Watching,
    Uploading,
    Synced,
    Conflict,
    UploadFailed(String),
    ElevationLost(String),
    Stopped,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SftpExternalEditSessionSnapshot {
    pub session_id: String,
    pub remote_id: SftpRemoteId,
    pub remote_path: String,
    pub file_name: String,
    pub local_path: String,
    pub editor_label: String,
    pub elevated_user: Option<String>,
    pub auto_upload: bool,
    pub state: SftpExternalEditState,
    pub last_synced_at: Option<i64>,
    pub has_unsynced_changes: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExternalEditorCommandPlan {
    pub program: String,
    pub args: Vec<String>,
}

pub fn sanitize_external_edit_filename(remote_path: &str) -> String {
    let name: String = remote_path
        .rsplit('/')
        .next()
        .unwrap_or_default()
        .chars()
        .filter(|c| !c.is_control() && !r#"<>:"/\|?*"#.contains(*c))
        .collect();
    // Windows ignores trailing dots and spaces when resolving path components.
    let name = name.trim_end_matches(['.', ' ']);
    if name.is_empty() {
        return "file".into();
    }
    name.to_owned()
}

pub fn build_external_editor_command(
    target: &SftpExternalEditTarget,
    local_path: &Path,
) -> Result<ExternalEditorCommandPlan, String> {
    build_external_editor_command_for_platform(target, local_path, std::env::consts::OS)
}

pub fn build_external_editor_command_for_platform(
    target: &SftpExternalEditTarget,
    local_path: &Path,
    platform: &str,
) -> Result<ExternalEditorCommandPlan, String> {
    let file = local_path
        .to_str()
        .filter(|path| !path.is_empty() && !path.contains('\0'))
        .ok_or("Invalid external edit path")?;
    let SftpExternalEditTarget::Custom {
        executable, args, ..
    } = target
    else {
        let (program, args) = match platform {
            "macos" => ("open", vec![file.into()]),
            "windows" => {
                // cmd expands variables even inside quotes. Never interpret a remote name.
                if file.contains(['%', '!', '"', '\r', '\n', '&', '|', '<', '>', '^', '(', ')']) {
                    return Err("Unsafe path for Windows start".into());
                }
                (
                    "cmd",
                    vec!["/C".into(), "start".into(), String::new(), file.into()],
                )
            }
            _ => ("xdg-open", vec![file.into()]),
        };
        return Ok(ExternalEditorCommandPlan {
            program: program.into(),
            args,
        });
    };
    if executable.trim().is_empty()
        || executable.contains('\0')
        || args.iter().any(|arg| arg.contains('\0'))
    {
        return Err("Invalid external editor executable or arguments".into());
    }

    let mut expanded: Vec<_> = args.iter().map(|arg| arg.replace("{file}", file)).collect();
    if !args.iter().any(|arg| arg.contains("{file}")) {
        expanded.push(file.into());
    }
    let trimmed_exec = executable.trim_end_matches('/');
    if platform == "macos" && trimmed_exec.to_ascii_lowercase().ends_with(".app") {
        let mut open_args = vec!["-a".into(), trimmed_exec.to_owned()];
        if !args.is_empty() {
            open_args.push("--args".into());
        }
        open_args.extend(expanded);
        return Ok(ExternalEditorCommandPlan {
            program: "open".into(),
            args: open_args,
        });
    }
    Ok(ExternalEditorCommandPlan {
        program: executable.clone(),
        args: expanded,
    })
}

#[cfg(not(target_family = "wasm"))]
pub use native::*;

#[cfg(not(target_family = "wasm"))]
mod native {
    use super::*;
    use crate::{SftpError, SftpSession, content_version};
    use notify::{EventKind, RecursiveMode, Watcher};
    use std::{
        fs,
        io::{self, Write},
        path::PathBuf,
        process::Command,
    };
    use tokio::{io::AsyncReadExt, sync::mpsc};
    use zeroize::Zeroizing;

    pub fn content_changed_from_version(last_version: &str, bytes: &[u8]) -> Option<String> {
        let version = content_version(bytes);
        (last_version != version).then_some(version)
    }

    fn edit_root() -> PathBuf {
        std::env::temp_dir().join("oxideterm-external-edit")
    }

    fn check_private_root(root: &Path) -> io::Result<()> {
        let metadata = root.symlink_metadata()?;
        if !metadata.is_dir() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            // A shared temp directory can contain a root pre-created by another user.
            let owner = tempfile::tempfile()?.metadata()?.uid();
            if metadata.uid() != owner || metadata.mode() & 0o077 != 0 {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
        }
        Ok(())
    }

    pub fn create_secure_edit_dir(session_id: &str) -> Result<PathBuf, SftpError> {
        let root = edit_root();
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };
        match builder.create(&root) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                check_private_root(&root)?
            }
            Err(error) => return Err(error.into()),
        }
        let dir = root.join(sanitize_external_edit_filename(session_id));
        // Never reuse an earlier session's unsynced files.
        builder.create(&dir)?;
        Ok(dir)
    }

    pub fn write_secure_edit_file(path: &Path, bytes: &[u8]) -> Result<(), SftpError> {
        let parent = path
            .parent()
            .ok_or_else(|| SftpError::InvalidPath("Missing edit directory".into()))?;
        let mut file = tempfile::NamedTempFile::new_in(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.as_file()
                .set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        file.write_all(bytes)?;
        file.persist(path).map_err(|error| error.error)?;
        Ok(())
    }

    fn too_large(limit: usize) -> SftpError {
        io::Error::new(
            io::ErrorKind::FileTooLarge,
            format!("External edit exceeds the {limit} byte limit"),
        )
        .into()
    }

    pub async fn download_file_for_external_edit(
        session: &SftpSession,
        remote_path: &str,
        local_path: &Path,
        max_bytes: usize,
    ) -> Result<String, SftpError> {
        let limit = max_bytes.min(SFTP_EXTERNAL_EDIT_MAX_BYTES);
        let (_, total_size, bytes) = session.read_file_range(remote_path, 0, limit).await?;
        if total_size > limit as u64 {
            return Err(too_large(limit));
        }
        if bytes.len() as u64 != total_size {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
        }
        let path = local_path.to_owned();
        tokio::task::spawn_blocking(move || {
            write_secure_edit_file(&path, &bytes)?;
            Ok(content_version(&bytes))
        })
        .await
        .map_err(io::Error::other)?
    }

    pub fn launch_external_editor(plan: &ExternalEditorCommandPlan) -> Result<(), String> {
        let mut command = Command::new(&plan.program);
        command.args(&plan.args);
        #[cfg(windows)]
        if plan.program.eq_ignore_ascii_case("cmd") {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        command.spawn().map_err(|error| error.to_string())?;
        Ok(())
    }

    pub struct ExternalEditWatcher {
        _watcher: notify::RecommendedWatcher,
        changes: mpsc::Receiver<()>,
    }

    impl ExternalEditWatcher {
        pub fn new(local_path: &Path) -> notify::Result<Self> {
            let parent = local_path
                .parent()
                .ok_or_else(notify::Error::path_not_found)?;
            let name = local_path
                .file_name()
                .ok_or_else(notify::Error::path_not_found)?
                .to_owned();
            let (tx, changes) = mpsc::channel(1);
            let mut watcher =
                notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
                    match event {
                        Ok(event) => {
                            // Each session owns a private directory for one edited file; any
                            // non-access event (including FSEvents directory-level atomic renames)
                            // triggers a debounced content-hash check.
                            if event.need_rescan()
                                || !matches!(event.kind, EventKind::Access(_))
                                || event
                                    .paths
                                    .iter()
                                    .any(|path| path.file_name() == Some(name.as_os_str()))
                            {
                                let _ = tx.try_send(());
                            }
                        }
                        Err(_) => {
                            // Transient watcher errors should trigger a hash check rather than
                            // silently killing auto-upload for the rest of the edit session.
                            let _ = tx.try_send(());
                        }
                    }
                })?;
            // Watch the directory so replacing the inode does not invalidate the subscription.
            watcher.watch(parent, RecursiveMode::NonRecursive)?;
            Ok(Self {
                _watcher: watcher,
                changes,
            })
        }

        pub async fn next_debounced_change(&mut self, debounce: Duration) -> bool {
            if self.changes.recv().await.is_none() {
                return false;
            }
            while let Ok(Some(())) = tokio::time::timeout(debounce, self.changes.recv()).await {}
            true
        }
    }

    #[derive(Debug, Eq, PartialEq)]
    pub enum ExternalEditSyncOutcome {
        Uploaded {
            new_version: String,
            atomic_write: bool,
            backup_path: Option<String>,
        },
        Unchanged,
        Conflict,
        Failed(String),
    }

    pub async fn local_edit_matches_version(path: &Path, expected: &str) -> bool {
        read_local_edit(path)
            .await
            .is_ok_and(|bytes| content_changed_from_version(expected, &bytes).is_none())
    }

    async fn read_local_edit(path: &Path) -> Result<Zeroizing<Vec<u8>>, SftpError> {
        let metadata = tokio::fs::symlink_metadata(path).await?;
        if !metadata.is_file() {
            return Err(SftpError::InvalidPath(
                "Expected a regular edit file".into(),
            ));
        }
        let limit = SFTP_EXTERNAL_EDIT_MAX_BYTES as u64;
        if metadata.len() > limit {
            return Err(too_large(SFTP_EXTERNAL_EDIT_MAX_BYTES));
        }
        let file = tokio::fs::File::open(path).await?;
        let mut bytes = Zeroizing::new(Vec::with_capacity(metadata.len() as usize + 1));
        file.take(limit + 1).read_to_end(&mut bytes).await?;
        if bytes.len() > SFTP_EXTERNAL_EDIT_MAX_BYTES {
            return Err(too_large(SFTP_EXTERNAL_EDIT_MAX_BYTES));
        }
        Ok(bytes)
    }

    pub async fn sync_local_file_to_sftp(
        session: &SftpSession,
        local_path: &Path,
        remote_path: &str,
        expected_version: Option<&str>,
        force_overwrite: bool,
    ) -> ExternalEditSyncOutcome {
        use ExternalEditSyncOutcome::*;
        let bytes = match read_local_edit(local_path).await {
            Ok(bytes) => bytes,
            Err(error) => return Failed(error.to_string()),
        };
        let expected = if force_overwrite {
            None
        } else {
            expected_version
        };
        if expected.is_some_and(|version| content_changed_from_version(version, &bytes).is_none()) {
            return Unchanged;
        }
        match session
            .write_content_checked(remote_path, &bytes, expected)
            .await
        {
            Ok(result) => Uploaded {
                new_version: result.version,
                atomic_write: result.atomic_write,
                backup_path: result.backup_path,
            },
            Err(SftpError::Conflict(_)) => Conflict,
            Err(error) => Failed(error.to_string()),
        }
    }

    pub fn cleanup_external_edit_dir(dir: &Path, has_unsynced_changes: bool) {
        let root = edit_root();
        if has_unsynced_changes
            || dir.parent() != Some(root.as_path())
            || dir.file_name().is_none()
            || check_private_root(&root).is_err()
            || dir.is_symlink()
        {
            return;
        }
        if let Err(error) = fs::remove_dir_all(dir)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(kind = ?error.kind(), "Could not remove external edit directory");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_commands_preserve_argument_boundaries_and_safe_basenames() {
        let file = "folder with spaces/main.rs";
        let custom = |program: &str, args: &[&str]| SftpExternalEditTarget::Custom {
            id: "editor".into(),
            name: "Editor".into(),
            executable: program.into(),
            args: args.iter().map(|arg| arg.to_string()).collect(),
        };
        let system = SftpExternalEditTarget::SystemDefault;
        for (platform, target, program, args) in [
            (
                "linux",
                custom("code", &["--file={file}", "$HOME; echo"]),
                "code",
                vec!["--file=folder with spaces/main.rs", "$HOME; echo"],
            ),
            (
                "linux",
                custom("my editor", &["-w"]),
                "my editor",
                vec!["-w", file],
            ),
            (
                "macos",
                custom("Edit.APP", &[]),
                "open",
                vec!["-a", "Edit.APP", file],
            ),
            (
                "macos",
                custom("Edit.app", &["{file}", "-w"]),
                "open",
                vec!["-a", "Edit.app", "--args", file, "-w"],
            ),
            ("macos", system.clone(), "open", vec![file]),
            ("linux", system.clone(), "xdg-open", vec![file]),
            (
                "windows",
                system.clone(),
                "cmd",
                vec!["/C", "start", "", file],
            ),
        ] {
            let plan =
                build_external_editor_command_for_platform(&target, Path::new(file), platform)
                    .unwrap();
            assert_eq!(plan.program, program);
            assert_eq!(plan.args, args);
        }
        for (target, path) in [
            (custom(" ", &[]), file),
            (custom("ed\0it", &[]), file),
            (custom("edit", &["\0"]), file),
            (system, "bad\0path"),
        ] {
            assert!(
                build_external_editor_command_for_platform(&target, Path::new(path), "linux")
                    .is_err()
            );
        }
        assert_eq!(
            sanitize_external_edit_filename("../../a<>:\"\\|?*\nb.tar.gz"),
            "ab.tar.gz"
        );
        for path in ["dir/.", "../..", "dir/", "???"] {
            assert_eq!(sanitize_external_edit_filename(path), "file");
        }
    }

    #[cfg(not(target_family = "wasm"))]
    #[tokio::test]
    async fn atomic_save_wakes_watcher_and_cleanup_preserves_unsynced_edits() {
        use std::fs;
        let dir = create_secure_edit_dir(&uuid::Uuid::new_v4().to_string()).unwrap();
        let path = dir.join("note.txt");
        write_secure_edit_file(&path, b"original").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&dir), 0o700);
            assert_eq!(mode(&path), 0o600);
        }
        let previous = crate::content_version(b"original");
        assert!(local_edit_matches_version(&path, &previous).await);
        let mut watcher = ExternalEditWatcher::new(&path).unwrap();
        let swap = dir.join("swap");
        let start = tokio::time::Instant::now();
        fs::write(&swap, b"first save").unwrap();
        fs::rename(&swap, &path).unwrap();
        fs::write(&swap, b"abc").unwrap();
        fs::rename(swap, &path).unwrap();
        assert!(!local_edit_matches_version(&path, &previous).await);
        assert!(
            tokio::time::timeout(
                Duration::from_secs(5),
                watcher.next_debounced_change(SFTP_EXTERNAL_EDIT_DEBOUNCE)
            )
            .await
            .expect("atomic save was missed")
        );
        assert!(start.elapsed() >= SFTP_EXTERNAL_EDIT_DEBOUNCE);
        drop(watcher);
        cleanup_external_edit_dir(&dir, true);
        let saved = fs::read(&path).unwrap();
        assert_eq!(saved, b"abc");
        assert_eq!(content_changed_from_version(&previous, b"original"), None);
        assert_eq!(
            content_changed_from_version(&previous, &saved).as_deref(),
            Some("sftp-sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        cleanup_external_edit_dir(&dir, false);
        assert!(!dir.try_exists().unwrap());
    }
}
