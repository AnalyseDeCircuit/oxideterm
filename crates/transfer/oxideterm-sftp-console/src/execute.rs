// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{path::Path, sync::Arc};

use crate::{
    SftpConsoleHost, SftpConsoleSnapshot,
    command::COMMANDS,
    glob,
    output::{line, size},
    parser::Command,
};
use anyhow::{Context, Result, bail, ensure};
use oxideterm_sftp::{
    FileInfo, FileType, PureSftpTransfer, SftpError, SftpSession, TransferDirection,
    TransferProgress, join_remote_path, local_download_name, remote_parent_path,
    validate_remote_entry_name,
};
use tokio::fs;
use tokio_util::sync::CancellationToken;

pub(crate) async fn remote_directory(session: &SftpSession, path: &str) -> Result<String> {
    let info = session.stat(path).await?;
    ensure!(
        info.file_type == FileType::Directory,
        "Not a directory: {path}"
    );
    Ok(info.path)
}

fn remote_line(info: &FileInfo, long: bool, human: bool) -> String {
    if !long {
        return line(&info.name);
    }
    let kind = if info.is_symlink {
        'l'
    } else if info.file_type == FileType::Directory {
        'd'
    } else {
        '-'
    };
    let link = info
        .symlink_target
        .as_ref()
        .map(|s| format!(" -> {s}"))
        .unwrap_or_default();
    line(&format!(
        "{kind}{} {:>5} {:>5} {:>10} {} {}{link}",
        if info.permissions.is_empty() {
            "----"
        } else {
            &info.permissions
        },
        info.owner.as_deref().unwrap_or("-"),
        info.group.as_deref().unwrap_or("-"),
        size(info.size, human),
        info.modified,
        info.name
    ))
}

async fn local_line(path: &Path, long: bool, human: bool) -> Result<String> {
    let name = path
        .file_name()
        .context("Missing local name")?
        .to_string_lossy();
    if !long {
        return Ok(line(&name));
    }
    let meta = fs::symlink_metadata(path).await?;
    let kind = if meta.is_symlink() {
        'l'
    } else if meta.is_dir() {
        'd'
    } else {
        '-'
    };
    #[cfg(unix)]
    let mode = {
        use std::os::unix::fs::PermissionsExt;
        format!("{:03o}", meta.permissions().mode() & 0o777)
    };
    #[cfg(not(unix))]
    let mode = if meta.permissions().readonly() {
        "r--"
    } else {
        "rw-"
    };
    Ok(line(&format!(
        "{kind}{mode} {:>10} {name}",
        size(meta.len(), human)
    )))
}

async fn list(
    session: Option<&SftpSession>,
    cwd: &Path,
    path: &str,
    flags: &str,
) -> Result<String> {
    let all = flags.contains('a');
    let long = flags.contains('l');
    let human = flags.contains('h');
    let mut out = String::new();
    for item in glob::expand(session, cwd, path).await? {
        if let Some(s) = session {
            let info = s.symlink_stat(&item).await?;
            if !glob::magic(path) && info.file_type == FileType::Directory {
                for entry in s.list_dir(&info.path, None).await? {
                    if all || !entry.name.starts_with('.') {
                        out.push_str(&remote_line(&entry, long, human));
                    }
                }
            } else {
                out.push_str(&remote_line(&info, long, human));
            }
        } else {
            let file = glob::local_path(cwd, &item)?;
            if !glob::magic(path) && fs::metadata(&file).await?.is_dir() {
                let mut entries = fs::read_dir(&file).await?;
                let mut files = Vec::new();
                while let Some(entry) = entries.next_entry().await? {
                    if all || !entry.file_name().to_string_lossy().starts_with('.') {
                        files.push(entry.path());
                    }
                }
                files.sort();
                for file in files {
                    out.push_str(&local_line(&file, long, human).await?);
                }
            } else {
                out.push_str(&local_line(&file, long, human).await?);
            }
        }
    }
    Ok(out)
}

// A cancelled mutation may already have reached the server.
struct Refresh<'a>(&'a dyn SftpConsoleHost, Vec<String>);
impl Drop for Refresh<'_> {
    fn drop(&mut self) {
        if !self.1.is_empty() {
            self.0.notify_remote_changed(std::mem::take(&mut self.1));
        }
    }
}

pub(crate) struct Transfer {
    pub id: String,
    pub cancel: CancellationToken,
    pub progress: tokio::sync::watch::Sender<Option<TransferProgress>>,
}

impl Transfer {
    async fn run(
        &self,
        cmd: &Command,
        s: &SftpSession,
        cwd: &Path,
        host: &dyn SftpConsoleHost,
    ) -> Result<String> {
        let upload = matches!(cmd.spec.name(), "put" | "mput");
        let direction = if upload {
            TransferDirection::Upload
        } else {
            TransferDirection::Download
        };
        let mut sources = Vec::new();
        for path in cmd
            .args
            .iter()
            .take(if cmd.spec.repeat { cmd.args.len() } else { 1 })
        {
            sources.extend(glob::expand((!upload).then_some(s), cwd, path).await?);
            ensure!(sources.len() <= glob::LIMIT, "Too many transfer sources");
        }
        let dest = if cmd.spec.repeat {
            None
        } else {
            cmd.args.get(1)
        };
        let mut total = 0;
        for src in sources {
            let (local, mut remote, directory) = if upload {
                let local = glob::local_path(cwd, &src)?;
                let name = local
                    .file_name()
                    .and_then(|n| n.to_str())
                    .context("Invalid upload name")?;
                validate_remote_entry_name(name)?;
                let remote = if let Some(dest) = dest {
                    match s.stat(dest).await {
                        Ok(info) if info.file_type == FileType::Directory => {
                            join_remote_path(&info.path, name)
                        }
                        Ok(_) | Err(SftpError::FileNotFound(_)) => {
                            ensure!(
                                !glob::magic(&cmd.args[0]),
                                "Glob destination must be a directory"
                            );
                            dest.clone()
                        }
                        Err(e) => return Err(e.into()),
                    }
                } else {
                    join_remote_path(s.cwd(), name)
                };
                let meta = fs::metadata(&local).await?;
                ensure!(
                    meta.is_file() || meta.is_dir(),
                    "Not a regular file or directory: {src}"
                );
                (local, remote, meta.is_dir())
            } else {
                let info = s.stat(&src).await?;
                let name = src
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .context("Missing download name")?;
                validate_remote_entry_name(name)?;
                let name = local_download_name(name);
                ensure!(
                    Path::new(&name).components().count() == 1
                        && Path::new(&name).file_name().is_some(),
                    "Invalid download name"
                );
                let local = if let Some(dest) = dest {
                    let path = glob::local_path(cwd, dest)?;
                    if fs::try_exists(&path).await? && fs::metadata(&path).await?.is_dir() {
                        path.join(name)
                    } else {
                        ensure!(
                            !glob::magic(&cmd.args[0]),
                            "Glob destination must be a directory"
                        );
                        path
                    }
                } else {
                    cwd.join(name)
                };
                (local, info.path, info.file_type == FileType::Directory)
            };
            ensure!(
                !directory || cmd.flags.contains('r'),
                "{src}: directory requires -r"
            );
            let mut refresh = Refresh(host, vec![]);
            if upload {
                remote = s.leaf_path(&remote).await?;
                refresh.1.push(remote_parent_path(&remote));
                if directory {
                    refresh.1.push(remote.clone());
                }
            }
            let request = PureSftpTransfer {
                direction,
                directory,
                local_path: local.to_str().context("Non-UTF-8 local path")?,
                remote_path: &remote,
                transfer_id: &self.id,
                manager: host.transfer_manager(),
                cancellation: self.cancel.clone(),
            };
            total += s
                .transfer_sftp_only(request, |p| {
                    self.progress.send_replace(Some(p));
                })
                .await?;
        }
        Ok(line(&format!("Transferred {total} bytes")))
    }
}

pub(crate) async fn execute(
    cmd: Command,
    session: Option<&SftpSession>,
    cwd: &mut SftpConsoleSnapshot,
    host: Arc<dyn SftpConsoleHost>,
    transfer: Option<Transfer>,
) -> Result<String> {
    let name = cmd.spec.name();
    let path = cmd.args.first().map(String::as_str).unwrap_or(".");
    let local = &cwd.local_cwd;
    match name {
        "help" => return Ok(COMMANDS.iter().map(|s| line(&s.usage())).collect()),
        "lpwd" => return Ok(line(&local.to_string_lossy())),
        "lcd" => {
            let path = glob::local_path(local, if cmd.args.is_empty() { "~" } else { path })?;
            ensure!(fs::metadata(&path).await?.is_dir(), "Not a local directory");
            cwd.local_cwd = fs::canonicalize(path).await?;
            return Ok(String::new());
        }
        "lmkdir" => {
            fs::create_dir(glob::local_path(local, path)?).await?;
            return Ok(String::new());
        }
        "lls" => return list(None, local, path, &cmd.flags).await,
        _ => {}
    }
    let s = session.context("Disconnected")?;
    if let Some(job) = transfer {
        return job.run(&cmd, s, local, host.as_ref()).await;
    }
    match name {
        "pwd" => return Ok(line(s.cwd())),
        "cd" => {
            cwd.remote_cwd =
                remote_directory(s, if cmd.args.is_empty() { s.home() } else { path }).await?
        }
        "ls" => return list(Some(s), local, path, &cmd.flags).await,
        "stat" => return Ok(remote_line(&s.symlink_stat(path).await?, true, false)),
        "mkdir" | "rm" | "rmdir" | "rename" | "chmod" => {
            let target = cmd.args.last().unwrap();
            let full = s.leaf_path(target).await?;
            let mut refresh = Refresh(host.as_ref(), vec![remote_parent_path(&full)]);
            match name {
                "mkdir" => s.mkdir(&full).await?,
                "rm" => s.remove_file_no_follow(&full).await?,
                "rmdir" => s.remove_dir_no_follow(&full).await?,
                "rename" => {
                    let source = s.leaf_path(path).await?;
                    refresh.1.push(remote_parent_path(&source));
                    s.rename_no_follow(&source, &full).await?;
                }
                _ => s.chmod(&full, cmd.mode.context("Missing mode")?).await?,
            }
        }
        _ => bail!("Unknown command: {name}"),
    }
    Ok(String::new())
}
